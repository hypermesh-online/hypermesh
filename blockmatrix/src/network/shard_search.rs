// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Finds the peers that have a shard, and gets it from one of them.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use hypermesh_lib::ContentHash;
use tokio::time::{sleep, sleep_until, timeout, Instant};
use tracing::{debug, warn};

use super::keeping::ShardQuestion;
use super::manager_types::send_tagged;
use super::passing_on::{Wish, PASSING_ON_TAG, SHARDS};
use super::shard_transport::parse_shard_response;
use super::{NetworkManager, NetworkNode};
use crate::blockchain::block::BlockAssetEntry;

/// How long to wait for the peers that do not say whether they have a shard.
const ANSWERS_WITHIN: Duration = Duration::from_secs(4);
/// And how long once every shard is found somewhere.
const FURTHER_ANSWERS_WITHIN: Duration = Duration::from_millis(300);
/// A peer that has not sent the shard by then gets company from the next one.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a peer may leave everything unanswered.
const SILENCE: Duration = Duration::from_secs(5);
/// The largest shard takes less over the slowest link (R13).
const TRANSFER_WITHIN: Duration = Duration::from_secs(300);

/// A connected peer to get a shard from.
#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) peer: String,
    pub(crate) connection: Arc<stoq::Connection>,
    pub(crate) route: Route,
}

/// How a peer comes by a shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// It has the shard.
    Direct,
    /// It passes it on from any peer that has it, by way of so many reflectors more.
    Anybody { further: u8 },
    /// It passes it on from `node`, in the same way.
    To { node: String, further: u8 },
}
/// Where to get each of some shards.
pub(crate) type Sources = HashMap<ContentHash, Vec<Source>>;

/// A shard that was found, which matches its hash.
pub(crate) struct FoundShard {
    pub(crate) data: Vec<u8>,
    /// What the peer's chain says about the asset the shard is of.
    pub(crate) registration: Option<BlockAssetEntry>,
    pub(crate) peer: String,
}

impl NetworkManager {
    /// Ask all connected peers but `asker` at once which of `shards` they have, and then for the
    /// rest which they can get, asking no more than `reflectors` on the way.
    pub(crate) async fn who_has(
        &self,
        shards: &[ContentHash],
        asker: Option<&str>,
        reflectors: u8,
    ) -> Sources {
        let ask = |source: Source| ask_whats_here(source, shards);
        let peers = self.linked_sources(asker, Route::Direct).await;
        let peers = peers.into_iter();
        let mut found = gather(shards, peers.map(ask), ANSWERS_WITHIN).await;
        let missing = shards.iter().filter(|shard| !found.contains_key(shard));
        let missing: Vec<_> = missing.take(SHARDS).copied().collect();
        if let (Some(further), false) = (reflectors.checked_sub(1), missing.is_empty()) {
            let ask = |source: Source| ask_for_others(source, &missing, further);
            let passing_on = Route::Anybody { further };
            let peers = self.linked_sources(asker, passing_on).await.into_iter();
            found.extend(gather(&missing, peers.map(ask), others_within(further)).await);
        }
        found
    }

    async fn linked_sources(&self, asker: Option<&str>, route: Route) -> Vec<Source> {
        let linked = self.linked_peers().await.into_iter();
        let source = |(node, connection): (NetworkNode, _)| Source {
            peer: node.node_id,
            connection,
            route: route.clone(),
        };
        let others = linked.filter(|(node, _)| Some(node.node_id.as_str()) != asker);
        others.map(source).collect()
    }
}

type Answer = (Source, Result<Vec<bool>>);

async fn ask_whats_here(source: Source, shards: &[ContentHash]) -> Answer {
    let question = ShardQuestion::Here(shards.iter().map(|shard| shard.0).collect());
    let answer = question.put_to(&source.connection, ANSWERS_WITHIN).await;
    (source, answer.map(|answer| answer.here))
}

async fn ask_for_others(source: Source, shards: &[ContentHash], further: u8) -> Answer {
    let shards = shards.iter().map(|shard| shard.0).collect();
    let wish = Wish::Which { shards, further };
    let answer = wish
        .put_to(&source.connection, others_within(further))
        .await;
    let can_get = answer.and_then(|answer| Ok(bincode::deserialize(&answer)?));
    (source, can_get)
}

