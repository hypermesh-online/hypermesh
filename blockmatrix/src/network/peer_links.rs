// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Keeps a link to every configured bootstrap peer, and to the peers the user
//! connects to while the node runs.
//!
//! Each peer has its own task, so an unreachable one delays neither the node's
//! startup nor the other peers, and a peer that restarts is dialled again.

use anyhow::{anyhow, bail, Result};
use std::net::SocketAddr;
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::time::{sleep, timeout};
use tracing::{debug, info, warn};

use super::peer_admission::Dropped;
use super::{Dial, NetworkManager, PeerContext};
use crate::bootstrap::PrivacyMode;

/// How often a live link is checked.
const CHECK_INTERVAL: Duration = Duration::from_secs(2);
/// Retry delay after the first failed dial; doubles up to `MAX_RETRY`.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
/// A session is refused once its proof is an hour old
/// ([`super::peer_auth`]), so the link is renewed before that.
const RENEW_AFTER: Duration = Duration::from_secs(45 * 60);

/// A peer that a node keeps a link to from the start: `[ipv6]:port`, or
/// `<node id>@[ipv6]:port` to accept only that node there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapPeer {
    pub address: SocketAddr,
    pub node_id: Option<String>,
}

impl From<SocketAddr> for BootstrapPeer {
    fn from(address: SocketAddr) -> Self {
        Self {
            address,
            node_id: None,
        }
    }
}

impl std::str::FromStr for BootstrapPeer {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (node_id, address) = match text.split_once('@') {
            Some((node_id, address)) => (Some(node_id), address),
            None => (None, text),
        };
        if let Some(id) = node_id {
            hex::decode_to_slice(id, &mut [0u8; 32])
                .map_err(|_| anyhow!("{id:?} is no node id"))?;
        }
        let address = address.parse();
        Ok(Self {
            address: address.map_err(|_| anyhow!("expected [IPv6]:port"))?,
            node_id: node_id.map(str::to_ascii_lowercase),
        })
    }
}

impl NetworkManager {
    /// Dial every bootstrap peer in the background and keep it linked.
    ///
    /// Returns at once. Anonymous mode never dials: it only accepts.
    pub async fn maintain_bootstrap_links(self: &Arc<Self>, peer_ctx: Option<Arc<PeerContext>>) {
        if let Some(ctx) = peer_ctx {
            // Set once, by the one caller that brings the network up.
            let _ = self.peer_ctx.set(ctx);
        }
        if self.only_accepts().await {
            info!("Anonymous mode: accepting connections only");
            return;
        }
        for peer in self.bootstrap_nodes.iter().cloned() {
            self.keep_linked(peer.address, peer.node_id);
        }
    }

    /// Connect to the peer at `addr` because the user asked, and keep it
    /// linked. With `expected`, any other node found there is refused, now and
    /// whenever the link is renewed. Returns the peer's node id.
    pub async fn link(
        self: &Arc<Self>,
        addr: SocketAddr,
        expected: Option<&str>,
    ) -> Result<String> {
        if self.only_accepts().await {
            bail!("an Anonymous node accepts connections and makes none");
        }
        let terms = Dial {
            expected,
            asked_for: true,
        };
        let dial = self.dial(addr, self.peer_ctx.get().cloned(), terms);
        let peer = timeout(DIAL_TIMEOUT, dial)
            .await
            .map_err(|_| no_answer())??;
        self.keep_linked(addr, expected.map(str::to_string));
        Ok(peer)
    }

    /// Disconnect from a peer, and neither dial it nor let it in until
    /// [`link`](Self::link) asks for it again. Returns whether it was connected.
    pub async fn unlink(&self, node_id: &str) -> Result<bool> {
        self.registry().dismiss(node_id).await
    }

    /// The peers that were disconnected with [`unlink`](Self::unlink).
    pub fn dropped_peers(&self) -> Vec<String> {
        self.dropped.list()
    }

