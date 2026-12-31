// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which of a node's asset chains a peer lacks.
//!
//! A peer that was linked before has most of them. Asking first costs one round trip; showing
//! every chain again costs one for each, and a node that is not online for long never gets to the
//! new ones.

use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Result};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use tracing::debug;

use super::manager_types::send_tagged;
use super::received_files::ReceivedChainFiles;
use crate::blockchain::NodeBlockchain;

/// `[TAG_CHAIN_QUESTION][Vec<ChainHead>]`, answered with a `Vec<bool>`, both in bincode.
pub(crate) const CHAIN_QUESTION_TAG: u8 = 0x5A;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a peer may leave everything unanswered.
const SILENCE: Duration = Duration::from_secs(5);
/// So many chains are named in one question. They fit into the 1 MiB it may have, and are more
/// than a node keeps for others.
pub(super) const CHAINS: usize = 10_000;

/// An asset's chain as its presenter has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChainHead {
    pub(crate) asset: [u8; 32],
    /// The proof hash of its newest entry, which stands for all before it.
    pub(crate) newest: [u8; 32],
}

/// For each of at most [`CHAINS`] chains, whether the peer at the other end lacks it.
pub(super) async fn lacking(
    connection: &stoq::Connection,
    chains: &[ChainHead],
) -> Result<Vec<bool>> {
    let question = bincode::serialize(chains)?;
    let exchange = async {
        let mut stream = send_tagged(connection, CHAIN_QUESTION_TAG, &question).await?;
        stream.receive_limited(2 * CHAINS).await
    };
    let reply = tokio::select! {
        reply = timeout(REPLY_TIMEOUT, exchange) => reply.map_err(|_| anyhow!("no answer in time"))??,
        () = connection.falls_silent(SILENCE) => bail!("the peer does not answer any more"),
    };
    let lacks: Vec<bool> = bincode::deserialize(&reply)?;
    ensure!(
        lacks.len() == chains.len(),
        "the answer is to something else"
    );
    Ok(lacks)
}

/// Answer a peer's question. One that makes no sense gets none.
pub(super) async fn handle_chain_question(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    blockchain: &NodeBlockchain,
    files: &ReceivedChainFiles,
) {
    let sent = match answer(&data[1..], blockchain, files).await {
        Ok(bytes) => stream.send(&bytes).await,
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        debug!("Peer {peer} got no answer about asset chains: {e:#}");
    }
}

/// Only what peers presented counts as here. That this node has an asset of its own is nothing
/// that a peer may find out by asking.
async fn answer(
    question: &[u8],
    blockchain: &NodeBlockchain,
    files: &ReceivedChainFiles,
) -> Result<Vec<u8>> {
    let chains: Vec<ChainHead> = bincode::deserialize(question)?;
    ensure!(
        chains.len() <= CHAINS,
        "more chains than one question may name"
    );
    let mut lacks = Vec::with_capacity(chains.len());
    for chain in chains {
        lacks.push(!files.has(blockchain, &chain).await);
    }
    Ok(bincode::serialize(&lacks)?)
}

#[cfg(test)]
#[path = "tests/chain_question.rs"]
mod tests;
