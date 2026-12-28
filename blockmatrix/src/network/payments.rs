// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Carries what one node says about an exchange to the other, and brings back whether it was
//! accepted. What it means is decided in [`crate::payments`].

use anyhow::{anyhow, Result};
use caesar::exchange::Step;

use super::receipt::Receipt;
use super::{NetworkManager, PeerContext};

/// `[TAG_PAYMENT][Step in JSON]`, answered with a [`Receipt`].
pub(crate) const PAYMENT_TAG: u8 = 0x59;

impl NetworkManager {
    /// Tell the peer `node`, which must be connected. An error inside means that it refused.
    pub(crate) async fn tell_about_exchange(&self, node: &str, step: &Step) -> Result<Result<()>> {
        let step = serde_json::to_vec(step)?;
        let mut stream = self.send_to_peer(node, PAYMENT_TAG, &step).await?;
        Ok(Receipt::read(&mut stream).await?.accepted())
    }
}

/// Take what a peer says about an exchange.
pub(super) async fn handle_payment(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    ctx: &PeerContext,
) {
    let outcome = match (&ctx.payments, serde_json::from_slice(&data[1..])) {
        (None, _) => Err(anyhow!("this node takes no payments")),
        (_, Err(e)) => Err(anyhow!("the statement is unreadable: {e}")),
        (Some(desk), Ok(step)) => desk.hear(peer, step).await,
    };
    Receipt::reply(outcome, stream, peer).await;
}