/// How long to wait for a reflector that asks its peers, and `further` reflectors after that.
fn others_within(further: u8) -> Duration {
    let its_peers = ANSWERS_WITHIN + Duration::from_secs(1);
    its_peers * (u32::from(further) + 1)
}

/// Gather what the peers `asked` say about `shards`, for no longer than `limit`.
async fn gather(
    shards: &[ContentHash],
    asked: impl Iterator<Item = impl Future<Output = Answer>>,
    limit: Duration,
) -> Sources {
    let mut asked: FuturesUnordered<_> = asked.collect();
    let wanted = shards.iter().collect::<HashSet<_>>().len();
    let mut found = Sources::new();
    let mut until = Instant::now() + limit;
    loop {
        let answered = tokio::select! {
            answered = asked.next() => answered,
            () = sleep_until(until) => return found,
        };
        let Some((source, answer)) = answered else {
            return found; // Everybody has answered.
        };
        let has = answer.unwrap_or_else(|e| {
            debug!("Peer {} does not say which shards: {e:#}", source.peer);
            Vec::new()
        });
        for (shard, _) in shards.iter().zip(has).filter(|(_, has)| *has) {
            found.entry(*shard).or_default().push(source.clone());
        }
        if found.len() == wanted {
            until = until.min(Instant::now() + FURTHER_ANSWERS_WITHIN);
        }
    }
}

/// Get a shard from one of `sources`. One that fails is followed by the next, and one that takes
/// long is joined by it.
pub(crate) async fn get_from(sources: &[Source], shard: ContentHash) -> Result<FoundShard> {
    // Not everybody begins with the same peer, nor with the same one for every shard.
    let first = rand::random::<usize>() % sources.len().max(1);
    let (last, first) = sources.split_at(first);
    let mut waiting = first.iter().chain(last).collect::<Vec<_>>().into_iter();
    let mut asked = FuturesUnordered::new();
    let mut failure = anyhow!("no peer has it");
    asked.extend(waiting.next().map(|source| request(source, shard)));
    loop {
        tokio::select! {
            answer = asked.next() => match answer {
                Some(Ok(found)) => return Ok(found),
                Some(Err(e)) => failure = e,
                None => return Err(failure),
            },
            () = sleep(PATIENCE), if waiting.len() > 0 => {}
        }
        asked.extend(waiting.next().map(|source| request(source, shard)));
    }
}

async fn request(source: &Source, shard: ContentHash) -> Result<FoundShard> {
    let (peer, connection) = (&source.peer, &source.connection);
    let wish = match source.route.clone() {
        Route::Direct => None,
        Route::Anybody { further } => Some((None, further)),
        Route::To { node, further } => Some((Some(node), further)),
    };
    let reply = if let Some((from, further)) = wish {
        let shard = shard.0;
        let wish = Wish::Get {
            shard,
            from,
            further,
        };
        wish.put_to(connection, TRANSFER_WITHIN).await?
    } else {
        ask(connection, 0x02, &shard.0, TRANSFER_WITHIN).await? // SHARD_FETCH
    };
    let (data, registration) = parse_shard_response(&reply, &shard);
    ensure!(!data.is_empty(), "peer {peer} did not give the shard");
    if blake3::hash(&data).as_bytes() != &shard.0 {
        warn!(
            "Peer {peer} sent something else than shard {}",
            hex::encode(shard.0)
        );
        bail!("peer {peer} sent something else");
    }
    Ok(FoundShard {
        data,
        registration,
        peer: peer.clone(),
    })
}

impl Wish {
    pub(super) async fn put_to(
        &self,
        connection: &stoq::Connection,
        limit: Duration,
    ) -> Result<bytes::Bytes> {
        ask(
            connection,
            PASSING_ON_TAG,
            &bincode::serialize(self)?,
            limit,
        )
        .await
    }
}

async fn ask(
    connection: &stoq::Connection,
    tag: u8,
    question: &[u8],
    limit: Duration,
) -> Result<bytes::Bytes> {
    let exchange = async {
        let mut stream = send_tagged(connection, tag, question).await?;
        stream.receive_limited(super::MAX_PEER_MESSAGE_BYTES).await
    };
    tokio::select! {
        reply = timeout(limit, exchange) => reply.map_err(|_| anyhow!("no answer in time"))?,
        () = connection.falls_silent(SILENCE) => bail!("the peer does not answer any more"),
    }
}
