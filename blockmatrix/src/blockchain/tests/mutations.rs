// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::block::StoragePointer;
use super::*;
use crate::assets::core::AssetRegistration;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

pub(super) fn test_entry(coord: MatrixCoordinate) -> BlockAssetEntry {
    let reg = AssetRegistration::genesis(coord);
    let content_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    // Bind the proof to the content hash so the entry satisfies the
    // signed-to-content invariant (P1) enforced at insert.
    BlockAssetEntry::new_bound(
        content_hash,
        &StateProof::new_for_testing(),
        StoragePointer::Genesis,
        reg,
    )
}

/// H3 test helper: a fully valid RECEIVED entry — content-bound, proof
/// author = signer identity, and FALCON `signed_proof` attached. This is
/// what an honest peer produces via `add_block` with a signer. The proof's
/// `stake_holder_id` is set to the signer's `node_id` (BLAKE3(pubkey)) so
/// the accept-path author binding holds.
pub(super) fn signed_test_entry(coord: MatrixCoordinate) -> BlockAssetEntry {
    use hypermesh_lib::NodeSigner;
    let id = trustchain::identity::FalconIdentity::generate();
    let reg = AssetRegistration::genesis(coord);
    let content_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let mut proof = StateProof::new_for_testing();
    // Bind WHO to the signer identity so BLAKE3(pubkey) == stake_holder_id.
    proof.stake_proof.stake_holder_id = id.node_id().to_string();
    let mut entry = BlockAssetEntry::new_bound(content_hash, &proof, StoragePointer::Genesis, reg);
    entry.sign_proof(&id).expect("test: sign proof");
    entry
}

pub(super) fn test_proof() -> StateProof {
    StateProof::new_for_testing()
}

#[tokio::test]
async fn test_add_blocks() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let proof = test_proof();

    let block1 = chain
        .add_block_with_data(b"First block".to_vec(), &proof)
        .await
        .expect("test: expected success");
    assert_eq!(block1.index, 1);
    assert_eq!(chain.get_height().await, 1);

    let block2 = chain
        .add_block_with_data(b"Second block".to_vec(), &proof)
        .await
        .expect("test: expected success");
    assert_eq!(block2.index, 2);
    assert_eq!(block2.previous_hash, block1.hash);
    assert_eq!(chain.get_height().await, 2);

    assert!(chain.validate_chain().await);
}

#[tokio::test]
async fn test_add_block_entries() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // test_entry already binds a `new_for_testing` proof to its asset_hash;
    // use it directly so the signed-to-content binding stays intact.
    let entry = test_entry(coord);

    let block = chain.add_block(vec![entry]).await.expect("test: add_block");
    assert_eq!(block.index, 1);
    assert_eq!(block.entries.len(), 1);
}

#[tokio::test]
async fn test_add_block_empty_entries_fails() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let result = chain.add_block(vec![]).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_invalid_proof_rejected() {
    let coord = MatrixCoordinate::new(13, 13, 13).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let mut bad_proof = StateProof::new_for_testing();
    bad_proof.stake_proof.stake_holder_id = String::new(); // CANONICAL: empty identity invalidates PoStake (authorization, not amount)

    let result = chain
        .add_block_with_data(b"should fail".to_vec(), &bad_proof)
        .await;
    assert!(result.is_err(), "Invalid state proof must be rejected");
    assert!(
        result
            .unwrap_err()
            .contains("State proof validation failed"),
        "Error should mention state proof"
    );
}
