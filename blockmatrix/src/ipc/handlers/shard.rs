// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Shard IPC handlers — local lookup and network fetch fallback.

use std::sync::Arc;

use anyhow::Context;
use tokio::sync::{Mutex, OnceCell};

use crate::blockchain::block::BlockAssetEntry;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use crate::network::shard_search::{get_from, Sources};
use hypermesh_lib::ContentHash;

/// Shards of an asset arrive side by side, and only one of them is to register it.
static REGISTERING: Mutex<()> = Mutex::const_new(());

/// Register shard-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // shard.fetch — look up a shard by its BLAKE3 hash, first in the local
    // ShardStore, then by requesting it from connected network peers.
    {
        let s = state.clone();
        handler.register(
            "shard.fetch",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_shard_fetch(params, &s).await })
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

async fn handle_shard_fetch(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let shard_id_hex = params["shard_id"]
        .as_str()
        .ok_or_else(|| rpc_err(INVALID_PARAMS, "missing 'shard_id' parameter"))?;

    let shard_id_bytes: [u8; 32] = hex::decode(shard_id_hex)
        .map_err(|e| rpc_err(INVALID_PARAMS, format!("invalid shard_id hex: {e}")))?
        .try_into()
        .map_err(|_| rpc_err(INVALID_PARAMS, "shard_id must be 32 bytes"))?;

    let shard = ContentHash(shard_id_bytes);
    let shard = ShardSources::of(state, vec![shard]).obtain(shard).await;
    let shard = shard.map_err(|e| rpc_err(-32001, format!("{e:#}")))?;
    let mut reply = serde_json::json!({
        "source": if shard.peer.is_some() { "network" } else { "local" },
        "data": hex::encode(&shard.data),
    });
    if let Some(peer) = shard.peer {
        reply["peer"] = peer.into();
        reply["announce_targets"] = shard.announce_targets.into();
    }
    Ok(reply)
}

/// A shard this node holds or has just fetched.
pub(super) struct ObtainedShard {
    pub(super) data: Vec<u8>,
    /// Short id of the peer that served it; `None` when it was held locally.
    peer: Option<String>,
    announce_targets: usize,
}

/// Where the shards of an asset are: here, or with peers, which are asked once for all of them.
pub(super) struct ShardSources<'a> {
    state: &'a DaemonState,
    shards: Vec<ContentHash>,
    peers: OnceCell<Sources>,
}

impl<'a> ShardSources<'a> {
    pub(super) fn of(state: &'a DaemonState, shards: Vec<ContentHash>) -> Self {
        Self {
            state,
            shards,
            peers: OnceCell::new(),
        }
    }

    /// Get one of the shards from the local store, or from a connected peer.
    pub(super) async fn obtain(&self, shard: ContentHash) -> anyhow::Result<ObtainedShard> {
        let state = self.state;
        if let Some(data) = state.shard_store.get(&shard).await {
            return Ok(ObtainedShard {
                data,
                peer: None,
                announce_targets: 0,
            });
        }
        let not_found = || {
            let name = hex::encode(shard.0);
            format!("shard {name} not found locally or on network")
        };
        let network = state.network.as_ref().with_context(not_found)?;
        let peers = self.peers.get_or_init(|| network.who_has(&self.shards));
        let having = peers.await.get(&shard).map_or(&[][..], Vec::as_slice);
        let found = get_from(having, shard).await.with_context(not_found)?;
        let announce_targets =
            seed_fetched_shard(state, network, &shard, &found.data, found.registration).await;
        Ok(ObtainedShard {
            data: found.data,
            peer: Some(hypermesh_lib::shorten(&found.peer, 8).to_string()),
            announce_targets,
        })
    }
}

/// Seed a freshly-fetched, BLAKE3-verified shard: cache it, and — ONLY when the
/// shard belongs to an asset registered (content-bound) on OUR chain — register
/// as a provider and re-announce (consumer-becomes-provider, R12).
///
/// A2 P1 gate: `blockchain.authorizes_shard` is the on-chain "signed-to-content"
/// authority. Every registering entry carries a validated, content-bound
/// StateProof (`content_binding_ok`), so a positive answer means the shard is
/// part of an asset whose registration this node verified. We become an
/// advertised PROVIDER only for such shards — matching the serve-auth invariant
/// (`peer_connection::authorize_shard_fetch` gates serving on the same
/// `authorizes_shard`). The DATA is always returned to the caller; only the
/// re-announce is gated. This ADDS a gate — it does not weaken the existing
/// BLAKE3 content check.
///
/// Returns the number of peers the announcement reached (0 when the shard is
/// not on-chain-authorized, no manager is wired, or there are no peers).
///
/// A6.6: `registration` is the shard's ONE on-chain registration as delivered
/// by the serving peer (or `None` for a bare / old-peer response). Before
/// re-announcing, this re-validates the delivered entry (zero-trust) and, when
/// it covers THIS shard, re-anchors it as a FRESH block on our own chain via
/// [`revalidate_and_register`] — which is what flips
/// [`reannounce_authorized`] to true so we legitimately become a mirror.
async fn seed_fetched_shard(
    state: &DaemonState,
    network: &Arc<crate::network::NetworkManager>,
    content_hash: &ContentHash,
    data: &[u8],
    registration: Option<BlockAssetEntry>,
) -> usize {
    // Always cache locally so repeat fetches hit the local store.
    state.shard_store.store(*content_hash, data.to_vec()).await;

    // A6.6: if the serving peer attached this shard's registration, re-validate
    // it and — when it legitimately covers this shard — write a fresh block onto
    // OUR chain so `authorizes_shard(content_hash)` becomes true. On any failed
    // check we log and skip registration (cache-only), preserving the pre-A6.6
    // behavior for bare / old-peer responses.
    if let Some(entry) = registration {
        let _one_at_a_time = REGISTERING.lock().await;
        revalidate_and_register(state, content_hash, entry).await;
    }

    // P1 signed-to-content gate on the become-provider path: only advertise as
    // a provider for shards of assets registered + content-bound on our chain.
    if !reannounce_authorized(state, content_hash).await {
        tracing::debug!(
            "Fetched shard {} cached but NOT re-announced (no content-bound asset on our chain)",
            hex::encode(&content_hash.0[..8]),
        );
        return 0;
    }

    let Some(ref mgr) = state.consumer_provider_manager else {
        // No manager wired (test fixtures / Private mode). Shard is already
        // cached above; nothing to announce.
        return 0;
    };

    let result = mgr
        .process_fetched_shards(vec![(*content_hash, data.to_vec())])
        .await;
    let Some(payload) = result.announcement_payload else {
        return 0;
    };

    let conns: Vec<Arc<stoq::Connection>> = network
        .get_connected_nodes()
        .await
        .into_iter()
        .filter_map(|n| n.connection.clone())
        .collect();
    crate::network::consumer_provider::broadcast_announcement(&payload, &conns).await
}

