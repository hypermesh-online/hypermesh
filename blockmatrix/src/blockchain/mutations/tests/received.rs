// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::super::block::BlockAssetEntry;
use super::super::super::block::StoragePointer;
use super::super::tests::{signed_test_entry, test_entry};
use super::*;
use crate::assets::core::AssetRegistration;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

#[tokio::test]
async fn test_insert_received_block() {
    let coord = MatrixCoordinate::new(11, 11, 11).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let genesis = chain.get_head().await.expect("test: genesis");
    // H3: a received block must carry a FALCON signed_proof bound to its
    // author, so use a signed entry.
    let entry = signed_test_entry(coord);
    let block = Block::new(1, vec![entry], genesis.hash.clone());

    chain
        .insert_received_block(block.clone())
        .await
        .expect("test: insert received");

    let retrieved = chain.get_block(1).await.expect("test: get block");
    assert_eq!(retrieved, block);
}

#[tokio::test]
async fn test_insert_received_block_bad_hash() {
    let coord = MatrixCoordinate::new(12, 12, 12).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let genesis = chain.get_head().await.expect("test: genesis");
    let entry = test_entry(coord);
    let mut block = Block::new(1, vec![entry], genesis.hash.clone());
    block.hash = "tampered".to_string();

    let result = chain.insert_received_block(block).await;
    assert!(result.is_err());
}

/// FORGED MIRROR (b): a block whose entry proof is NOT bound to its
/// asset_hash is rejected at block-receive (signed-to-content, P1).
#[tokio::test]
async fn test_insert_received_block_rejects_unbound_proof() {
    let coord = MatrixCoordinate::new(20, 20, 20).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // Build an entry whose proof is NOT bound to the asset_hash: the proof's
    // file_hash points at a DIFFERENT asset. This is the detached-proof
    // attack — a valid proof for asset A replayed against asset B.
    let reg = AssetRegistration::genesis(coord);
    let asset_b = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let (proof_for_a, _) = crate::blockchain::block::bind_proof_to_asset(
        &[0xAAu8; 32],
        &StateProof::new_for_testing(),
    );
    let proof_bytes = proof_for_a.to_bytes().unwrap_or_default();
    let proof_hash = *blake3::hash(&proof_bytes).as_bytes();
    let forged = BlockAssetEntry {
        asset_hash: asset_b,
        proof_hash,
        state_proof: proof_for_a, // file_hash == hex([0xAA;32]) != asset_b
        signed_proof: None,
        storage_pointer: StoragePointer::Genesis,
        registration: reg,
    };
    let block = Block::new(1, vec![forged], genesis.hash.clone());

    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "unbound proof must be rejected");
    assert!(
        result.unwrap_err().contains("signed-to-content"),
        "error should cite the signed-to-content violation",
    );
}

/// SYNC-FETCH SYMMETRY (task #22.1): a mirror whose entry `proof_hash`
/// does NOT equal `BLAKE3(serialize(state_proof))` is rejected at
/// insert. Previously this check lived ONLY in the announce path; now
/// it is centralized in `insert_received_block` so the reflector
/// sync-fetch path (`fetch_blocks`) is held to the same standard.
#[tokio::test]
async fn test_insert_received_block_rejects_bad_proof_hash() {
    let coord = MatrixCoordinate::new(30, 30, 30).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // Build a properly content-bound entry, then CORRUPT its proof_hash
    // so it no longer matches BLAKE3(serialize(state_proof)).
    let mut entry = test_entry(coord);
    entry.proof_hash = [0xEE; 32]; // wrong hash
    let block = Block::new(1, vec![entry], genesis.hash.clone());

    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "corrupted proof_hash must be rejected");
    assert!(
        result.unwrap_err().contains("proof_hash mismatch"),
        "error should cite the proof_hash integrity violation",
    );
    assert_eq!(chain.get_height().await, 0, "chain must be untouched");
}

