// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::super::block::Block;
use super::super::tests::test_entry;
use super::*;
use crate::matrix::coordinate::MatrixCoordinate;

#[tokio::test]
async fn test_insert_received_headers() {
    let coord = MatrixCoordinate::new(4, 4, 4).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Create some headers
    let headers = vec![
        BlockHeader {
            index: 5,
            hash: "hash_5".to_string(),
            previous_hash: "hash_4".to_string(),
            entries_hash: [0u8; 32],
            entry_count: 1,
        },
        BlockHeader {
            index: 6,
            hash: "hash_6".to_string(),
            previous_hash: "hash_5".to_string(),
            entries_hash: [0u8; 32],
            entry_count: 2,
        },
    ];

    let count = chain
        .insert_received_headers(headers)
        .await
        .expect("test: insert headers");
    assert_eq!(count, 2);

    // Inserting the same headers again should not increase count
    let headers_dup = vec![BlockHeader {
        index: 5,
        hash: "hash_5".to_string(),
        previous_hash: "hash_4".to_string(),
        entries_hash: [0u8; 32],
        entry_count: 1,
    }];
    let count2 = chain
        .insert_received_headers(headers_dup)
        .await
        .expect("test: insert dup headers");
    assert_eq!(count2, 0);
}

#[tokio::test]
async fn test_get_header_from_blocks_and_headers() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Genesis block (index 0) should be retrievable as header
    let genesis_header = chain.get_header(0).await;
    assert!(genesis_header.is_some());
    assert_eq!(genesis_header.expect("test: header").index, 0);

    // Insert a stored header for index 10
    let remote_header = BlockHeader {
        index: 10,
        hash: "remote_hash_10".to_string(),
        previous_hash: "remote_hash_9".to_string(),
        entries_hash: [0u8; 32],
        entry_count: 3,
    };
    chain
        .insert_received_headers(vec![remote_header.clone()])
        .await
        .expect("test: insert header");

    // Should retrieve from stored headers
    let retrieved = chain.get_header(10).await;
    assert!(retrieved.is_some());
    assert_eq!(retrieved.expect("test: header").hash, "remote_hash_10");

    // Non-existent index returns None
    assert!(chain.get_header(999).await.is_none());
}

#[tokio::test]
async fn test_get_known_height() {
    let coord = MatrixCoordinate::new(6, 6, 6).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Chain height is 0 (genesis only), no headers
    assert_eq!(chain.get_known_height().await, 0);

    // Insert headers at height 50
    let header = BlockHeader {
        index: 50,
        hash: "hash_50".to_string(),
        previous_hash: "hash_49".to_string(),
        entries_hash: [0u8; 32],
        entry_count: 1,
    };
    chain
        .insert_received_headers(vec![header])
        .await
        .expect("test: insert header");

    // Known height should be 50 (max of chain=0 and headers=50)
    assert_eq!(chain.get_known_height().await, 50);

    // Add blocks up to height 3
    for i in 1..=3u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    // Known height should still be 50 (headers > chain)
    assert_eq!(chain.get_known_height().await, 50);
}

// ── Selective chain reconstruction tests ───────────────────────

#[tokio::test]
async fn test_has_full_block() {
    let coord = MatrixCoordinate::new(1, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Genesis exists as full block
    assert!(chain.has_full_block(0).await);

    // Index 1 does not exist yet
    assert!(!chain.has_full_block(1).await);

    // Add a block and verify
    let prev = chain.get_head().await.expect("test: head");
    let entry = test_entry(coord);
    let block = Block::new(1, vec![entry], prev.hash.clone());
    chain.insert_block(block).await.expect("test: insert");

    assert!(chain.has_full_block(1).await);

    // Header-only blocks should NOT count as full blocks
    let header = BlockHeader {
        index: 5,
        hash: "hdr5".to_string(),
        previous_hash: "hdr4".to_string(),
        entries_hash: [0u8; 32],
        entry_count: 1,
    };
    chain
        .insert_received_headers(vec![header])
        .await
        .expect("test: insert header");
    assert!(!chain.has_full_block(5).await);
}

#[tokio::test]
async fn test_get_participation_range_genesis_only() {
    let coord = MatrixCoordinate::new(2, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let (start, end) = chain.get_participation_range().await;
    assert_eq!(start, 0);
    assert_eq!(end, 0);
}

#[tokio::test]
async fn test_get_participation_range_with_blocks() {
    let coord = MatrixCoordinate::new(3, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    for i in 1..=5u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    let (start, end) = chain.get_participation_range().await;
    assert_eq!(start, 0);
    assert_eq!(end, 5);
}

#[tokio::test]
async fn test_prune_to_headers_basic() {
    let coord = MatrixCoordinate::new(4, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Build chain of 6 blocks (genesis + 5)
    for i in 1..=5u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    assert_eq!(chain.get_stats().await.total_blocks, 6);

    // Prune blocks 1..4 (indices 1, 2, 3) to headers
    chain.prune_to_headers(1..4).await;

    // Full blocks 1, 2, 3 should be gone
    assert!(!chain.has_full_block(1).await);
    assert!(!chain.has_full_block(2).await);
    assert!(!chain.has_full_block(3).await);

    // Genesis and blocks 4, 5 should remain
    assert!(chain.has_full_block(0).await);
    assert!(chain.has_full_block(4).await);
    assert!(chain.has_full_block(5).await);

    // Headers should be available for pruned blocks
    assert!(chain.get_header(1).await.is_some());
    assert!(chain.get_header(2).await.is_some());
    assert!(chain.get_header(3).await.is_some());

    // Stats should reflect pruned blocks (6 - 3 = 3)
    assert_eq!(chain.get_stats().await.total_blocks, 3);
}

#[tokio::test]
async fn test_prune_to_headers_preserves_genesis() {
    let coord = MatrixCoordinate::new(5, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let prev = chain.get_head().await.expect("test: head");
    let entry = test_entry(coord);
    let block = Block::new(1, vec![entry], prev.hash.clone());
    chain.insert_block(block).await.expect("test: insert");

    // Try to prune range including genesis
    chain.prune_to_headers(0..2).await;

    // Genesis must survive
    assert!(chain.has_full_block(0).await);

    // Block 1 should be pruned
    assert!(!chain.has_full_block(1).await);
    assert!(chain.get_header(1).await.is_some());
}

#[tokio::test]
async fn test_prune_to_headers_empty_range() {
    let coord = MatrixCoordinate::new(6, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    let stats_before = chain.get_stats().await;
    chain.prune_to_headers(10..10).await;
    let stats_after = chain.get_stats().await;

    assert_eq!(stats_before.total_blocks, stats_after.total_blocks);
}

#[tokio::test]
async fn test_participation_range_after_prune() {
    let coord = MatrixCoordinate::new(7, 0, 0).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    for i in 1..=5u64 {
        let prev = chain.get_head().await.expect("test: head");
        let entry = test_entry(coord);
        let block = Block::new(i, vec![entry], prev.hash.clone());
        chain.insert_block(block).await.expect("test: insert");
    }

    // Prune middle blocks
    chain.prune_to_headers(2..4).await;

    // Range spans genesis (0) to block 5, even though 2 and 3 are pruned
    let (start, end) = chain.get_participation_range().await;
    assert_eq!(start, 0);
    assert_eq!(end, 5);
}
