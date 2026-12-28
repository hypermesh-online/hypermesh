use super::*;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcRequest;

#[tokio::test]
async fn test_shard_fetch_missing() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "shard.fetch",
        serde_json::json!({ "shard_id": "aa".repeat(32) }),
    );
    let resp = handler.dispatch(req).await;
    // Should return error since shard doesn't exist
    assert!(resp.error.is_some());
}

#[tokio::test]
async fn test_shard_fetch_local() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    // Store a shard
    let data = vec![0xAB; 128];
    let hash = blake3::hash(&data);
    let content_hash = ContentHash(*hash.as_bytes());
    state.shard_store.store(content_hash, data.clone()).await;

    let req = RpcRequest::new(
        "shard.fetch",
        serde_json::json!({ "shard_id": hex::encode(hash.as_bytes()) }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "should succeed for local shard");
    let result = resp.result.expect("test: result present");
    assert_eq!(result["source"], "local");
    assert_eq!(result["data"], hex::encode(&data));
}

// ── A2: P1 signed-to-content re-announce gate ────────────────────────

/// Register a content-bound sharded asset on `state`'s chain so that
/// `authorizes_shard(shard_id)` is true for the given shard. Mirrors the
/// `chain.rs` `sharded_entry` helper, using `new_bound` so the
/// signed-to-content binding holds by construction.
async fn register_sharded_asset(state: &DaemonState, shard_id: [u8; 32]) {
    use crate::assets::core::AssetRegistration;
    use crate::blockchain::block::{Block, BlockAssetEntry, StoragePointer};
    use trustchain::proof_of_state::StateProof;

    let coord = state.coordinate;
    let reg = AssetRegistration::genesis(coord);
    let asset_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let state_proof = StateProof::default();
    let entry = BlockAssetEntry::new_bound(
        asset_hash,
        &state_proof,
        StoragePointer::Sharded {
            shard_hashes: vec![shard_id],
            placements: vec![coord],
        },
        reg,
    );

    // Binding must hold — this is the P1 invariant the gate depends on.
    assert!(
        entry.content_binding_ok(),
        "test fixture must be content-bound",
    );

    let head = state.blockchain.get_head().await.expect("test: head");
    let block = Block::new(1, vec![entry], head.hash.clone());
    state
        .blockchain
        .insert_block(block)
        .await
        .expect("test: insert sharded asset block");
}

/// The re-announce gate PASSES only when the shard belongs to an asset
/// registered + content-bound on our chain (`authorizes_shard`).
#[tokio::test]
async fn test_reannounce_gate_allows_onchain_content_bound_shard() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let shard_id = [0x77u8; 32];
    register_sharded_asset(&state, shard_id).await;

    assert!(
        reannounce_authorized(&state, &ContentHash(shard_id)).await,
        "an on-chain, content-bound shard must be re-announce-authorized",
    );
}

/// The re-announce gate REJECTS a shard whose asset is NOT registered
/// (content-bound) on our chain — the consumer caches the shard but does
/// NOT advertise itself as an authoritative provider. This proves the P1
/// signed-to-content gate is enforced on the become-provider path.
#[tokio::test]
async fn test_reannounce_gate_rejects_unbound_shard() {
    let state = crate::ipc::handlers::tests::test_state().await;

    // A shard with no registered, content-bound asset on our chain.
    let orphan_shard = [0xEEu8; 32];
    assert!(
        !reannounce_authorized(&state, &ContentHash(orphan_shard)).await,
        "a shard not content-bound on our chain must NOT be re-announced",
    );
}

// ── A6.6: peer-delivered registration re-validation + re-anchor ──────

/// Build a delivered registration entry EXACTLY as a serving node's chain
/// would carry it: a content-bound `StoragePointer::Sharded` entry listing
/// `covered_shards`, with a valid (add_block-passing) StateProof. This
/// mirrors `store.rs::register_sharded_asset_onchain` (`new_bound`) so the
/// signed-to-content binding holds and `add_block`'s `state_proof.validate()`
/// passes.
fn delivered_registration(
    coord: crate::matrix::coordinate::MatrixCoordinate,
    covered_shards: Vec<[u8; 32]>,
) -> BlockAssetEntry {
    use crate::assets::core::AssetRegistration;
    use crate::blockchain::block::StoragePointer;
    use trustchain::proof_of_state::StateProof;

    let reg = AssetRegistration::genesis(coord);
    let asset_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    BlockAssetEntry::new_bound(
        asset_hash,
        &StateProof::new_for_testing(),
        StoragePointer::Sharded {
            shard_hashes: covered_shards,
            placements: vec![coord],
        },
        reg,
    )
}

