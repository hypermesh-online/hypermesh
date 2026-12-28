// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Presents this node's asset chains to the peers it is linked with.
//!
//! This is how nodes sync: there is no shared chain to adopt. A peer gets
//! every chain once per connection and again whenever one grows, so a node
//! that joins late catches up as soon as it is linked.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use super::message_handlers::present_asset_chain;
use super::peer_auth::is_same_network;
use super::receipt::Receipt;
use super::received_files::ReceivedChainFiles;
use super::{NetworkManager, NetworkNode};
use crate::blockchain::present::{author, Presents};
use crate::blockchain::{NodeBlockchain, PresentedAssetChain};
use crate::bootstrap::PrivacyMode;

const INTERVAL: Duration = Duration::from_secs(2);
/// How long one peer may hold up a round. What is left goes in the next one.
const PEER_BUDGET: Duration = Duration::from_secs(10);

/// What one peer has been shown on its current connection.
#[derive(Default)]
struct Shown {
    connection_id: String,
    /// Newest sequence number the peer has answered for, by asset.
    heads: HashMap<[u8; 32], u64>,
}

pub struct AssetPresenter {
    blockchain: Arc<NodeBlockchain>,
    network: Arc<NetworkManager>,
    presents: Presents,
    files: ReceivedChainFiles,
    peers: HashMap<String, Shown>,
}

impl AssetPresenter {
    pub fn new(
        blockchain: Arc<NodeBlockchain>,
        network: Arc<NetworkManager>,
        presents: Presents,
        files: ReceivedChainFiles,
    ) -> Self {
        Self {
            blockchain,
            network,
            presents,
            files,
            peers: HashMap::new(),
        }
    }

    /// Present until the node stops. An anonymous node presents nothing: every
    /// chain is signed with the identity it is hiding.
    pub async fn run(mut self) {
        let mut interval = tokio::time::interval(INTERVAL);
        loop {
            interval.tick().await;
            if let Err(e) = self.files.save(&self.blockchain).await {
                warn!("Could not keep the received asset chains: {e:#}");
            }
            if *self.network.privacy_mode.read().await != PrivacyMode::ANONYMOUS {
                self.round().await;
            }
        }
    }

    async fn round(&mut self) {
        let linked = self.linked_peers().await;
        let mut before = std::mem::take(&mut self.peers);
        let heads = self.blockchain.asset_heads(self.presents).await;
        let this = &*self;
        let rounds = linked.into_iter().map(|(peer, connection)| {
            let mut shown = before.remove(&peer.node_id).unwrap_or_default();
            if shown.connection_id != connection.id() {
                shown = Shown {
                    connection_id: connection.id(),
                    ..Shown::default()
                };
            }
            let heads = &heads;
            async move {
                let sending = this.show(&peer, &connection, heads, &mut shown);
                if timeout(PEER_BUDGET, sending).await.is_err() {
                    debug!("Peer {} is slow to take asset chains", peer.node_id);
                }
                (peer.node_id, shown)
            }
        });
        self.peers = futures::future::join_all(rounds)
            .await
            .into_iter()
            .collect();
    }

    /// Peers with a live connection on this node's own network.
    async fn linked_peers(&self) -> Vec<(NetworkNode, Arc<stoq::Connection>)> {
        let mut linked = Vec::new();
        for node in self.network.get_connected_nodes().await {
            let connection = node.connection.clone().filter(|c| c.is_active());
            let Some(connection) = connection else {
                continue;
            };
            let peers = &self.network.authenticated_peers;
            if is_same_network(peers, &node.node_id, &self.network.network_id).await {
                linked.push((node, connection));
            }
        }
        linked
    }

    async fn show(
        &self,
        peer: &NetworkNode,
        connection: &stoq::Connection,
        heads: &[([u8; 32], u64)],
        shown: &mut Shown,
    ) {
        let us = self.network.get_node_id();
        for (asset, seq) in heads {
            if shown.heads.get(asset).is_some_and(|known| known >= seq) {
                continue;
            }
            let chain = self.blockchain.presentable_chain(asset, &us).await;
            // A peer needs no copy of its own asset.
            let theirs = |chain: &PresentedAssetChain| {
                let head = chain.head();
                head.is_some_and(|entry| author(entry) == peer.node_id)
            };
            if let Some(chain) = chain.filter(|chain| !theirs(chain)) {
                match present_asset_chain(connection, &chain).await {
                    Ok(Receipt::Accepted) => info!(
                        "Peer {} has the chain of asset {}",
                        peer.node_id,
                        hex::encode(asset)
                    ),
                    // The peer's answer will not change until the chain does.
                    Ok(Receipt::Refused(why)) => {
                        debug!("Peer {} refused a chain: {why}", peer.node_id)
                    }
                    Err(e) => {
                        debug!("Will present to {} again: {e:#}", peer.node_id);
                        return;
                    }
                }
            }
            shown.heads.insert(*asset, *seq);
        }
    }
}

#[cfg(test)]
#[path = "tests/asset_presenter.rs"]
mod tests;
