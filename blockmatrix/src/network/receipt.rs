// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The answer to an invite, a message or an asset chain, on the stream it came on.

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::timeout;
use tracing::{debug, warn};

const RECEIPT_TIMEOUT: Duration = Duration::from_secs(10);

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
            .map_err(|_| anyhow!("the peer did not acknowledge the message in time"))?
            .map_err(|e| anyhow!("the peer did not acknowledge the message: {e}"))?;
        serde_json::from_slice(&reply)
            .map_err(|_| anyhow!("the peer did not acknowledge the message"))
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
        let bytes = serde_json::to_vec(&receipt).unwrap_or_default();
        if let Err(e) = stream.send(&bytes).await {
            debug!("Could not send a receipt to peer {peer}: {e}");
        }
    }
}
