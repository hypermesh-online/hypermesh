// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A reflector tells its peers of each other's assets. Here it gets them the shards too.
//!
//! An owner spreads the shards of an asset over its peers, so a node that is linked to nobody but
//! the reflector finds too few of them there. It asks the reflector for the others, which gets them
//! from its peers and hands them on without keeping them. Installed nodes are reflectors too, so
//! there may be two on the way, and no more.
//!
//! Of a private asset it has not heard, and does not look for its shards. Whoever may open one
//! knows which node keeps them, and has the reflector get them from there.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Result};
use hypermesh_lib::ContentHash;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::time::Instant;
use tracing::debug;

use super::in_hand::InHand;
use super::shard_search::{get_from, Route, Source, Sources};
use super::shard_transport::build_enveloped_response;
use super::NetworkManager;
use crate::blockchain::NodeBlockchain;

/// `[PASSING_ON_TAG][Wish]` in bincode. The answer to `Which` is a `Vec<bool>`, that to `Reaches` a
/// `bool`, and that to `Get` is the one to a shard request.
pub(crate) const PASSING_ON_TAG: u8 = 0x5B;

/// No asset has more shards.
pub(crate) const SHARDS: usize = 128;
/// No more reflectors than this between a node and a peer that has the shard.
pub(crate) const REFLECTORS: u8 = 2;
/// So many shards may be under way to one peer. The next thing it says has to wait.
pub(crate) const FOR_ONE_PEER: usize = 4;
const SEARCHES: usize = 32;
/// How long it is remembered who has a shard, and that nobody has.
const REMEMBERED_FOR: Duration = Duration::from_secs(60);
const NOBODY_FOR: Duration = Duration::from_secs(5);
const REMEMBERED: usize = 20_000;

/// How long a peer may leave everything unanswered.
pub(crate) const SILENCE: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Wish {
    /// Which of these shards can you get from a peer of yours, or by way of so many reflectors
    /// `further`?
    Which { shards: Vec<[u8; 32]>, further: u8 },
    /// Are you linked to this node, or a peer of yours by way of so many reflectors `further`?
    Reaches { node: String, further: u8 },
    /// Get me this one, which you said you can: from this node, or else from any.
    Get {
        shard: [u8; 32],
        from: Option<String>,
        further: u8,
    },
}

pub struct PassingOn {
    network: Arc<NetworkManager>,
    blockchain: Arc<NodeBlockchain>,
    found: Mutex<HashMap<ContentHash, (Instant, Vec<Source>)>>,
    searches: Semaphore,
}

impl PassingOn {
    pub fn new(network: Arc<NetworkManager>, blockchain: Arc<NodeBlockchain>) -> Self {
        Self {
            network,
            blockchain,
            found: Mutex::default(),
            searches: Semaphore::new(SEARCHES),
        }
    }

    async fn grant(&self, wish: Wish, peer: &str) -> Result<Vec<u8>> {
        match wish {
            Wish::Which { shards, further } => {
                ensure!(shards.len() <= SHARDS, "more shards than an asset has");
                ensure!(further < REFLECTORS, "more reflectors than may be asked");
                let shards: Vec<_> = shards.into_iter().map(ContentHash).collect();
                let answer = self.which(&shards, peer, further).await?;
                Ok(bincode::serialize(&answer)?)
            }
            Wish::Reaches { node, further } => {
                ensure!(further < REFLECTORS, "more reflectors than may be asked");
                let reached = !self.ways_to(&node, peer, further).await?.is_empty();
                Ok(bincode::serialize(&reached)?)
            }
            Wish::Get {
                shard,
                from,
                further,
            } => {
                ensure!(further < REFLECTORS, "more reflectors than may be asked");
                let shard = ContentHash(shard);
                match from {
                    Some(node) => self.get_kept(shard, &node, peer, further).await,
                    None => self.get(shard, peer, further).await,
                }
            }
        }
    }

    /// Which of `shards` a peer other than `asker` has. Only those of assets that this node tells
    /// its peers of are looked for.
    async fn which(&self, shards: &[ContentHash], asker: &str, further: u8) -> Result<Vec<bool>> {
        let of_others = self.blockchain.received_shards(shards).await;
        let unknown: Vec<_> = shards
            .iter()
            .filter(|shard| of_others.contains(shard) && !self.is_settled(shard, asker, further))
            .copied()
            .collect();
        if !unknown.is_empty() {
            let _turn = self.searches.acquire().await?;
            let search = self.network.who_has(&unknown, Some(asker), further);
            self.remember(&unknown, search.await);
        }
        let can_get =
            |shard| of_others.contains(shard) && !self.known(shard, asker, further).is_empty();
        Ok(shards.iter().map(can_get).collect())
    }