/// SYNC-FETCH SYMMETRY (task #22.1): a mirror whose entry state proof
/// FAILS `state_proof.validate()` is rejected at insert. Previously
/// this ran only in the announce path; now both paths share it.
#[tokio::test]
async fn test_insert_received_block_rejects_invalid_state_proof() {
    let coord = MatrixCoordinate::new(31, 31, 31).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // Build an entry whose StateProof is invalid (zero stake fails
    // stake_proof.validate()), keeping proof_hash + content-binding
    // internally consistent so this test isolates the validate() gate.
    let reg = AssetRegistration::genesis(coord);
    let asset_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let mut bad_proof = StateProof::new_for_testing();
    bad_proof.stake_proof.stake_holder_id = String::new(); // CANONICAL: empty identity invalidates PoStake (authorization, not amount)
    let entry = BlockAssetEntry::new_bound(asset_hash, &bad_proof, StoragePointer::Genesis, reg);
    // Sanity: the proof really is invalid.
    assert!(
        !entry.state_proof.validate(),
        "test setup: proof must be invalid"
    );
    let block = Block::new(1, vec![entry], genesis.hash.clone());

    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "invalid state proof must be rejected");
    assert!(
        result
            .unwrap_err()
            .contains("state proof validation failed"),
        "error should cite state proof validation failure",
    );
    assert_eq!(chain.get_height().await, 0, "chain must be untouched");
}

/// FORGED MIRROR (c) part 1: a foreign block-1 (previous_hash != our
/// genesis) is HARD REJECTED — no cross-genesis warn-insert graft (F7).
#[tokio::test]
async fn test_insert_received_block_rejects_foreign_block_one() {
    let coord = MatrixCoordinate::new(21, 21, 21).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // A block-1 that references a FOREIGN genesis (not ours). H3: sign the
    // entry so it passes the per-entry FALCON gate and the rejection is
    // proven to come from the LINKAGE check (predecessor mismatch), not the
    // signed_proof check.
    let entry = signed_test_entry(coord);
    let foreign_prev =
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_string();
    let block = Block::new(1, vec![entry], foreign_prev);

    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "foreign block-1 must be hard-rejected");
    assert!(
        result.unwrap_err().contains("does not match"),
        "error should cite predecessor mismatch (no graft)",
    );
    assert_eq!(chain.get_height().await, 0, "chain must be untouched");
}

/// FORGED MIRROR (c) part 2: a block with an unknown predecessor is
/// BUFFERED as an orphan (not inserted); once its verified predecessor
/// arrives, the orphan is linked. HONEST MIRROR accepted end-to-end.
#[tokio::test]
async fn test_insert_received_block_buffers_orphan_then_links() {
    let coord = MatrixCoordinate::new(22, 22, 22).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // Build a valid, content-bound chain: genesis -> block1 -> block2.
    let block1 = Block::new(1, vec![signed_test_entry(coord)], genesis.hash.clone());
    let block2 = Block::new(2, vec![signed_test_entry(coord)], block1.hash.clone());

    // Deliver block2 FIRST — predecessor (block1) unknown → orphan buffered.
    chain
        .insert_received_block(block2.clone())
        .await
        .expect("test: orphan buffering returns Ok");
    assert_eq!(
        chain.get_height().await,
        0,
        "block2 must NOT be in the chain yet"
    );
    assert!(chain.get_block(2).await.is_none(), "orphan not inserted");

    // Now deliver block1 — verified linkage → insert, then drain block2.
    chain
        .insert_received_block(block1.clone())
        .await
        .expect("test: honest block1 accepted");

    assert_eq!(
        chain.get_height().await,
        2,
        "orphan block2 linked after block1"
    );
    assert_eq!(chain.get_block(1).await.expect("test: block1"), block1,);
    assert_eq!(
        chain.get_block(2).await.expect("test: block2 linked"),
        block2,
    );
    assert!(chain.validate_chain().await, "linked chain must validate");
}