/// P1 signed-to-content gate for the become-provider re-announce.
///
/// Returns `true` only when the shard belongs to an asset registered +
/// content-bound on THIS node's chain (`blockchain.authorizes_shard`). This is
/// the same on-chain anchor the serve path enforces
/// (`peer_connection::authorize_shard_fetch`), factored out so the gate can be
/// tested independently of the network layer.
async fn reannounce_authorized(state: &DaemonState, content_hash: &ContentHash) -> bool {
    state.blockchain.authorizes_shard(&content_hash.0).await
}

/// A6.6 SECURITY-LOAD-BEARING: re-validate a peer-delivered registration and,
/// when it legitimately covers the fetched shard, re-anchor it as a FRESH block
/// on OUR chain. This is the torrent share-compute step: a node that TOUCHED a
/// vector (fetched a shard) re-derives that ONE asset's authorization onto its
/// own head — no whole-chain replication, no trust in the serving peer.
///
/// The delivered `entry` is NOT trusted. We independently check:
///  1. `entry.content_binding_ok()` — the state proof is bound to the entry's
///     own `asset_hash` (signed-to-content; a valid proof for asset A cannot be
///     replayed inside an entry claiming asset B).
///  2. the entry's `StoragePointer::Sharded.shard_hashes` CONTAINS the
///     `content_hash` of the shard we actually fetched — the registration MUST
///     be FOR this shard. A registration that does not cover it is rejected.
///  3. (delegated) `add_block` re-runs `content_binding_ok` AND
///     `state_proof.validate()` on every entry — the four-proof StateProof must
///     pass its own structural/temporal validation, and the fresh block must
///     link to our head. We rely on that as the final authority.
///
/// On ANY failed check we log and return `false` WITHOUT registering (the shard
/// stays cache-only, exactly as for a bare / old-peer response). Returns `true`
/// only when the shard is authorized on our chain afterward.
async fn revalidate_and_register(
    state: &DaemonState,
    content_hash: &ContentHash,
    entry: BlockAssetEntry,
) -> bool {
    use crate::blockchain::block::StoragePointer;

    // Already authorized (e.g. we published it, or a prior fetch registered it).
    // Nothing to do — do NOT append a duplicate block.
    if state.blockchain.authorizes_shard(&content_hash.0).await {
        return true;
    }

    // (1) Signed-to-content: the proof must be bound to the entry's asset_hash.
    if !entry.content_binding_ok() {
        tracing::warn!(
            "A6.6: delivered registration for shard {} is not content-bound — NOT registered",
            hex::encode(&content_hash.0[..8]),
        );
        return false;
    }

    // (2) The registration must actually COVER the shard we fetched: its
    // Sharded pointer must list this content hash. Reject registrations that
    // do not cover the shard (a peer must not register us for an asset whose
    // shard we never validated).
    let covers_shard = matches!(
        &entry.storage_pointer,
        StoragePointer::Sharded { shard_hashes, .. }
            if shard_hashes.iter().any(|h| h == &content_hash.0)
    );
    if !covers_shard {
        tracing::warn!(
            "A6.6: delivered registration does not cover fetched shard {} — NOT registered",
            hex::encode(&content_hash.0[..8]),
        );
        return false;
    }

    // (3) Re-anchor on OUR head. `add_block` re-runs content_binding_ok +
    // state_proof.validate() and enforces hash linkage; a fresh block is linked
    // to our current head (NOT A's block spliced in). This makes
    // `authorizes_shard(content_hash)` true for the shard we actually hold.
    match state.blockchain.add_block(vec![entry]).await {
        Ok(block) => {
            tracing::info!(
                "A6.6: re-anchored registration for shard {} on our chain (block #{})",
                hex::encode(&content_hash.0[..8]),
                block.index,
            );
            true
        }
        Err(e) => {
            tracing::warn!(
                "A6.6: add_block rejected delivered registration for shard {} — NOT a mirror: {e}",
                hex::encode(&content_hash.0[..8]),
            );
            false
        }
    }
}

#[cfg(test)]
#[path = "tests/shard.rs"]
mod tests;
