// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Presents this node's asset chains to the peers it is linked with.
//!
//! This is how nodes sync: there is no shared chain to adopt. A peer gets
//! the chains it lacks once per connection and again whenever one grows, so a
//! node that joins late catches up as soon as it is linked. Every peer has
//! rounds of its own: a slow one holds up no other.

use anyhow::Result;
use futures::{stream, StreamExt};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::{debug, info};

use super::chain_question::{lacking, ChainHead, CHAINS};
use super::message_handlers::present_asset_chain;
use super::receipt::Receipt;
use super::NetworkManager;
use crate::blockchain::present::{author, Presents};
use crate::blockchain::{NodeBlockchain, PresentedAssetChain};

/// How often peers are shown what is new, unless its writer waits for that.
const INTERVAL: Duration = Duration::from_secs(2);
/// How long a round with one peer may take. What is left goes in the next one.
const PEER_BUDGET: Duration = Duration::from_secs(10);
/// So many chains are on their way to a peer at a time.
const AT_ONCE: usize = 16;

/// Assets with the sequence numbers of their newest entries.
type Heads = [([u8; 32], u64)];

/// How many chains a peer has taken in a round and refused, and what it said to the last of those.
#[derive(Default)]
struct Tally {
    taken: usize,
    refused: usize,
    why: String,
}

