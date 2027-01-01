// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Carries a question about certificates and names to an asset's owner, and
//! the owner's answer back on the same stream. What they say is decided in
//! [`crate::certificates`].

use std::time::Duration;

use anyhow::{anyhow, Result};
use tokio::time::timeout;
use tracing::debug;

use super::{NetworkManager, PeerContext};
use crate::certificates::{Answer, Question};

/// `[TAG_CERTIFICATE][Question]`, answered with an `Answer`, both in bincode.
pub(crate) const CERTIFICATE_TAG: u8 = 0x57;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// A page of a log is the largest answer.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;

impl NetworkManager {
    /// Ask the node `owner`, which must be connected.
    pub async fn ask_for_certificate(&self, owner: &str, question: &Question) -> Result<Answer> {
        let question = bincode::serialize(question)?;
        let mut stream = self.send_to_peer(owner, CERTIFICATE_TAG, &question).await?;
        let reply = timeout(REPLY_TIMEOUT, stream.receive_limited(MAX_REPLY_BYTES))
            .await
            .map_err(|_| anyhow!("{owner} did not answer in time"))??;
        bincode::deserialize(&reply).map_err(|e| anyhow!("{owner}'s answer is unreadable: {e}"))
    }

    /// The nodes that are connected and proved who they are.
    pub async fn authenticated_peer_ids(&self) -> Vec<String> {
        let peers = self.authenticated_peers.read().await;
        peers.keys().cloned().collect()
    }

    /// The FALCON-1024 key a connected peer proved to hold.
    pub async fn peer_public_key(&self, node_id: &str) -> Option<Vec<u8>> {
        let peers = self.authenticated_peers.read().await;
        peers.get(node_id).map(|peer| peer.pubkey.clone())
    }
}

/// Answer a peer that asks about certificates for our assets.
pub(super) async fn handle_certificate_question(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    ctx: &PeerContext,
) {
    let Some(desk) = &ctx.certificates else {
        return;
    };
    let public_key = {
        let peers = ctx.authenticated_peers.read().await;
        peers.get(peer).map(|peer| peer.pubkey.clone())
    };
    let address = {
        let nodes = ctx.connected_nodes.read().await;
        nodes.get(peer).map(|node| node.address.ip())
    };
    let (Some(public_key), Some(address)) = (public_key, address) else {
        return; // It disconnected; nobody is left to answer.
    };
    let answer = match bincode::deserialize(&data[1..]) {
        Ok(question) => {
            let address = Some(address);
            desk.answer(&question, peer, &public_key, address).await
        }
        Err(e) => Answer::Refused(format!("the question is unreadable: {e}")),
    };
    let bytes = bincode::serialize(&answer).unwrap_or_default();
    if let Err(e) = stream.send(&bytes).await {
        debug!("Could not answer peer {peer} about a certificate: {e}");
    }
}
