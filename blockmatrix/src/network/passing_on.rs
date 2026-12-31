// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A reflector tells its peers of each other's assets. Here it gets them the shards too.
//!
//! An owner spreads the shards of an asset over its peers, so a node that is linked to nobody but
//! the reflector finds too few of them there. It asks the reflector for the others, which gets them
//! from its peers and hands them on without keeping them. Installed nodes are reflectors too, so
//! there may be two on the way, and no more.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, ensure, Result};
use hypermesh_lib::ContentHash;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{timeout, Instant};
use tracing::debug;

use super::shard_search::{get_from, Source, Sources};
use super::shard_transport::build_enveloped_response;
use super::NetworkManager;
use crate::blockchain::NodeBlockchain;

/// `[PASSING_ON_TAG][Wish]` in bincode. The answer to `Which` is a `Vec<bool>`, that to `Get` is
/// the one to a shard request.
pub(crate) const PASSING_ON_TAG: u8 = 0x5B;

/// No asset has more shards.
pub(crate) const SHARDS: usize = 128;
/// No more reflectors than this between a node and a peer that has the shard.
pub(crate) const REFLECTORS: u8 = 2;
/// So much may be under way for one peer. The next thing it says has to wait.
pub(crate) const FOR_ONE_PEER: usize = 4;
const SEARCHES: usize = 32;
/// Each has a shard in memory, until the peer has taken it.
const TRANSFERS: usize = 32;
/// How long it is remembered who has a shard, and that nobody has.
const REMEMBERED_FOR: Duration = Duration::from_secs(60);
const NOBODY_FOR: Duration = Duration::from_secs(5);
const REMEMBERED: usize = 20_000;

/// How long a peer may leave everything unanswered.
pub(crate) const SILENCE: Duration = Duration::from_secs(5);
/// How long it may take over an answer, besides what its line needs at the slowest (R13).
const TAKEN_WITHIN: Duration = Duration::from_secs(10);
const SLOWEST_BYTES_PER_SECOND: u64 = 100_000;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Wish {
    /// Which of these shards can you get from a peer of yours, or by way of so many reflectors
    /// `further`?
    Which { shards: Vec<[u8; 32]>, further: u8 },
    /// Get me this one, which you said you can.
    Get { shard: [u8; 32], further: u8 },
}

/// An answer, and the turn that ends when it is sent.
type Granted<'a> = (Vec<u8>, Option<SemaphorePermit<'a>>);

pub struct PassingOn {
    network: Arc<NetworkManager>,
    blockchain: Arc<NodeBlockchain>,
    found: Mutex<HashMap<ContentHash, (Instant, Vec<Source>)>>,
    searches: Semaphore,
    transfers: Semaphore,
}

impl PassingOn {
    pub fn new(network: Arc<NetworkManager>, blockchain: Arc<NodeBlockchain>) -> Self {
        Self {
            network,
            blockchain,
            found: Mutex::default(),
            searches: Semaphore::new(SEARCHES),
            transfers: Semaphore::new(TRANSFERS),
        }
    }

    async fn grant(&self, wish: Wish, peer: &str) -> Result<Granted<'_>> {
        match wish {
            Wish::Which { shards, further } => {
                ensure!(shards.len() <= SHARDS, "more shards than an asset has");
                ensure!(further < REFLECTORS, "more reflectors than may be asked");
                let shards: Vec<_> = shards.into_iter().map(ContentHash).collect();
                let answer = self.which(&shards, peer, further).await?;
                Ok((bincode::serialize(&answer)?, None))
            }
            Wish::Get { shard, further } => self.get(ContentHash(shard), peer, further).await,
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

    async fn get(&self, shard: ContentHash, asker: &str, further: u8) -> Result<Granted<'_>> {
        let sources = self.known(&shard, asker, further);
        let turn = self.transfers.acquire().await?;
        let found = get_from(&sources, shard).await.inspect_err(|_| {
            self.found.lock().remove(&shard);
        })?;
        debug!("Passed shard {} on", hex::encode(shard.0));
        let chain = Some(self.blockchain.as_ref());
        let answer = build_enveloped_response(&shard, &found.data, chain).await;
        Ok((answer, Some(turn)))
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
            let near_enough = source.passes_on.is_none_or(|more| more < further);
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
) {
    let answer = match (bincode::deserialize::<Wish>(&data[1..]), passing_on) {
        (Ok(wish), Some(passing_on)) => passing_on.grant(wish, peer).await,
        (Ok(Wish::Which { shards, .. }), None) if shards.len() <= SHARDS => {
            let none = bincode::serialize(&vec![false; shards.len()]);
            none.map(|none| (none, None)).map_err(Into::into)
        }
        (Ok(_), None) => Err(anyhow!("this node passes nothing on")),
        (Err(e), _) => Err(e.into()),
    };
    // Nothing at all says that the shard could not be had.
    let (answer, _turn) = answer.unwrap_or_else(|e| {
        debug!("Passed nothing on to {peer}: {e:#}");
        (Vec::new(), None)
    });
    let on_its_way = Duration::from_secs(answer.len() as u64 / SLOWEST_BYTES_PER_SECOND);
    match timeout(TAKEN_WITHIN + on_its_way, stream.send(&answer)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => debug!("Peer {peer} got no answer to its wish: {e:#}"),
        Err(_) => debug!("Peer {peer} did not take the answer to its wish"),
    }
}

#[cfg(test)]
#[path = "tests/passing_on.rs"]
mod tests;