#[derive(Clone)]
pub struct AssetPresenter {
    blockchain: Arc<NodeBlockchain>,
    network: Arc<NetworkManager>,
    presents: Presents,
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
        }
    }

    /// Present until the node stops. An anonymous node presents nothing: every
    /// chain is signed with the identity it is hiding.
    pub async fn run(self) {
        let mut interval = tokio::time::interval(INTERVAL);
        // Each a task of its own: a round that nobody ran while this one waits below might have been
        // handed the lock on the chain, and nothing would be read or written any more.
        let mut rounds = JoinSet::new();
        // Peers in a round, and those of them for which there is something new meanwhile.
        let (mut busy, mut behind) = (HashSet::new(), HashSet::new());
        loop {
            let done: Option<String> = tokio::select! {
                _ = interval.tick() => None,
                () = self.network.told.wanted.notified() => None,
                Some(Ok(peer)) = rounds.join_next() => Some(peer),
            };
            if let Some(peer) = &done {
                busy.remove(peer);
                if !behind.remove(peer) {
                    continue;
                }
            }
            if self.network.is_anonymous().await {
                continue;
            }
            let mut linked = self.linked().await;
            linked.retain(|peer, _| done.as_ref().is_none_or(|done| done == peer));
            let heads: Arc<Heads> = self.blockchain.asset_heads(self.presents).await.into();
            for (peer, connection) in linked {
                if busy.insert(peer.clone()) {
                    rounds.spawn(self.clone().round(peer, connection, heads.clone()));
                } else {
                    behind.insert(peer);
                }
            }
        }
    }

    /// The connections of the linked peers, by node id. What others were shown is forgotten.
    async fn linked(&self) -> HashMap<String, Arc<stoq::Connection>> {
        let linked = self.network.linked_peers().await.into_iter();
        let linked: HashMap<_, _> = linked.map(|(peer, link)| (peer.node_id, link)).collect();
        let ids = linked.iter().map(|(peer, link)| (peer.clone(), link.id()));
        self.network.told.only(&ids.collect());
        linked
    }

    /// Show `peer` what it lacks, and return its id.
    async fn round(
        self,
        peer: String,
        connection: Arc<stoq::Connection>,
        heads: Arc<Heads>,
    ) -> String {
        let mut tally = Tally::default();
        let sending = self.show(&peer, &connection, &heads, &mut tally);
        let shown = timeout(PEER_BUDGET, sending).await;
        match &shown {
            Ok(Ok(())) => {}
            Ok(Err(e)) => debug!("Will present to {peer} again: {e:#}"),
            Err(_) => debug!("Peer {peer} is slow to take asset chains"),
        }
        let answered = tally.taken + tally.refused > 0;
        if answered || !matches!(shown, Ok(Ok(()))) {
            connection.note_answer(answered);
        }
        // One line for a round: a line for each asset would drown the log of a busy node.
        let id = hypermesh_lib::shorten(&peer, 8);
        let Tally {
            taken,
            refused,
            why,
        } = tally;
        if refused > 0 {
            info!("Peer {id} took {taken} asset chains and refused {refused}, the last because: {why}");
        } else if taken > 0 {
            info!("Peer {id} took {taken} asset chains");
        }
        peer
    }

    /// What `peer` answers is noted at once, so that a round that is cut short goes on where it
    /// stopped.
    async fn show(
        &self,
        peer: &str,
        connection: &stoq::Connection,
        heads: &Heads,
        tally: &mut Tally,
    ) -> Result<()> {
        let wanted = self.wanted(peer, connection, heads).await?;
        let us = &self.network.get_node_id();
        let answers = stream::iter(wanted).map(|(asset, seq)| async move {
            let chain = self.blockchain.presentable_chain(&asset, us).await?;
            let ours = is_by(&chain, us);
            let answer = present_asset_chain(connection, &chain.up_to(seq)).await;
            Some((asset, seq, ours, answer))
        });
        // The peer judges them in the order they are sent in.
        let mut answers = answers.buffered(AT_ONCE);
        while let Some(answer) = answers.next().await {
            let Some((asset, seq, ours, receipt)) = answer else {
                continue;
            };
            let (receipt, id) = (receipt?, hex::encode(asset));
            self.network.told.note(peer, asset, seq, ours, &receipt);
            match receipt {
                Receipt::Accepted => {
                    debug!("Peer {peer} has the chain of asset {id}");
                    tally.taken += 1;
                }
                Receipt::Refused(why) => {
                    debug!("Peer {peer} refused the chain of asset {id}: {why}");
                    tally.refused += 1;
                    tally.why = why;
                }
            }
        }
        Ok(())
    }

    /// Those of `heads` that `peer` may see and lacks.
    async fn wanted(
        &self,
        peer: &str,
        connection: &stoq::Connection,
        heads: &Heads,
    ) -> Result<Vec<([u8; 32], u64)>> {
        let (us, told) = (self.network.get_node_id(), &self.network.told);
        let (mut chains, mut seqs) = (Vec::new(), Vec::new());
        for (asset, seq) in heads {
            if told.knows_about(peer, asset, *seq) {
                continue;
            }
            let chain = self.blockchain.presentable_chain(asset, &us).await;
            // A peer needs no copy of its own asset.
            let chain = chain.filter(|chain| !is_by(chain, peer));
            // What was written since `heads` was read may need an asset
            // that is not in `heads`: it waits for the next round.
            let chain = chain.map(|chain| chain.up_to(*seq));
            let Some(newest) = chain.as_ref().and_then(|chain| chain.head()) else {
                told.settle(peer, *asset, *seq);
                continue;
            };
            chains.push(ChainHead {
                asset: *asset,
                newest: newest.proof_hash,
            });
            seqs.push(*seq);
        }
        let mut wanted = Vec::new();
        for (chains, seqs) in chains.chunks(CHAINS).zip(seqs.chunks(CHAINS)) {
            let lacks = lacking(connection, chains).await?;
            for ((chain, seq), lacks) in chains.iter().zip(seqs).zip(lacks) {
                if lacks {
                    wanted.push((chain.asset, *seq));
                } else {
                    told.settle(peer, chain.asset, *seq);
                }
            }
        }
        Ok(wanted)
    }
}

/// Whether `node_id` wrote the newest entry of `chain`.
fn is_by(chain: &PresentedAssetChain, node_id: &str) -> bool {
    chain.head().is_some_and(|entry| author(entry) == node_id)
}

#[cfg(test)]
#[path = "tests/asset_presenter.rs"]
pub(super) mod tests;
