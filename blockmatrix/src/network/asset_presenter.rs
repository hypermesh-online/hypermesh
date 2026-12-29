// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Presents this node's asset chains to the peers it is linked with.
//!
//! This is how nodes sync: there is no shared chain to adopt. A peer gets
//! every chain once per connection and again whenever one grows, so a node
//! that joins late catches up as soon as it is linked.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::time::timeout;
use tracing::{debug, info};

use super::message_handlers::present_asset_chain;
use super::receipt::Receipt;
use super::{NetworkManager, NetworkNode};
use crate::blockchain::present::{author, Presents};
use crate::blockchain::{NodeBlockchain, PresentedAssetChain};

const INTERVAL: Duration = Duration::from_secs(2);
/// How long one peer may hold up a round. What is left goes in the next one.
const PEER_BUDGET: Duration = Duration::from_secs(10);

/// That a linked peer does not list some of this node's assets. Whoever asks it for them is told
/// that there is no such asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unlisted {
    pub node_id: String,
    pub assets: usize,
    /// What it said to the last one.
    pub why: String,
}

/// What one peer has been shown on its current connection.
#[derive(Default)]
struct Shown {
    connection_id: String,
    /// Newest sequence number the peer has answered for, by asset.
    heads: HashMap<[u8; 32], u64>,
    /// How many chains it has taken in this round, and refused.
    taken: usize,
    refused: usize,
    /// What it said when it refused the last one.
    why: Option<String>,
    /// Those of our own that it does not list.
    unlisted: HashSet<[u8; 32]>,
}

pub struct AssetPresenter {
    blockchain: Arc<NodeBlockchain>,
    network: Arc<NetworkManager>,
    presents: Presents,
    peers: HashMap<String, Shown>,
}

impl AssetPresenter {
    pub fn new(
        blockchain: Arc<NodeBlockchain>,
        network: Arc<NetworkManager>,
        presents: Presents,
    ) -> Self {
        Self {
            blockchain,
            network,
            presents,
            peers: HashMap::new(),
        }
    }

    /// Present until the node stops. An anonymous node presents nothing: every
    /// chain is signed with the identity it is hiding.
    pub async fn run(mut self) {
        let mut interval = tokio::time::interval(INTERVAL);
        loop {
            interval.tick().await;
            if !self.network.is_anonymous().await {
                self.round().await;
            }
        }
    }

    async fn round(&mut self) {
        let linked = self.network.linked_peers().await;
        let mut before = std::mem::take(&mut self.peers);
        let heads = self.blockchain.asset_heads(self.presents).await;
        let this = &*self;
        let rounds = linked.into_iter().map(|(peer, connection)| {
            let mut shown = before.remove(&peer.node_id).unwrap_or_default();
            (shown.taken, shown.refused) = (0, 0);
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
        self.network.note_unlisted(self.unlisted());
        self.say_what_became_of_them();
    }

    fn unlisted(&self) -> Vec<Unlisted> {
        let refusing = self.peers.iter().filter(|(_, it)| !it.unlisted.is_empty());
        let told = refusing.map(|(node_id, it)| Unlisted {
            node_id: node_id.clone(),
            assets: it.unlisted.len(),
            why: it.why.clone().unwrap_or_default(),
        });
        told.collect()
    }

    /// One line for a round: a line for each asset and peer would drown the log of a busy node.
    fn say_what_became_of_them(&self) {
        let peers = || self.peers.values();
        let taken: usize = peers().map(|shown| shown.taken).sum();
        let refused: usize = peers().map(|shown| shown.refused).sum();
        if refused > 0 {
            let refusing = peers().filter(|shown| shown.refused > 0);
            let why = refusing.filter_map(|shown| shown.why.as_deref()).last();
            let why = why.unwrap_or_default();
            info!("Peers took {taken} asset chains and refused {refused}, the last because: {why}");
        } else if taken > 0 {
            info!("Peers took {taken} asset chains");
        }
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
            let of = |chain: &PresentedAssetChain, whom: &str| {
                let head = chain.head();
                head.is_some_and(|entry| author(entry) == whom)
            };
            // A peer needs no copy of its own asset.
            if let Some(chain) = chain.filter(|chain| !of(chain, &peer.node_id)) {
                let ours = of(&chain, &us);
                // What was written since `heads` was read may need an asset
                // that is not in `heads`: it waits for the next round.
                let chain = chain.up_to(*seq);
                let id = hex::encode(asset);
                match present_asset_chain(connection, &chain).await {
                    Ok(Receipt::Accepted) => {
                        shown.taken += 1;
                        shown.unlisted.remove(asset);
                        debug!("Peer {} has the chain of asset {id}", peer.node_id);
                    }
                    // The peer's answer will not change until the chain does.
                    Ok(Receipt::Refused(why)) => {
                        debug!(
                            "Peer {} refused the chain of asset {id}: {why}",
                            peer.node_id
                        );
                        shown.refused += 1;
                        shown.why = Some(why);
                        if ours {
                            shown.unlisted.insert(*asset);
                        }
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

impl NetworkManager {
    fn note_unlisted(&self, now: Vec<Unlisted>) {
        *self.unlisted.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    /// The linked peers that do not list all of this node's assets.
    pub fn unlisted(&self) -> Vec<Unlisted> {
        let unlisted = self.unlisted.lock();
        unlisted.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[cfg(test)]
#[path = "tests/asset_presenter.rs"]
mod tests;
