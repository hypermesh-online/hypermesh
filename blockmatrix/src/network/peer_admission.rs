// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The one place a handshaken connection becomes a peer.
//!
//! Dialled and accepted connections both end here, so a peer has exactly one
//! live connection, and both ends agree on which one it is. That matters
//! because every gated message is authorized against the connection that is
//! registered: if the two ends kept different ones, each would refuse the
//! other's messages.

use anyhow::{anyhow, Result};
use hypermesh_lib::{NetworkId, Why};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

use super::connected_peer_routes::{ConnectedPeerRoutes, ConnectedRoute, NetworkNodes};
use super::dropped_peers::DroppedPeers;
use super::known_keys::KnownKeys;
use super::peer_auth::{register_authenticated_peer, AuthenticatedPeer, AuthenticatedPeers};
use super::NetworkNode;

/// Two connections completed this close together are taken for both ends
/// dialling at once. Further apart, the newer one is a reconnect and wins.
const SIMULTANEOUS_DIAL_WINDOW: Duration = Duration::from_secs(10);

/// What the bilateral handshake proved about the peer on a connection.
pub(crate) struct PeerSession {
    pub node: NetworkNode,
    pub pubkey: Vec<u8>,
    pub proof: Vec<u8>,
    pub network_id: NetworkId,
    pub kyber_pubkey: Option<Vec<u8>>,
    /// Whether this node opened the connection.
    pub dialled: bool,
    /// Whether it did so because its user asked for this peer.
    pub asked_for: bool,
}

/// The user disconnected from this peer and has not connected to it again.
#[derive(Debug, thiserror::Error)]
#[error("this node was told to stay disconnected from {0}")]
pub(crate) struct Dropped(pub String);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// The connection is now the peer's registered connection.
    Admitted,
    /// The peer keeps the connection it already had; this one was closed.
    AlreadyLinked,
}

/// The maps that together say who is connected.
pub(crate) struct PeerRegistry<'a> {
    pub nodes: &'a NetworkNodes,
    pub routes: &'a ConnectedPeerRoutes,
    pub authenticated: &'a AuthenticatedPeers,
    pub dropped: &'a DroppedPeers,
    pub known_keys: &'a KnownKeys,
}

impl PeerRegistry<'_> {
    /// Register `session` as the peer's connection, or close it in favour of
    /// the one already registered. Lock order: nodes, routes, authenticated.
    pub(crate) async fn admit(
        &self,
        local_id: &str,
        connection: &Arc<stoq::Connection>,
        session: PeerSession,
    ) -> Result<Admission> {
        let peer_id = session.node.node_id.clone();
        if peer_id == local_id {
            connection.close();
            return Err(anyhow!("the peer at {} is this node", session.node.address));
        }
        if session.asked_for {
            // Counts also if the peer hangs up. Two that disconnected from each other would refuse
            // each other for good if each waited for the other to let it in.
            if let Err(e) = self.dropped.remove(&peer_id) {
                warn!("After a restart {peer_id} is kept away again: {e:#}");
            }
        }
        if !connection.is_active() {
            return Err(Why::Refused.says(format!(
                "peer {peer_id} closed the connection. If its user disconnected from this node, \
                 they have to connect to it again"
            )));
        }

        let mut nodes = self.nodes.write().await;
        let mut routes = self.routes.write().await;
        if self.dropped.contains(&peer_id) {
            connection.close();
            return Err(Dropped(peer_id).into());
        }
        if let Err(older) = self.known_keys.take(&peer_id, &session.pubkey) {
            connection.close();
            return Err(older);
        }
        let current = nodes
            .get(&peer_id)
            .and_then(|node| node.connection.clone())
            .filter(|current| current.is_active());
        if current.is_some() {
            let age = self.session_age(&peer_id).await;
            if keeps_current(local_id, &peer_id, session.dialled, age) {
                debug!("Peer {peer_id} is already linked; closing the second connection");
                connection.close();
                return Ok(Admission::AlreadyLinked);
            }
        }

        let coordinate = session.node.coordinate;
        let registered = register_authenticated_peer(
            self.authenticated,
            AuthenticatedPeer {
                node_id: peer_id.clone(),
                connection_id: connection.id(),
                pubkey: session.pubkey,
                coordinate: (
                    coordinate.x as i32,
                    coordinate.y as i32,
                    coordinate.z as i32,
                ),
                network_id: session.network_id,
                authenticated_at: Instant::now(),
                proof_bytes: session.proof,
                kyber_pubkey: session.kyber_pubkey,
            },
        )
        .await;
        if !registered {
            connection.close();
            return Err(anyhow!(
                "peer {peer_id} bilateral PoS verification incomplete: proof or public key missing"
            ));
        }
        let route = ConnectedRoute {
            connection_id: Some(connection.id()),
            coordinate,
        };
        routes.insert(peer_id.clone(), route);
        nodes.insert(peer_id.clone(), session.node);
        if let Some(replaced) = current {
            replaced.close();
        }
        info!("Linked with peer {peer_id} (bilateral PoS verified)");
        Ok(Admission::Admitted)
    }

    /// End the link with a peer and keep it ended. Returns whether there was
    /// one. An admission that is under way either sees the peer dropped or has
    /// its connection removed here. An error says that it ends only until a
    /// restart.
    pub(crate) async fn dismiss(&self, peer_id: &str) -> Result<bool> {
        let noted = self.dropped.add(peer_id);
        let mut nodes = self.nodes.write().await;
        self.routes.write().await.remove(peer_id);
        self.authenticated.write().await.remove(peer_id);
        let connection = nodes.remove(peer_id).and_then(|node| node.connection);
        if let Some(connection) = &connection {
            connection.close();
        }
        info!("Disconnected from peer {peer_id} until told to connect again");
        noted.map(|()| connection.is_some())
    }

    async fn session_age(&self, peer_id: &str) -> Option<Duration> {
        let peers = self.authenticated.read().await;
        peers.get(peer_id).map(|p| p.authenticated_at.elapsed())
    }
}

/// Whether the registered connection stays when another one completes.
///
/// When both ends dial at once, both keep the connection opened by the end
/// with the lower node id: a rule each end can apply alone and reach the same
/// answer. A current connection with no authenticated row cannot carry gated
/// messages, so it never stays.
fn keeps_current(local_id: &str, peer_id: &str, dialled: bool, age: Option<Duration>) -> bool {
    let opened_by_lower_id = dialled == (local_id < peer_id);
    age.is_some_and(|age| age < SIMULTANEOUS_DIAL_WINDOW) && !opened_by_lower_id
}

#[cfg(test)]
#[path = "tests/peer_admission.rs"]
mod tests;
