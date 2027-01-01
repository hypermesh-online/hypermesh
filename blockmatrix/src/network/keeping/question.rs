// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What one node asks another about shards, and the answer on the same stream.

use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Result};
use hypermesh_lib::ContentHash;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use tracing::debug;

use crate::network::manager_types::send_tagged;
use crate::network::shard_store::ShardStore;

/// `[TAG_SHARD_QUESTION][ShardQuestion]`, answered with a `ShardAnswer`, both in bincode.
pub(crate) const SHARD_QUESTION_TAG: u8 = 0x58;

/// How long a peer may leave everything unanswered.
const SILENCE: Duration = Duration::from_secs(5);
/// Reading a shard takes time, so nobody has to show more of them for one question.
pub(super) const PROOFS: usize = 4;
/// So many shards are named in one question. They fit into the 1 MiB it may have.
pub(super) const SHARDS: usize = 30_000;
const MAX_ANSWER_BYTES: usize = 2 * SHARDS;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum ShardQuestion {
    /// Which of these shards are here?
    Here(Vec<[u8; 32]>),
    /// About shards that are kept for the asker.
    Kept(Errand),
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Errand {
    /// These are still wanted. Which are here?
    pub(super) keep: Vec<[u8; 32]>,
    /// Prove to have those at these places of `keep`, by hashing them together with `nonce`.
    pub(super) prove: Vec<u32>,
    pub(super) nonce: [u8; 32],
    /// These are not wanted any more.
    pub(super) release: Vec<[u8; 32]>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct ShardAnswer {
    /// For each shard asked about.
    pub(crate) here: Vec<bool>,
    /// For each that was to be proven.
    pub(super) proofs: Vec<[u8; 32]>,
}

/// What only a node that has all of `data` can say, and could not have prepared.
pub(super) fn proof(nonce: &[u8; 32], data: &[u8]) -> [u8; 32] {
    *blake3::keyed_hash(nonce, data).as_bytes()
}

impl ShardQuestion {
    fn asked(&self) -> (usize, usize) {
        match self {
            Self::Here(shards) => (shards.len(), 0),
            Self::Kept(errand) => (errand.keep.len(), errand.prove.len()),
        }
    }

    /// Ask the peer at the other end, for no longer than `limit`.
    pub(crate) async fn put_to(
        &self,
        connection: &stoq::Connection,
        limit: Duration,
    ) -> Result<ShardAnswer> {
        let question = bincode::serialize(self)?;
        let exchange = async {
            let mut stream = send_tagged(connection, SHARD_QUESTION_TAG, &question).await?;
            stream.receive_limited(MAX_ANSWER_BYTES).await
        };
        let reply = tokio::select! {
            reply = timeout(limit, exchange) => reply.map_err(|_| anyhow!("no answer in time"))??,
            () = connection.falls_silent(SILENCE) => bail!("the peer does not answer any more"),
        };
        let answer: ShardAnswer = bincode::deserialize(&reply)?;
        let answered = (answer.here.len(), answer.proofs.len());
        ensure!(answered == self.asked(), "the answer is to something else");
        Ok(answer)
    }

    /// Answer the node `peer`, whose handshake proved that it is.
    async fn answer(self, peer: &str, store: &ShardStore) -> Result<ShardAnswer> {
        let ids = |hashes: Vec<[u8; 32]>| hashes.into_iter().map(ContentHash).collect::<Vec<_>>();
        let (keep, _) = self.asked();
        ensure!(keep <= SHARDS, "more shards than one question may name");
        let errand = match self {
            Self::Here(shards) => {
                let here = ids(shards).iter().map(|id| store.holds(id)).collect();
                return Ok(ShardAnswer {
                    here,
                    ..ShardAnswer::default()
                });
            }
            Self::Kept(errand) => errand,
        };
        ensure!(
            errand.prove.len() <= PROOFS,
            "more proofs than one question may ask for"
        );
        store.end_loans_of(peer, &ids(errand.release));
        let keep = ids(errand.keep);
        let here = store.renew_loans(peer, &keep);
        let mut proofs = Vec::with_capacity(errand.prove.len());
        for place in errand.prove {
            let shard = keep.get(place as usize);
            let data = match shard {
                Some(id) => store.get(id).await,
                None => None,
            };
            // Without the shard this proves nothing, which `here` says too.
            proofs.push(proof(&errand.nonce, &data.unwrap_or_default()));
        }
        Ok(ShardAnswer { here, proofs })
    }
}

/// Answer a peer's question. One that makes no sense gets none.
pub(crate) async fn handle_shard_question(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    store: &ShardStore,
) {
    let answer = match bincode::deserialize::<ShardQuestion>(&data[1..]) {
        Ok(question) => question.answer(peer, store).await,
        Err(e) => Err(e.into()),
    };
    let sent = match answer.and_then(|answer| Ok(bincode::serialize(&answer)?)) {
        Ok(bytes) => stream.send(&bytes).await,
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        debug!("Peer {peer} got no answer about shards: {e:#}");
    }
}

#[cfg(test)]
#[path = "tests/question.rs"]
mod tests;
