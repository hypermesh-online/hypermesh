use super::*;
use crate::messaging::store::MessageStore;
use crate::network::peer_auth::AuthenticatedPeers;
use crate::network::receipt::Receipt;
use crate::sharing::inbox::InboxStore;

/// What one peer may leave in memory here.
const MAX_ROTATION_BYTES: usize = 16 * 1024;
const MAX_ROTATIONS: usize = 64;

pub(in crate::network::message_handlers) async fn handle_key_rotation(
    data: &[u8],
    peer_node_id: &str,
    ctx: &PeerContext,
) -> Result<()> {
    if !(2..=MAX_ROTATION_BYTES).contains(&data.len()) {
        return Err(anyhow!("a key rotation of {} bytes", data.len()));
    }
    let msg_data = &data[1..];
    let rotation: serde_json::Value =
        serde_json::from_slice(msg_data).map_err(|e| anyhow!("Invalid key rotation JSON: {e}"))?;

    let old_fp = rotation
        .get("old_key_fingerprint")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let new_fp = rotation
        .get("new_key_fingerprint")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let reason = rotation
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    log_key_rotation(peer_node_id, old_fp, new_fp, reason);

    // Store in peer's rotation chain
    if let Some(ref chains) = ctx.rotation_chains {
        let mut chains = chains.write().await;
        let chain = chains
            .entry(peer_node_id.to_string())
            .or_insert_with(Vec::new);
        if chain.len() >= MAX_ROTATIONS {
            return Err(anyhow!(
                "a peer's {MAX_ROTATIONS} key rotations are all that is kept"
            ));
        }
        append_rotation(chain, &rotation, peer_node_id, old_fp);
    }

    Ok(())
}

pub(in crate::network::message_handlers) async fn handle_share_invite(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer_node_id: &str,
    ctx: &PeerContext,
) {
    let outcome = match &ctx.inbox_store {
        Some(inbox) => accept_share_invite(&data[1..], peer_node_id, &Us::of(ctx), inbox).await,
        None => Err(anyhow!("this node keeps no inbox")),
    };
    Receipt::reply(outcome, stream, peer_node_id).await;
}

/// This node, as far as judging what a peer sends us needs it.
struct Us<'a> {
    node_id: &'a str,
    peers: &'a AuthenticatedPeers,
}

impl<'a> Us<'a> {
    fn of(ctx: &'a PeerContext) -> Self {
        Self {
            node_id: &ctx.node_id,
            peers: &ctx.authenticated_peers,
        }
    }
}

async fn accept_share_invite(
    json: &[u8],
    peer_node_id: &str,
    us: &Us<'_>,
    inbox: &InboxStore,
) -> Result<()> {
    let invite: crate::sharing::invite::ShareInvite =
        serde_json::from_slice(json).map_err(|e| anyhow!("unreadable share invite: {e}"))?;
    check_addressing(
        &invite.sender_node_id,
        &invite.recipient_node_id,
        peer_node_id,
        us,
    )?;
    if !invite.verify_signature(&peer_pubkey(peer_node_id, us).await?) {
        return Err(anyhow!("the invite's signature is not the sender's"));
    }
    // Ids are the sender's to choose: one that is taken may be a resend, but
    // it must never replace what we already hold.
    if let Some(held) = inbox.get(&invite.invite_id).await {
        return same_or_refuse(held.signature == invite.signature);
    }
    info!(
        "Received share invite {} from {peer_node_id} for asset {}",
        invite.invite_id, invite.asset_id,
    );
    inbox.receive(invite).await
}

/// A peer may only speak for itself, and only to us.
fn check_addressing(sender: &str, recipient: &str, peer: &str, us: &Us<'_>) -> Result<()> {
    if sender != peer {
        return Err(anyhow!("the sender is not the peer that delivered it"));
    }
    if recipient != us.node_id {
        return Err(anyhow!("it is addressed to another node"));
    }
    Ok(())
}

async fn peer_pubkey(peer_node_id: &str, us: &Us<'_>) -> Result<Vec<u8>> {
    let peers = us.peers.read().await;
    let peer = peers.get(peer_node_id);
    peer.map(|p| p.pubkey.clone())
        .ok_or_else(|| anyhow!("the sender is no longer authenticated"))
}

fn same_or_refuse(same: bool) -> Result<()> {
    if same {
        return Ok(());
    }
    Err(anyhow!("this id is already taken by a different one"))
}

