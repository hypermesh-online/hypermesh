// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Share IPC handlers: send, revoke, inbox, accept, reject.
//!
//! Exposes P2P file-sharing operations over JSON-RPC 2.0, wired to the
//! `sharing` module (P3, R6 instruction-based retrieval).
//!
//! ## Transmission-payload model (F5)
//!
//! No file bytes are sent. `share.send` signs a [`ShareInvite`] holding the
//! shard map (what to locate, and its BLAKE3 hashes) and delivers it over
//! `TAG_SHARE_INVITE`. It carries no key: `share.accept` asks the owner for one
//! with a one-time key (see [`key_exchange`](crate::sharing::key_exchange)) and
//! writes a local shard map. `share.revoke` ends that. `share.inbox` and
//! `share.reject` work on the [`InboxStore`](crate::sharing::inbox::InboxStore).

use hypermesh_lib::Why;
use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use crate::network::message_handlers::TAG_SHARE_INVITE;
use crate::sharing::grants::DEFAULT_VALID_SECS;
use crate::sharing::invite::ShareInvite;
use crate::sharing::shard_map::ShardMap;

/// Register share-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // share.send -- create and send a share invite to a peer
    {
        let s = state.clone();
        handler.register(
            "share.send",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_send(params, &s).await })
            }),
        );
    }

    // share.revoke -- stop giving a peer the key to an asset
    {
        let s = state.clone();
        handler.register(
            "share.revoke",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_revoke(params, &s).await })
            }),
        );
    }

    // share.list -- who may open which of this node's assets
    {
        let s = state.clone();
        handler.register(
            "share.list",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_list(params, &s).await })
            }),
        );
    }

    // share.inbox -- list pending received invites
    {
        let s = state.clone();
        handler.register(
            "share.inbox",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_inbox(params, &s).await })
            }),
        );
    }

    // share.accept -- accept a received share invite
    {
        let s = state.clone();
        handler.register(
            "share.accept",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_accept(params, &s).await })
            }),
        );
    }

    // share.reject -- reject/dismiss a received share invite
    {
        let s = state.clone();
        handler.register(
            "share.reject",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_share_reject(params, &s).await })
            }),
        );
    }
}

fn rpc_err(code: i64, message: impl Into<String>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
        data: None,
    }
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    rpc_err(INTERNAL_ERROR, format!("{e:#}"))
}

fn required<'a>(params: &'a serde_json::Value, name: &str) -> Result<&'a str, RpcError> {
    params[name].as_str().ok_or_else(|| {
        rpc_err(
            INVALID_PARAMS,
            format!("missing or invalid '{name}' parameter"),
        )
    })
}

/// How long the recipient may use the key each time it asks for one.
fn valid_secs(params: &serde_json::Value) -> Result<u64, RpcError> {
    match &params["valid_secs"] {
        serde_json::Value::Null => Ok(DEFAULT_VALID_SECS),
        given => given.as_u64().filter(|secs| *secs > 0).ok_or_else(|| {
            rpc_err(
                INVALID_PARAMS,
                "'valid_secs' must be a whole number above 0",
            )
        }),
    }
}

/// Handle `share.send` -- build and deliver a transmission payload to a peer.
///
/// Params:
///   - `asset_id` (string, required): Asset to share (must be stored locally)
///   - `recipient` (string, required): Recipient node ID
///   - `valid_secs` (u64, optional): how long the recipient may use the key
///     each time it asks for one (default 24 hours)
///   - `asset_name` (string, optional): what the invite calls it, if not what it was stored as
async fn handle_share_send(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let asset_id = required(&params, "asset_id")?;
    let recipient = super::a_node(&params, "recipient")?;
    let map = state
        .shard_files()
        .load_map(asset_id)
        .map_err(RpcError::from)?;

    if let Some(owner) = &map.key_owner {
        return Err(rpc_err(
            INVALID_PARAMS,
            format!("asset {asset_id} belongs to {owner}: only its owner can share its key"),
        ));
    }

    if !is_served(state, &map).await {
        return Err(rpc_err(
            INVALID_PARAMS,
            format!(
                "asset {asset_id} is not on the network: it was stored for this device only, \
                 or while the node was not running"
            ),
        ));
    }

    // From here on the recipient may ask for the key, which an asset stored in
    // the clear does not have, and for a certificate.
    let encrypted = !map.is_cleartext();
    let valid_secs = valid_secs(&params)?;
    let desk = state.key_desk();
    desk.allow(asset_id, recipient, valid_secs)
        .map_err(internal)?;
    let asset_name = params["asset_name"].as_str().or(map.name.as_deref());
    let asset_name = asset_name.unwrap_or(asset_id);
    let invite = signed_invite(state, &map, recipient, asset_name).map_err(internal)?;
    let wire = serde_json::to_vec(&invite).map_err(internal)?;

    // Kept first: whatever happens from here on, it arrives.
    let waiting = state.waiting_invites();
    waiting.keep(recipient, asset_id, &wire).map_err(internal)?;
    let delivery = match &state.network {
        Some(network) => {
            network
                .deliver_to_peer(recipient, TAG_SHARE_INVITE, &wire)
                .await
        }
        None => Err(anyhow::anyhow!("this node is running without a network")),
    };
    let mut response = serde_json::json!({
        "invite_id": invite.invite_id,
        "asset_id": asset_id,
        "recipient": recipient,
        "sender": invite.sender_node_id,
        "encrypted": encrypted,
        "key_valid_secs": encrypted.then_some(valid_secs),
        "shard_count": map.shard_count,
        "signed": true,
        "invite_bytes": wire.len(),
        "delivered": delivery.is_ok(),
        "status": if delivery.is_ok() { "delivered" } else { "waiting" },
    });
    match delivery {
        Ok(()) => waiting.forget(recipient, asset_id).map_err(internal)?,
        Err(e) => {
            response["delivery_error"] =
                format!("{e:#}. It goes out by itself once that node is linked to yours").into();
        }
    }
    Ok(response)
}

