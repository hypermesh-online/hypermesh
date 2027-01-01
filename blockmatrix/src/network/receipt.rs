// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The answer to an invite, a message, an asset chain or a shard, on the stream it came on.

use anyhow::{anyhow, Error, Result};
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind};
use std::time::Duration;
use tokio::time::timeout;
use tracing::{debug, warn};

use crate::fair_share::NoRoom;
use hypermesh_lib::Why;

const RECEIPT_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest that a message may take beside others, without counting its own length.
const AMONG_OTHERS: Duration = Duration::from_secs(120);
/// The slowest link a node is meant to work on (R13: 1 Mb/s), shared by a few messages.
const SLOWEST_BYTES_PER_SECOND: u64 = 25_000;
/// How long a peer may leave everything unanswered.
const SILENCE: Duration = Duration::from_secs(5);
const NOT_IN_TIME: &str = "the peer did not acknowledge the message in time";

/// Whether the recipient kept the message.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Receipt {
    Accepted,
    Refused(String),
}

impl Receipt {
    /// Wait for the peer's receipt. An error means that none came.
    pub(crate) async fn read(stream: &mut stoq::Stream) -> Result<Self> {
        let reply = timeout(RECEIPT_TIMEOUT, stream.receive())
            .await
            .map_err(|_| anyhow!(NOT_IN_TIME))?
            .map_err(|e| anyhow!("the peer did not acknowledge the message: {e}"))?;
        serde_json::from_slice(&reply)
            .map_err(|_| anyhow!("the peer did not acknowledge the message"))
    }

    /// Send a large `message` and wait for its receipt: for as long as it is on its way, and no
    /// longer than it takes to notice that the peer is gone or takes nothing.
    pub(crate) async fn of(connection: &stoq::Connection, message: &[u8]) -> Result<Self> {
        let exchange = async {
            let mut stream = connection.open_stream().await?;
            stream.send(message).await?;
            stream.arrives(RECEIPT_TIMEOUT).await?;
            Self::read(&mut stream).await
        };
        let on_its_way = Duration::from_secs(message.len() as u64 / SLOWEST_BYTES_PER_SECOND);
        let answer = tokio::select! {
            answer = timeout(AMONG_OTHERS + on_its_way, exchange) => {
                answer.unwrap_or_else(|_| Err(anyhow!(NOT_IN_TIME)))
            }
            () = connection.falls_silent(SILENCE) => {
                Err(anyhow!("the peer does not answer any more"))
            }
        };
        connection.note_answer(answer.is_ok());
        answer
    }

    /// Success only if the message was kept.
    pub(crate) fn accepted(self) -> Result<()> {
        match self {
            Self::Accepted => Ok(()),
            Self::Refused(reason) => {
                Err(Why::Refused.says(format!("the peer refused the message: {reason}")))
            }
        }
    }

    /// Tell the sender what became of its message.
    pub(crate) async fn reply(outcome: Result<()>, stream: &mut stoq::Stream, peer: &str) {
        let receipt = match outcome {
            Ok(()) => Self::Accepted,
            Err(e) => {
                warn!("Refused a message from peer {peer}: {e:#}");
                Self::Refused(for_others(&e, e.to_string()))
            }
        };
        receipt.send(stream, peer).await;
    }

    pub(crate) async fn send(&self, stream: &mut stoq::Stream, peer: &str) {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        if let Err(e) = stream.send(&bytes).await {
            debug!("Could not send a receipt to peer {peer}: {e}");
        }
    }
}

/// Whether something could not be written because the disk is full.
pub(crate) fn is_full(e: &Error) -> bool {
    let kinds = e
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>());
    let mut kinds = kinds.map(io::Error::kind);
    kinds.any(|kind| matches!(kind, ErrorKind::StorageFull | ErrorKind::QuotaExceeded))
}

/// What other nodes hear of `e`: `said`, unless that says something of this machine. The path of a
/// file has its user's name in it.
pub(crate) fn for_others(e: &Error, said: String) -> String {
    if is_full(e) {
        return NoRoom::ForAnybody.to_string();
    }
    let is_path = |word: &str| {
        let word = word.trim_start_matches(|c: char| c.is_ascii_punctuation() && c != '/');
        word.starts_with('/')
    };
    let of_ours = e.chain().any(|cause| cause.is::<io::Error>());
    if of_ours || said.split_whitespace().any(is_path) {
        return "this node failed at it; its log says why".to_string();
    }
    said
}

#[cfg(test)]
#[path = "tests/receipt.rs"]
mod tests;