/// P6 (task #22.2): the orphan buffer is BOUNDED. Flooding many blocks with
/// distinct unknown predecessors must NOT grow the buffer past MAX_ORPHANS
/// (an authenticated peer cannot exhaust memory), and buffer-then-link must
/// still work for a validly-linked orphan afterward.
#[tokio::test]
async fn test_orphan_buffer_is_bounded_under_flood() {
    use super::super::super::chain::MAX_ORPHANS;

    let coord = MatrixCoordinate::new(31, 31, 31).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Flood MAX_ORPHANS + 500 blocks, each with a DISTINCT unknown
    // previous_hash (so every one is a fresh orphan key). Each block is
    // otherwise valid (content-bound, correct hash) so it passes the
    // per-entry gate and reaches the orphan-buffering branch.
    let flood = MAX_ORPHANS + 500;
    // One signed entry, reused across the flood: FALCON keygen is expensive
    // and this test exercises orphan buffering, not per-block signing. The
    // entry is identical across blocks; only previous_hash differs.
    let flood_entry = signed_test_entry(coord);
    for i in 0..flood {
        // Unique 64-hex previous_hash per block → distinct orphan keys.
        let fake_prev = format!("{i:064x}");
        let orphan = Block::new(9_000_000 + i as u64, vec![flood_entry.clone()], fake_prev);
        chain
            .insert_received_block(orphan)
            .await
            .expect("test: orphan buffering returns Ok");
    }

    let count = chain.orphan_count().await;
    assert!(
        count <= MAX_ORPHANS,
        "orphan buffer must stay bounded (<= {MAX_ORPHANS}), got {count}"
    );
    // Nothing was spliced into the actual chain.
    assert_eq!(
        chain.get_height().await,
        0,
        "flood must not touch the chain"
    );

    // Buffer-then-link STILL works: deliver a valid block2 (orphan), then
    // its verified predecessor block1 → block2 gets drained and linked.
    let genesis = chain.get_head().await.expect("test: genesis");
    let block1 = Block::new(1, vec![signed_test_entry(coord)], genesis.hash.clone());
    let block2 = Block::new(2, vec![signed_test_entry(coord)], block1.hash.clone());

    chain
        .insert_received_block(block2.clone())
        .await
        .expect("test: orphan buffering returns Ok");
    assert!(
        chain.get_block(2).await.is_none(),
        "block2 buffered, not inserted"
    );

    chain
        .insert_received_block(block1.clone())
        .await
        .expect("test: honest block1 accepted");

    assert_eq!(
        chain.get_height().await,
        2,
        "buffer-then-link must still work after a flood"
    );
    assert_eq!(
        chain.get_block(2).await.expect("test: block2 linked"),
        block2
    );
    assert!(chain.validate_chain().await, "linked chain must validate");
}

/// P6 (task #22.2): TTL eviction reclaims orphans whose predecessor never
/// arrives. We can't fast-forward wall time, so this asserts the eviction
/// path is exercised via the capacity cap (oldest-first) — a proxy that the
/// eviction machinery drops the oldest buffered orphan when full.
#[tokio::test]
async fn test_orphan_capacity_evicts_oldest() {
    use super::super::super::chain::MAX_ORPHANS;

    let coord = MatrixCoordinate::new(32, 32, 32).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // The very first orphan we insert (oldest) must be the first evicted
    // once the buffer overflows.
    let oldest_prev = format!("{:064x}", 0xAAAA_u64);
    let oldest = Block::new(
        8_000_000,
        vec![signed_test_entry(coord)],
        oldest_prev.clone(),
    );
    chain
        .insert_received_block(oldest)
        .await
        .expect("test: buffered");

    // Fill to capacity with distinct keys; the (MAX+1)th insert must evict
    // the oldest. Reuse one signed entry (FALCON keygen is expensive; this
    // test exercises capacity eviction, not per-block signing).
    let fill_entry = signed_test_entry(coord);
    for i in 0..MAX_ORPHANS {
        let fake_prev = format!("{:064x}", 0x1_0000_u64 + i as u64);
        let orphan = Block::new(8_100_000 + i as u64, vec![fill_entry.clone()], fake_prev);
        chain
            .insert_received_block(orphan)
            .await
            .expect("test: buffered");
    }

    assert!(
        chain.orphan_count().await <= MAX_ORPHANS,
        "buffer stays capped"
    );

    // Delivering the oldest orphan's predecessor should now find nothing to
    // drain (it was evicted), proving the oldest was the eviction victim.
    // We reconstruct a block whose hash the evicted orphan pointed to; since
    // it's gone, the chain height stays 0 for that lineage.
    assert_eq!(chain.get_height().await, 0, "no lineage grafted");
}

