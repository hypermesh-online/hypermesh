// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The answer to an invite, a message, an asset chain or a shard, on the stream it came on.

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::timeout;
use tracing::{debug, warn};

const RECEIPT_TIMEOUT: Duration = Duration::from_secs(10);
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

    /// Send a large `message` and wait for its receipt: longer on a slow link, and no longer than
    /// it takes to notice that the peer is gone.
    pub(crate) async fn of(connection: &stoq::Connection, message: &[u8]) -> Result<Self> {
        let exchange = async {
            let mut stream = connection.open_stream().await?;
            stream.send(message).await?;
            Self::read(&mut stream).await
        };
        let on_its_way = Duration::from_secs(message.len() as u64 / SLOWEST_BYTES_PER_SECOND);
        tokio::select! {
            answer = timeout(RECEIPT_TIMEOUT + on_its_way, exchange) => {
                answer.map_err(|_| anyhow!(NOT_IN_TIME))?
            }
            () = connection.falls_silent(SILENCE) => bail!("the peer does not answer any more"),
        }
    }

    /// Success only if the message was kept.
    pub(crate) fn accepted(self) -> Result<()> {
        match self {
            Self::Accepted => Ok(()),
            Self::Refused(reason) => bail!("the peer refused the message: {reason}"),
        }
    }

    /// Tell the sender what became of its message.
    pub(crate) async fn reply(outcome: Result<()>, stream: &mut stoq::Stream, peer: &str) {
        let receipt = match outcome {
            Ok(()) => Self::Accepted,
            Err(e) => {
                warn!("Refused a message from peer {peer}: {e:#}");
                Self::Refused(e.to_string())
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
