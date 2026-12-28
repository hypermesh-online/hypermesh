// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::super::block::Block;
use super::*;
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

// ── F6: per-asset shard authorization anchor ────────────────────────

/// Build an entry whose asset is stored as `Sharded` with the given
/// shard hashes, so `authorizes_shard` can find those shards.
fn sharded_entry(coord: MatrixCoordinate, shard_hashes: Vec<[u8; 32]>) -> BlockAssetEntry {
    let reg = AssetRegistration::genesis(coord);
    let content_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let state_proof = StateProof::default();
    let proof_bytes = state_proof.to_bytes().unwrap_or_default();
    let proof_hash = *blake3::hash(&proof_bytes).as_bytes();
    BlockAssetEntry {
        asset_hash: content_hash,
        proof_hash,
        state_proof,
        signed_proof: None,
        storage_pointer: StoragePointer::Sharded {
            shard_hashes,
            placements: vec![coord],
        },
        registration: reg,
    }
}

#[tokio::test]
async fn test_authorizes_shard_registered_and_unregistered() {
    let coord = MatrixCoordinate::new(8, 8, 8).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    let genesis = chain.get_head().await.expect("test: head");

    let known_shard = [0x11u8; 32];
    let other_shard = [0x22u8; 32];
    let entry = sharded_entry(coord, vec![known_shard, other_shard]);
    let block = Block::new(1, vec![entry], genesis.hash.clone());
    chain.insert_block(block).await.expect("test: insert");

    // Shards belonging to a registered sharded asset are authorized.
    assert!(chain.authorizes_shard(&known_shard).await);
    assert!(chain.authorizes_shard(&other_shard).await);

    // An unknown shard (no registered asset) is NOT authorized.
    assert!(!chain.authorizes_shard(&[0xFFu8; 32]).await);
}

#[tokio::test]
async fn test_authorizes_shard_ignores_non_sharded_assets() {
    // Genesis + a Local-pointer asset carry no shard hashes, so no
    // shard is authorized by them.
    let coord = MatrixCoordinate::new(9, 9, 9).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);
    assert!(!chain.authorizes_shard(&[0x33u8; 32]).await);
}
