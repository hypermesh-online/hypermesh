// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Carries asset key requests to an owner, and the owner's answer back on the
//! same stream. What is asked and granted is decided in
//! [`key_desk`](crate::sharing::key_desk).

use anyhow::{anyhow, Result};
use std::time::Duration;
use tokio::time::timeout;
use tracing::debug;

use super::{NetworkManager, PeerContext};
use crate::sharing::key_desk::Answer;
use crate::sharing::key_exchange::{KeyReply, KeyRequest};
use hypermesh_lib::Why;

/// `[TAG_KEY_REQUEST][KeyRequest]`, answered with a `KeyReply`. Both are mostly
/// key material, which bincode keeps within one stream message; JSON does not.
pub(crate) const KEY_REQUEST_TAG: u8 = 0x56;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

impl NetworkManager {
    /// Put a key request to the owner it names, which must be connected.
    pub async fn request_asset_key(&self, request: &KeyRequest) -> Result<Answer> {
        let owner_pubkey = {
            let peers = self.authenticated_peers.read().await;
            let owner = peers.get(&request.owner);
            owner
                .map(|peer| peer.pubkey.clone())
                .ok_or_else(|| Why::NotReachable.says("it is not connected"))?
        };
        let mut stream = self
            .send_to_peer(
                &request.owner,
                KEY_REQUEST_TAG,
                &bincode::serialize(request)?,
            )
            .await?;
        let reply = timeout(REPLY_TIMEOUT, stream.receive())
            .await
            .map_err(|_| Why::NotReachable.says("it did not answer in time"))??;
        Ok(Answer {
            reply: bincode::deserialize(&reply)
                .map_err(|e| anyhow!("its answer is unreadable: {e}"))?,
            owner_pubkey,
        })
    }
}

/// Answer a peer's request for the key of one of our assets.
pub(super) async fn handle_key_request(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer: &str,
    ctx: &PeerContext,
) {
    let peer_pubkey = {
        let peers = ctx.authenticated_peers.read().await;
        peers.get(peer).map(|peer| peer.pubkey.clone())
    };
    let reply = match (bincode::deserialize(&data[1..]), peer_pubkey) {
        (Ok(request), Some(pubkey)) => ctx.key_desk.answer(&request, peer, &pubkey),
        (Err(e), _) => KeyReply::Refused(format!("the request is unreadable: {e}")),
        (_, None) => return, // It disconnected; nobody is left to answer.
    };
    let bytes = bincode::serialize(&reply).unwrap_or_default();
    if let Err(e) = stream.send(&bytes).await {
        debug!("Could not answer the key request of peer {peer}: {e}");
    }
}
