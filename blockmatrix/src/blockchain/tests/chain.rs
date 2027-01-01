// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::block::{BlockAssetEntry, StoragePointer};
use super::*;
use crate::assets::core::AssetRegistration;
use trustchain::proof_of_state::StateProof;

pub(super) fn test_entry(coord: MatrixCoordinate) -> BlockAssetEntry {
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
        storage_pointer: StoragePointer::Genesis,
        registration: reg,
    }
}

#[tokio::test]
async fn test_blockchain_creation() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    assert_eq!(chain.node_coordinate(), &coord);
    assert_eq!(chain.get_height().await, 0);

    let head = chain.get_head().await.expect("test: block retrieval");
    assert!(head.is_genesis());
}

#[tokio::test]
async fn test_block_retrieval() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Insert a block manually via insert_block
    let entry = test_entry(coord);
    let genesis = chain.get_head().await.expect("test: genesis");
    let block = Block::new(1, vec![entry], genesis.hash.clone());

    chain
        .insert_block(block.clone())
        .await
        .expect("test: insert");

    let retrieved = chain.get_block(1).await.expect("test: block retrieval");
    assert_eq!(retrieved, block);

    let retrieved = chain
        .get_block_by_hash(&block.hash)
        .await
        .expect("test: block retrieval");
    assert_eq!(retrieved, block);

    assert!(chain.has_block(&block.hash).await);
    assert!(!chain.has_block("nonexistent").await);
}

#[tokio::test]
async fn test_chain_statistics() {
    let coord = MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Insert 5 blocks manually
    for i in 1..=5u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    let stats = chain.get_stats().await;
    assert_eq!(stats.total_blocks, 6); // Including genesis
    assert_eq!(stats.chain_height, 5);
    assert!(stats.total_data_size > 0);
}

#[tokio::test]
async fn test_get_chain() {
    let coord = MatrixCoordinate::new(2, 2, 2).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    for i in 1..=3u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    let full_chain = chain.get_chain().await;
    assert_eq!(full_chain.len(), 4); // 3 + genesis

    for (i, block) in full_chain.iter().enumerate() {
        assert_eq!(block.index, i as u64);
    }
}

#[tokio::test]
async fn test_recent_blocks() {
    let coord = MatrixCoordinate::new(3, 3, 3).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    for i in 1..=10u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    let recent = chain.get_recent_blocks(5).await;
    assert_eq!(recent.len(), 5);
    assert_eq!(recent[0].index, 6);
    assert_eq!(recent[4].index, 10);
}

#[tokio::test]
async fn test_chain_validation() {
    let coord = MatrixCoordinate::new(6, 6, 6).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    for i in 1..=5u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    assert!(chain.validate_chain().await);
}

#[tokio::test]
async fn test_total_size() {
    let coord = MatrixCoordinate::new(7, 7, 7).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let mut before = chain.get_total_size().await;
    for i in 1..=2u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
        let now = chain.get_total_size().await;
        assert!(now > before, "block {i} added nothing: {before} -> {now}");
        before = now;
    }
}