pub(in crate::network::message_handlers) async fn handle_transfer_message(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer_node_id: &str,
    _ctx: &PeerContext,
) {
    let short_id = hypermesh_lib::shorten(peer_node_id, 8);

    let msg: MatrixMessage = match serde_json::from_slice(data) {
        Ok(m) => m,
        Err(e) => {
            warn!("Invalid transfer message from {}: {}", short_id, e);
            return;
        }
    };

    match msg {
        MatrixMessage::TransferRequest {
            transfer_id,
            asset_id,
            source_scope,
            target_scope,
            ..
        } => {
            info!(
                "Transfer request {} from {}: asset={} ({} -> {})",
                transfer_id, short_id, asset_id, source_scope, target_scope,
            );

            respond_to_transfer(transfer_id, stream, short_id).await;
        }
        MatrixMessage::TransferResponse {
            transfer_id,
            accepted,
            ..
        } => {
            info!(
                "Transfer response {} from {}: accepted={}",
                transfer_id, short_id, accepted,
            );
        }
        _ => {
            debug!("Non-transfer message on TAG_TRANSFER from {}", short_id);
        }
    }
}

pub(in crate::network::message_handlers) async fn handle_direct_message(
    data: &[u8],
    stream: &mut stoq::Stream,
    peer_node_id: &str,
    ctx: &PeerContext,
) {
    let outcome = match &ctx.message_store {
        Some(store) => accept_direct_message(&data[1..], peer_node_id, &Us::of(ctx), store).await,
        None => Err(anyhow!("this node keeps no messages")),
    };
    Receipt::reply(outcome, stream, peer_node_id).await;
}

async fn accept_direct_message(
    json: &[u8],
    peer_node_id: &str,
    us: &Us<'_>,
    store: &MessageStore,
) -> Result<()> {
    let msg: crate::messaging::message::DirectMessage =
        serde_json::from_slice(json).map_err(|e| anyhow!("unreadable message: {e}"))?;
    check_addressing(
        &msg.sender_node_id,
        &msg.recipient_node_id,
        peer_node_id,
        us,
    )?;
    if !msg.verify_signature(&peer_pubkey(peer_node_id, us).await?) {
        return Err(anyhow!("the message's signature is not the sender's"));
    }
    if let Some(held) = store.get(&msg.message_id).await {
        return same_or_refuse(held.signature == msg.signature);
    }
    info!("Received message {} from {peer_node_id}", msg.message_id);
    store.receive(msg).await
}

fn log_key_rotation(peer_node_id: &str, old_fp: &str, new_fp: &str, reason: &str) {
    let short_peer = hypermesh_lib::shorten(peer_node_id, 8);
    let short_old = hypermesh_lib::shorten(old_fp, 8);
    let short_new = hypermesh_lib::shorten(new_fp, 8);
    info!(
        peer = %short_peer,
        reason = reason,
        "Received key rotation: {} -> {}",
        short_old,
        short_new,
    );
}

fn append_rotation(
    chain: &mut Vec<serde_json::Value>,
    rotation: &serde_json::Value,
    peer_node_id: &str,
    old_fp: &str,
) {
    chain.push(rotation.clone());

    // Split-brain detection: previous rotation's new_key should match
    // this rotation's old_key.
    if chain.len() > 1 {
        let prev = &chain[chain.len() - 2];
        let prev_new = prev
            .get("new_key_fingerprint")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if prev_new != old_fp && !prev_new.is_empty() {
            warn!(
                peer = peer_node_id,
                "SPLIT-BRAIN DETECTED: rotation chain discontinuity. Expected old_fp={}, got {}",
                prev_new,
                old_fp,
            );
        }
    }
}

async fn respond_to_transfer(transfer_id: String, stream: &mut stoq::Stream, short_id: &str) {
    // Alpha: accept all transfer requests. Full PoS bilateral
    // validation will gate acceptance in production.
    let response = MatrixMessage::TransferResponse {
        transfer_id,
        accepted: true,
        target_proof_bytes: Vec::new(),
    };
    let reply = match serde_json::to_vec(&response) {
        Ok(d) => d,
        Err(e) => {
            warn!("Failed to serialize transfer response: {}", e);
            return;
        }
    };
    let mut tagged = Vec::with_capacity(1 + reply.len());
    tagged.push(super::super::protocol::TAG_TRANSFER);
    tagged.extend_from_slice(&reply);
    if let Err(e) = stream.send(&tagged).await {
        warn!("Failed to send transfer response to {}: {}", short_id, e);
    }
}

#[cfg(test)]
#[path = "tests/messaging.rs"]
mod tests;