    async fn get(&self, shard: ContentHash, asker: &str, further: u8) -> Result<Vec<u8>> {
        let sources = self.known(&shard, asker, further);
        let found = get_from(&sources, shard).await.inspect_err(|_| {
            self.found.lock().remove(&shard);
        })?;
        debug!("Passed shard {} on", hex::encode(shard.0));
        let chain = Some(self.blockchain.as_ref());
        Ok(build_enveloped_response(&shard, &found.data, chain).await)
    }

    /// Get a shard from `node`, which keeps it. Of what asset it is this node does not know.
    async fn get_kept(
        &self,
        shard: ContentHash,
        node: &str,
        asker: &str,
        further: u8,
    ) -> Result<Vec<u8>> {
        let found = get_from(&self.ways_to(node, asker, further).await?, shard).await?;
        Ok(build_enveloped_response(&shard, &found.data, None).await)
    }

    /// The node itself, if it is linked. Otherwise the peers that reach it.
    async fn ways_to(&self, node: &str, asker: &str, further: u8) -> Result<Vec<Source>> {
        let linked = self.network.linked_peers().await.into_iter();
        let itself = linked.filter(|(peer, _)| peer.node_id == node && node != asker);
        let itself: Vec<_> = itself
            .map(|(peer, connection)| Source {
                peer: peer.node_id,
                connection,
                route: Route::Direct,
            })
            .collect();
        match further.checked_sub(1) {
            Some(further) if itself.is_empty() => {
                let _turn = self.searches.acquire().await?;
                Ok(self.network.who_reaches(node, Some(asker), further).await)
            }
            _ => Ok(itself),
        }
    }

    /// Who is known to have `shard`, or to get it by way of fewer than `further` reflectors, is
    /// still linked, and is not `asker`. Without that limit a wish could go round in a circle.
    fn known(&self, shard: &ContentHash, asker: &str, further: u8) -> Vec<Source> {
        let found = self.found.lock();
        let Some((_, sources)) = found
            .get(shard)
            .filter(|(since, _)| since.elapsed() < REMEMBERED_FOR)
        else {
            return Vec::new();
        };
        let usable = |source: &&Source| {
            let near_enough = match source.route {
                Route::Direct => true,
                Route::Anybody { further: more } | Route::To { further: more, .. } => {
                    more < further
                }
            };
            near_enough && source.peer != asker && source.connection.is_active()
        };
        sources.iter().filter(usable).cloned().collect()
    }

    /// Whether there is no need to look for `shard`.
    fn is_settled(&self, shard: &ContentHash, asker: &str, further: u8) -> bool {
        let nobody = |(since, sources): &(Instant, Vec<Source>)| {
            sources.is_empty() && since.elapsed() < NOBODY_FOR
        };
        self.found.lock().get(shard).is_some_and(nobody)
            || !self.known(shard, asker, further).is_empty()
    }

    fn remember(&self, looked_for: &[ContentHash], mut search: Sources) {
        let mut found = self.found.lock();
        found.retain(|_, (since, _)| since.elapsed() < REMEMBERED_FOR);
        for shard in looked_for {
            if found.len() < REMEMBERED {
                let sources = search.remove(shard).unwrap_or_default();
                found.insert(*shard, (Instant::now(), sources));
            }
        }
    }
}

/// Answer a wish of `peer`. A node that passes nothing on can get nothing.
pub(crate) async fn handle_wish(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    passing_on: Option<&PassingOn>,
    outgoing: &InHand,
) {
    let sent = match (bincode::deserialize::<Wish>(&data[1..]), passing_on) {
        (Ok(wish @ Wish::Get { .. }), Some(passing_on)) => {
            let shard = async { granted(passing_on.grant(wish, peer).await, peer) };
            outgoing.answer(stream, shard).await
        }
        (Ok(wish), Some(passing_on)) => {
            let answer = granted(passing_on.grant(wish, peer).await, peer);
            stream.send(&answer).await
        }
        (Ok(Wish::Which { shards, .. }), None) if shards.len() <= SHARDS => {
            let none = bincode::serialize(&vec![false; shards.len()]);
            stream.send(&none.unwrap_or_default()).await
        }
        _ => stream.send(&[]).await,
    };
    if let Err(e) = sent {
        debug!("Peer {peer} got no answer to its wish: {e:#}");
    }
}

/// Nothing at all says that the shard could not be had.
fn granted(answer: Result<Vec<u8>>, peer: &str) -> Vec<u8> {
    answer.unwrap_or_else(|e| {
        debug!("Passed nothing on to {peer}: {e:#}");
        Vec::new()
    })
}

#[cfg(test)]
#[path = "tests/passing_on.rs"]
mod tests;