/// Whether peers can get the asset's shards from this node.
async fn is_served(state: &DaemonState, map: &ShardMap) -> bool {
    for hash in &map.shard_hashes {
        let mut shard = [0u8; 32];
        let known = hex::decode_to_slice(hash, &mut shard).is_ok();
        // Every one: assets that begin alike have shards in common.
        if !known || !state.blockchain.authorizes_shard(&shard).await {
            return false;
        }
    }
    true
}

/// Build the invite for `recipient` and sign it as this node.
///
/// The map that travels says whom to ask for the key, if there is one. Our own
/// wrapped key never leaves the node.
fn signed_invite(
    state: &DaemonState,
    map: &ShardMap,
    recipient: &str,
    asset_name: &str,
) -> anyhow::Result<ShareInvite> {
    let identity = state.keys().identity()?;
    let travel_map = ShardMap {
        name: None,
        key_envelope: None,
        key_owner: (!map.is_cleartext()).then(|| identity.node_id.clone()),
        ..map.clone()
    };
    let mut id = blake3::Hasher::new();
    id.update(map.asset_id.as_bytes());
    id.update(identity.node_id.as_bytes());
    id.update(recipient.as_bytes());
    let now = chrono::Utc::now();
    id.update(&now.timestamp_nanos_opt().unwrap_or_default().to_le_bytes());

    let mut invite = ShareInvite::new(
        format!("inv-{}", &id.finalize().to_hex()[..16]),
        map.asset_id.clone(),
        identity.node_id.clone(),
        None,
        recipient.to_string(),
        asset_name.to_string(),
        map.original_size as u64,
        map.shard_count as u32,
        serde_json::to_vec(&travel_map)?,
        now.timestamp(),
    );
    invite.sign(&identity)?;
    Ok(invite)
}

/// Handle `share.revoke` -- stop giving a peer the key to an asset.
///
/// The key it holds now stays usable until it expires; it gets no other. Its
/// certificates for the asset are revoked at once.
///
/// Params:
///   - `asset_id` (string, required)
///   - `recipient` (string, required): node ID it was shared with
async fn handle_share_revoke(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let asset_id = required(&params, "asset_id")?;
    let recipient = super::a_node(&params, "recipient")?;
    state
        .waiting_invites()
        .forget(recipient, asset_id)
        .map_err(internal)?;
    let revoked = state
        .key_desk()
        .revoke(asset_id, recipient)
        .map_err(internal)?;
    let certificates = match &state.certificates {
        Some(desk) => desk
            .authority
            .revoke_all(asset_id, recipient, "the asset is no longer shared")
            .map_err(internal)?,
        None => 0,
    };
    Ok(serde_json::json!({
        "asset_id": asset_id,
        "recipient": recipient,
        "revoked": revoked,
        "certificates_revoked": certificates,
    }))
}

/// Handle `share.list` -- who may open which of this node's assets.
///
/// Params:
///   - `asset_id` (string, optional): only who may open this one
async fn handle_share_list(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let files = state.shard_files();
    let only = match &params["asset_id"] {
        serde_json::Value::Null => None,
        _ => Some(required(&params, "asset_id")?),
    };
    if let Some(asset_id) = only {
        files.load_map(asset_id).map_err(RpcError::from)?;
    }
    let waiting = state.waiting_invites();
    let mut shares = Vec::new();
    for grant in state.key_desk().grants(only).map_err(internal)? {
        let map = files.load_map(&grant.asset_id).ok();
        let encrypted = map.as_ref().is_some_and(|map| !map.is_cleartext());
        shares.push(serde_json::json!({
            "asset_id": grant.asset_id,
            "asset_name": map.and_then(|map| map.name),
            "recipient": grant.node,
            "encrypted": encrypted,
            "key_valid_secs": encrypted.then_some(grant.valid_secs),
            "delivered": !waiting.holds(&grant.node, &grant.asset_id),
        }));
    }
    Ok(serde_json::json!({ "count": shares.len(), "shares": shares }))
}

