// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Finds the peers that have a shard, and gets it from one of them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use hypermesh_lib::ContentHash;
use tokio::time::{sleep, sleep_until, timeout, Instant};
use tracing::{debug, warn};

use super::keeping::ShardQuestion;
use super::shard_transport::parse_shard_response;
use super::NetworkManager;
use crate::blockchain::block::BlockAssetEntry;

/// How long to wait for the peers that do not say whether they have a shard.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);
/// And how long once every shard is found somewhere.
const FURTHER_ANSWERS_WITHIN: Duration = Duration::from_millis(300);
/// A peer that has not sent the shard by then gets company from the next one.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a peer may leave everything unanswered.
const SILENCE: Duration = Duration::from_secs(5);
/// The largest shard takes less over the slowest link (R13).
const TRANSFER_WITHIN: Duration = Duration::from_secs(300);

/// A connected peer, by its node id.
pub(crate) type Source = (String, Arc<stoq::Connection>);
/// The peers that have each of some shards.
pub(crate) type Sources = HashMap<ContentHash, Vec<Source>>;

/// A shard that was found, which matches its hash.
pub(crate) struct FoundShard {
    pub(crate) data: Vec<u8>,
    /// What the peer's chain says about the asset the shard is of.
    pub(crate) registration: Option<BlockAssetEntry>,
    pub(crate) peer: String,
}

impl NetworkManager {
    /// Ask all connected peers at once which of `shards` they have.
    pub(crate) async fn who_has(&self, shards: &[ContentHash]) -> Sources {
        let question = ShardQuestion::Here(shards.iter().map(|shard| shard.0).collect());
        let peers = self.linked_peers().await.into_iter();
        let mut asked: FuturesUnordered<_> = peers
            .map(|(node, connection)| async {
                let answer = question.put_to(&connection, ANSWERS_WITHIN).await;
                (node.node_id, connection, answer)
            })
            .collect();
        let wanted = shards.iter().collect::<HashSet<_>>().len();
        let mut found = Sources::new();
        let mut until = Instant::now() + ANSWERS_WITHIN;
        loop {
            let answered = tokio::select! {
                answered = asked.next() => answered,
                () = sleep_until(until) => return found,
            };
            let Some((peer, connection, answer)) = answered else {
                return found; // Everybody has answered.
            };
            let here = answer.map(|answer| answer.here).unwrap_or_else(|e| {
                debug!("Peer {peer} does not say which shards it has: {e:#}");
                Vec::new()
            });
            for (shard, _) in shards.iter().zip(here).filter(|(_, here)| *here) {
                let source = (peer.clone(), connection.clone());
                found.entry(*shard).or_default().push(source);
            }
            if found.len() == wanted {
                until = until.min(Instant::now() + FURTHER_ANSWERS_WITHIN);
            }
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

async fn request((peer, connection): &Source, shard: ContentHash) -> Result<FoundShard> {
    let exchange = async {
        let mut stream = connection.open_stream().await?;
        let mut request = Vec::with_capacity(33);
        request.push(0x02); // SHARD_FETCH
        request.extend_from_slice(&shard.0);
        stream.send(&request).await?;
        stream.receive_limited(super::MAX_PEER_MESSAGE_BYTES).await
    };
    let reply = tokio::select! {
        reply = timeout(TRANSFER_WITHIN, exchange) => {
            reply.map_err(|_| anyhow!("peer {peer} did not send the shard in time"))??
        }
        () = connection.falls_silent(SILENCE) => bail!("peer {peer} does not answer any more"),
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