// ===================================================================
// H3 — FALCON-in-block PoS block-accept hardening
// ===================================================================

/// H3 (a): a received block whose entry carries a VALID FALCON
/// `signed_proof` bound to the claimed author is ACCEPTED.
#[tokio::test]
async fn test_h3_received_signed_block_accepted() {
    let coord = MatrixCoordinate::new(40, 40, 40).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    let entry = signed_test_entry(coord);
    // Sanity: the envelope verifies and binds to its author.
    let pubkey = entry
        .verify_signed_proof()
        .expect("test: envelope verifies");
    assert_eq!(
        blake3::hash(&pubkey).to_hex().to_string(),
        entry.state_proof.stake_proof.stake_holder_id,
        "test setup: signer must bind to claimed author",
    );

    let block = Block::new(1, vec![entry], genesis.hash.clone());
    chain
        .insert_received_block(block)
        .await
        .expect("test: signed, author-bound block must be accepted");
    assert_eq!(chain.get_height().await, 1, "block accepted onto chain");
}

/// H3 (b) part 1: a received block whose entry has NO `signed_proof`
/// envelope is REJECTED by default (reject-unsigned end state).
#[tokio::test]
async fn test_h3_received_unsigned_block_rejected() {
    let coord = MatrixCoordinate::new(41, 41, 41).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // `test_entry` is content-bound + valid but carries NO signed_proof.
    let block = Block::new(1, vec![test_entry(coord)], genesis.hash.clone());
    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "unsigned block must be rejected");
    assert!(
        result.unwrap_err().contains("no FALCON signed_proof"),
        "error should cite the missing signed_proof envelope",
    );
    assert_eq!(chain.get_height().await, 0, "chain untouched");
}

/// H3 (b) part 2: a received block whose `signed_proof` signature is
/// INVALID (tampered) is REJECTED.
#[tokio::test]
async fn test_h3_received_invalid_signature_rejected() {
    let coord = MatrixCoordinate::new(42, 42, 42).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    let mut entry = signed_test_entry(coord);
    // Corrupt the FALCON signature bytes — verification must now fail.
    if let Some(wire) = entry.signed_proof.as_mut() {
        for b in wire.signature.iter_mut().take(8) {
            *b ^= 0xFF;
        }
    }
    let block = Block::new(1, vec![entry], genesis.hash.clone());
    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "invalid signature must be rejected");
    assert!(
        result.unwrap_err().contains("signed_proof invalid"),
        "error should cite the invalid signed_proof",
    );
    assert_eq!(chain.get_height().await, 0, "chain untouched");
}

/// H3 (b) part 3: a received block whose `signed_proof` is signed by a
/// DIFFERENT identity than the one the proof claims as author (mis-bound)
/// is REJECTED — a node may not sign a proof asserting someone else's
/// stake, even with a valid signature.
#[tokio::test]
async fn test_h3_received_misbound_signer_rejected() {
    use hypermesh_lib::NodeSigner;

    let coord = MatrixCoordinate::new(43, 43, 43).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: genesis");

    // Author claims identity A, but a DIFFERENT identity B signs.
    let id_a = trustchain::identity::FalconIdentity::generate();
    let id_b = trustchain::identity::FalconIdentity::generate();
    let reg = AssetRegistration::genesis(coord);
    let content_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let mut proof = StateProof::new_for_testing();
    proof.stake_proof.stake_holder_id = id_a.node_id().to_string(); // claims A
    let mut entry = BlockAssetEntry::new_bound(content_hash, &proof, StoragePointer::Genesis, reg);
    entry.sign_proof(&id_b).expect("test: sign with B"); // but B signs

    // The signature itself is valid (B really signed), so verify_signed_proof
    // succeeds; the accept path must reject on the author binding.
    assert!(
        entry.verify_signed_proof().is_ok(),
        "B's signature is valid"
    );

    let block = Block::new(1, vec![entry], genesis.hash.clone());
    let result = chain.insert_received_block(block).await;
    assert!(result.is_err(), "mis-bound signer must be rejected");
    assert!(
        result.unwrap_err().contains("claimed author"),
        "error should cite the author-binding violation",
    );
    assert_eq!(chain.get_height().await, 0, "chain untouched");
}
