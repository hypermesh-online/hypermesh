// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What this node's peers have answered about the asset chains they were shown.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Notify;
use tokio::time::{timeout_at, Instant};

use super::receipt::Receipt;
use super::NetworkManager;
use crate::blockchain::NodeBlockchain;

/// How long the writer of an asset waits to hear who knows of it.
const PATIENCE: Duration = Duration::from_secs(5);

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
    /// What it said when it refused the last one.
    why: Option<String>,
    /// Those of our own that it does not list.
    unlisted: HashSet<[u8; 32]>,
}

#[derive(Default)]
pub(crate) struct Told {
    peers: Mutex<HashMap<String, Shown>>,
    /// Somebody waits for a new asset to be shown.
    pub(super) wanted: Notify,
    answered: Notify,
}

impl Told {
    fn peers(&self) -> MutexGuard<'_, HashMap<String, Shown>> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forget all but the peers in `linked`: node ids and the ids of their connections.
    pub(super) fn only(&self, linked: &HashMap<String, String>) {
        let mut peers = self.peers();
        peers.retain(|peer, shown| linked.get(peer) == Some(&shown.connection_id));
        for (peer, connection_id) in linked {
            let shown = peers.entry(peer.clone()).or_default();
            shown.connection_id.clone_from(connection_id);
        }
    }

    /// Whether `peer` has answered for `asset` up to `seq`.
    pub(super) fn knows_about(&self, peer: &str, asset: &[u8; 32], seq: u64) -> bool {
        let peers = self.peers();
        let known = peers.get(peer).and_then(|shown| shown.heads.get(asset));
        known.is_some_and(|known| *known >= seq)
    }

    /// `peer` need not be shown `asset` up to `seq` on this connection any more.
    pub(super) fn settle(&self, peer: &str, asset: [u8; 32], seq: u64) {
        if let Some(shown) = self.peers().get_mut(peer) {
            shown.heads.insert(asset, seq);
        }
        self.answered.notify_waiters();
    }

    /// What `peer` said to `asset`, one of `ours` or not. Its answer will not change until the
    /// chain does.
    pub(super) fn note(
        &self,
        peer: &str,
        asset: [u8; 32],
        seq: u64,
        ours: bool,
        receipt: &Receipt,
    ) {
        if let Some(shown) = self.peers().get_mut(peer) {
            match receipt {
                Receipt::Accepted => {
                    shown.unlisted.remove(&asset);
                }
                Receipt::Refused(why) => {
                    shown.why = Some(why.clone());
                    if ours {
                        shown.unlisted.insert(asset);
                    }
                }
            }
        }
        self.settle(peer, asset, seq);
    }

    /// How many of `linked` know `asset` up to `seq`, and how many have not answered yet.
    fn who_knows(&self, linked: &[String], asset: &[u8; 32], seq: u64) -> (usize, usize) {
        let answered = linked.iter().filter(|it| self.knows_about(it, asset, seq));
        let answered: Vec<_> = answered.collect();
        let peers = self.peers();
        let lists = |peer: &&&String| {
            let shown = peers.get(**peer);
            shown.is_some_and(|shown| !shown.unlisted.contains(asset))
        };
        let known = answered.iter().filter(lists).count();
        (known, linked.len() - answered.len())
    }

    fn unlisted(&self) -> Vec<Unlisted> {
        let peers = self.peers();
        let refusing = peers.iter().filter(|(_, it)| !it.unlisted.is_empty());
        let told = refusing.map(|(node_id, it)| Unlisted {
            node_id: node_id.clone(),
            assets: it.unlisted.len(),
            why: it.why.clone().unwrap_or_default(),
        });
        told.collect()
    }
}

impl NetworkManager {
    /// The linked peers that do not list all of this node's assets.
    pub fn unlisted(&self) -> Vec<Unlisted> {
        self.told.unlisted()
    }

    /// Have the linked peers told of this node's `asset` now, after all it may need, and return
    /// how many of them know it. That takes a few seconds if one of them is slow to answer.
    pub(crate) async fn tell_of(&self, blockchain: &NodeBlockchain, asset: &[u8; 32]) -> usize {
        if self.is_anonymous().await {
            return 0;
        }
        let us = self.get_node_id();
        let chain = blockchain.presentable_chain(asset, &us).await;
        let Some(seq) = chain.and_then(|chain| Some(chain.head()?.asset_seq())) else {
            return 0;
        };
        // Who left the last thing unanswered is not waited for.
        let linked = self.linked_peers().await.into_iter();
        let linked = linked.filter(|(_, link)| !link.leaves_unanswered());
        let linked: Vec<String> = linked.map(|(peer, _)| peer.node_id).collect();
        let (told, until) = (&self.told, Instant::now() + PATIENCE);
        told.wanted.notify_one();
        loop {
            let mut answered = std::pin::pin!(told.answered.notified());
            answered.as_mut().enable(); // From here on no answer is missed.
            let (known, silent) = told.who_knows(&linked, asset, seq);
            if silent == 0 || timeout_at(until, answered).await.is_err() {
                return known;
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/told.rs"]
mod tests;