/// Handle `share.inbox` -- list pending received share invites.
///
/// Params (all optional):
///   - `limit` (u64): Max invites to return (default 50)
async fn handle_share_inbox(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

    let inbox = match state.inbox_store.as_ref() {
        Some(inbox) => inbox,
        None => {
            // No inbox configured (e.g. Device-only node without networking).
            return Ok(serde_json::json!({
                "invites": [],
                "count": 0,
                "limit": limit,
            }));
        }
    };

    let invites = inbox.list().await;
    let count = invites.len();
    let items: Vec<serde_json::Value> = invites
        .into_iter()
        .take(limit)
        .map(|inv| {
            let encrypted = shared_map(&inv).is_ok_and(|map| !map.is_cleartext());
            serde_json::json!({
                "invite_id": inv.invite_id,
                "asset_id": inv.asset_id,
                "asset_name": inv.asset_name,
                "asset_size": inv.asset_size,
                "shard_count": inv.shard_count,
                "sender_node_id": inv.sender_node_id,
                "sender_name": inv.sender_name,
                "encrypted": encrypted,
                "created_at": inv.created_at,
            })
        })
        .collect();

    Ok(serde_json::json!({
        "invites": items,
        "count": count,
        "limit": limit,
    }))
}

/// Handle `share.accept` -- accept a received transmission payload.
///
/// Params:
///   - `invite_id` (string, required): ID of the invite to accept
///
/// Flow: look up the invite, ask its sender for the key, write a local shard
/// map, and remove the invite from the inbox. The recipient can then `fetch`
/// the asset. If the sender cannot be asked, or refuses, the invite stays.
async fn handle_share_accept(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let invite_id = required(&params, "invite_id")?;
    let inbox = state
        .inbox_store
        .as_ref()
        .ok_or_else(|| rpc_err(INTERNAL_ERROR, "sharing inbox not configured on this node"))?;
    let invite = inbox
        .get(invite_id)
        .await
        .ok_or_else(|| Why::NotFound.says(format!("invite {invite_id} not found")))?;

    let map = accept(state, &invite).await?;
    inbox.remove(invite_id).await;

    Ok(serde_json::json!({
        "invite_id": invite_id,
        "asset_id": map.asset_id,
        "shard_count": map.shard_count,
        "encrypted": !map.is_cleartext(),
        "status": "accepted",
    }))
}

/// Take the shared asset's key and map into our keeping.
async fn accept(state: &DaemonState, invite: &ShareInvite) -> anyhow::Result<ShardMap> {
    let mut map = shared_map(invite)?;
    map.name = Some(invite.asset_name.clone()).filter(|name| *name != map.asset_id);
    let files = state.shard_files();
    if files.has_map(&map.asset_id) {
        let held = files.load_map(&map.asset_id)?;
        if held.key_owner.is_none() {
            // We hold this asset ourselves, with a key that does not expire.
            return Ok(held);
        }
    }
    if let Some(owner) = &map.key_owner {
        // Always a new key: one we still hold may be for another encryption of
        // the same asset.
        let ask = |request| state.ask_owner(request);
        let handed = state.key_desk().borrow(owner, &map.asset_id, ask).await?;
        map.kept_by = handed.kept_by;
        state.file_record(owner, &map.asset_id, handed.record).await;
    }
    files.save_map(&map)?;
    Ok(map)
}

/// The shard map an invite carries, if it is one its sender may send.
fn shared_map(invite: &ShareInvite) -> anyhow::Result<ShardMap> {
    let map: ShardMap = serde_json::from_slice(&invite.shard_map_json)?;
    anyhow::ensure!(
        map.asset_id == invite.asset_id,
        "the invite names asset {} but maps {}",
        invite.asset_id,
        map.asset_id
    );
    let theirs = map.key_owner.as_ref();
    anyhow::ensure!(
        map.key_envelope.is_none() && theirs.is_none_or(|owner| *owner == invite.sender_node_id),
        "only the owner of asset {} can share its key",
        map.asset_id
    );
    Ok(map)
}

/// Handle `share.reject` -- reject/dismiss a received share invite.
///
/// Params:
///   - `invite_id` (string, required): ID of the invite to reject
async fn handle_share_reject(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let invite_id = params
        .get("invite_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| rpc_err(INVALID_PARAMS, "missing or invalid 'invite_id' parameter"))?;

    let removed = match state.inbox_store.as_ref() {
        Some(inbox) => inbox.remove(invite_id).await.is_some(),
        None => false,
    };

    Ok(serde_json::json!({
        "invite_id": invite_id,
        "removed": removed,
        "status": "rejected",
    }))
}

#[cfg(test)]
#[path = "tests/share.rs"]
mod tests;