/// A6.6 POSITIVE: a delivered, content-bound registration that COVERS the
/// fetched shard is re-anchored on our chain — `authorizes_shard` flips to
/// true (we legitimately become a mirror). This is the exact re-seed gate
/// the E2E `announce_targets>0` path depends on.
#[tokio::test]
async fn test_revalidate_and_register_accepts_covering_registration() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let shard_id = [0x42u8; 32];
    let content_hash = ContentHash(shard_id);

    // Not authorized before delivery.
    assert!(
        !state.blockchain.authorizes_shard(&shard_id).await,
        "precondition: shard must not be authorized before delivery",
    );

    // Deliver a registration whose Sharded pointer LISTS this shard.
    let entry = delivered_registration(state.coordinate, vec![shard_id]);
    let registered = revalidate_and_register(&state, &content_hash, entry).await;

    assert!(
        registered,
        "a covering, content-bound registration must register"
    );
    assert!(
        state.blockchain.authorizes_shard(&shard_id).await,
        "after re-anchoring the delivered registration, the shard must be authorized on OUR chain",
    );
}

/// A6.6 NEGATIVE (the security assertion): a delivered registration whose
/// `shard_hashes` does NOT contain the fetched shard is REJECTED —
/// `authorizes_shard` stays false. A serving peer must not be able to
/// register us as a mirror for an asset whose shard we never validated.
#[tokio::test]
async fn test_revalidate_and_register_rejects_non_covering_registration() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let fetched_shard = [0x42u8; 32];
    let content_hash = ContentHash(fetched_shard);

    // The registration covers a DIFFERENT shard, not the one we fetched.
    let other_shard = [0x99u8; 32];
    let entry = delivered_registration(state.coordinate, vec![other_shard]);
    let registered = revalidate_and_register(&state, &content_hash, entry).await;

    assert!(
        !registered,
        "a registration that does not cover the fetched shard must be rejected",
    );
    assert!(
        !state.blockchain.authorizes_shard(&fetched_shard).await,
        "authorizes_shard must stay FALSE for a shard the registration does not cover",
    );
    // And the non-covered shard is not authorized either (nothing was written).
    assert!(
        !state.blockchain.authorizes_shard(&other_shard).await,
        "no block should have been appended for a rejected registration",
    );
}

/// A6.6: a delivered registration whose proof is NOT content-bound (the
/// signed-to-content half is broken) is rejected before any chain write.
#[tokio::test]
async fn test_revalidate_and_register_rejects_unbound_proof() {
    use crate::assets::core::AssetRegistration;
    use crate::blockchain::block::StoragePointer;
    use trustchain::proof_of_state::StateProof;

    let state = crate::ipc::handlers::tests::test_state().await;
    let shard_id = [0x42u8; 32];
    let content_hash = ContentHash(shard_id);

    // Hand-build an entry whose state_proof.file_hash does NOT equal
    // hex(asset_hash) — content_binding_ok() is false. (new_bound would fix
    // this, so we bypass it deliberately to exercise the guard.)
    let reg = AssetRegistration::genesis(state.coordinate);
    let asset_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let unbound = BlockAssetEntry {
        asset_hash,
        proof_hash: [0u8; 32],
        state_proof: StateProof::new_for_testing(), // file_hash != hex(asset_hash)
        signed_proof: None,
        storage_pointer: StoragePointer::Sharded {
            shard_hashes: vec![shard_id],
            placements: vec![state.coordinate],
        },
        registration: reg,
    };
    assert!(
        !unbound.content_binding_ok(),
        "test setup: entry must be unbound"
    );

    let registered = revalidate_and_register(&state, &content_hash, unbound).await;
    assert!(
        !registered,
        "an unbound-proof registration must be rejected"
    );
    assert!(
        !state.blockchain.authorizes_shard(&shard_id).await,
        "no block should have been appended for an unbound registration",
    );
}