    async fn only_accepts(&self) -> bool {
        *self.privacy_mode.read().await == PrivacyMode::ANONYMOUS
    }

    /// Dial `addr` in the background and keep it linked, as long as the user does not disconnect
    /// from the peer there. Whom to expect there replaces what was said before.
    pub fn keep_linked(self: &Arc<Self>, addr: SocketAddr, expected: Option<String>) {
        let mut kept = self
            .kept_links
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let known = kept.get(&addr);
        if known.is_some_and(|known| expected.is_none() || *known == expected) {
            return;
        }
        kept.insert(addr, expected.clone());
        tokio::spawn(keep_link(self.clone(), addr, expected));
    }

    /// Whether the task for `addr` should end: `peer_id` was dropped, or another task expects
    /// somebody else there. Decided under the lock that starts tasks: a peer that is connected to
    /// again meanwhile keeps this task or gets a new one.
    fn gives_up(&self, addr: SocketAddr, expected: Option<&str>, peer_id: Option<&str>) -> bool {
        let mut kept = self
            .kept_links
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if kept.get(&addr).map(Option::as_deref) != Some(expected) {
            return true;
        }
        let dropped = peer_id.is_some_and(|id| self.dropped.contains(id));
        if dropped {
            info!("No longer dialling {addr}: this node was disconnected from the peer there");
            kept.remove(&addr);
        }
        dropped
    }

    /// The peer at `addr`, if it has a live connection with an unexpired
    /// session. `peer_id` is known once that address has been dialled.
    async fn linked_peer(&self, addr: SocketAddr, peer_id: Option<&str>) -> Option<String> {
        let (node_id, connection_id) = {
            let nodes = self.nodes.read().await;
            nodes.values().find_map(|node| {
                let same_addr =
                    (node.address.ip(), node.address.port()) == (addr.ip(), addr.port());
                let matches = peer_id.map_or(same_addr, |id| node.node_id == id);
                let connection = node.connection.as_ref().filter(|c| c.is_active())?;
                matches.then(|| (node.node_id.clone(), connection.id()))
            })?
        };
        let peers = self.authenticated_peers.read().await;
        let session = peers.get(&node_id)?;
        let current = session.connection_id == connection_id
            && session.authenticated_at.elapsed() < RENEW_AFTER;
        current.then_some(node_id)
    }
}

/// Keep one address linked until the user disconnects from the peer there.
async fn keep_link(network: Arc<NetworkManager>, addr: SocketAddr, expected: Option<String>) {
    let mut peer_id = expected.clone();
    let mut retry = FIRST_RETRY;
    let mut told = String::new();
    loop {
        if network.gives_up(addr, expected.as_deref(), peer_id.as_deref()) {
            return;
        }
        if let Some(id) = network.linked_peer(addr, peer_id.as_deref()).await {
            peer_id = Some(id);
            retry = FIRST_RETRY;
            told.clear();
            sleep(CHECK_INTERVAL).await;
            continue;
        }
        let terms = Dial {
            expected: expected.as_deref(),
            asked_for: false,
        };
        let dial = network.dial(addr, network.peer_ctx.get().cloned(), terms);
        let failure = match timeout(DIAL_TIMEOUT, dial).await {
            Ok(Ok(id)) => {
                peer_id = Some(id);
                sleep(CHECK_INTERVAL).await;
                continue;
            }
            Ok(Err(e)) => match e.downcast::<Dropped>() {
                Ok(Dropped(id)) => {
                    peer_id = Some(id);
                    continue;
                }
                Err(e) => e,
            },
            Err(_) => no_answer(),
        };
        let why = failure.to_string();
        if why == told {
            debug!("Peer {addr} is still not reachable: {why}");
        } else {
            warn!("Peer {addr} is not reachable, will keep trying: {why}");
            told = why;
        }
        sleep(retry).await;
        retry = (retry * 2).min(MAX_RETRY);
    }
}

fn no_answer() -> anyhow::Error {
    anyhow!("no answer within {}s", DIAL_TIMEOUT.as_secs())
}
