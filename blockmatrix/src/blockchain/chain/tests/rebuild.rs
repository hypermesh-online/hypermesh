// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::tests::test_entry;
use super::*;

#[tokio::test]
async fn test_from_blocks() {
    let coord = MatrixCoordinate::new(4, 4, 4).expect("test: valid coordinate");

    // Build a chain manually
    let genesis = Block::genesis(coord);
    let entry1 = test_entry(coord);
    let block1 = Block::new(1, vec![entry1], genesis.hash.clone());
    let entry2 = test_entry(coord);
    let block2 = Block::new(2, vec![entry2], block1.hash.clone());

    let blocks = vec![genesis, block1, block2];
    let chain = NodeBlockchain::from_blocks(coord, blocks).expect("test: from_blocks");

    assert_eq!(chain.get_height().await, 2);
    assert_eq!(chain.get_stats().await.total_blocks, 3);
    assert!(chain.validate_chain().await);
}

#[tokio::test]
async fn test_from_blocks_empty_fails() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let result = NodeBlockchain::from_blocks(coord, vec![]);
    assert!(result.is_err());
}

#[tokio::test]
async fn test_adopt_genesis_replaces_chain() {
    let coord = MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Original chain has its own genesis
    let original_height = chain.get_height().await;
    assert_eq!(original_height, 0);

    // Create a foreign genesis from a different coordinate
    let foreign_coord = MatrixCoordinate::new(9, 9, 9).expect("test: valid coordinate");
    let foreign_genesis = Block::genesis(foreign_coord);

    // Adopt the foreign genesis
    chain
        .adopt_genesis(foreign_genesis.clone())
        .await
        .expect("test: adopt genesis");

    // Chain should now start from the foreign genesis
    assert_eq!(chain.get_height().await, 0);
    let head = chain.get_head().await.expect("test: head exists");
    assert_eq!(head.hash, foreign_genesis.hash);
    assert!(chain.has_block(&foreign_genesis.hash).await);

    // Stats should reflect single block
    let stats = chain.get_stats().await;
    assert_eq!(stats.total_blocks, 1);
}

#[tokio::test]
async fn test_adopt_genesis_rejects_non_zero_index() {
    let coord = MatrixCoordinate::new(2, 2, 2).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Create a block with index 1 (not genesis)
    let entry = test_entry(coord);
    let non_genesis = Block::new(1, vec![entry], "prev".to_string());

    let result = chain.adopt_genesis(non_genesis).await;
    assert!(result.is_err());
    assert!(result.expect_err("test: should error").contains("index 0"),);
}

#[tokio::test]
async fn test_adopt_genesis_rejects_invalid_hash() {
    let coord = MatrixCoordinate::new(3, 3, 3).expect("test: valid coordinate");
    let chain = NodeBlockchain::new(coord);

    // Create a genesis then tamper with its hash
    let foreign_coord = MatrixCoordinate::new(8, 8, 8).expect("test: valid coordinate");
    let mut tampered = Block::genesis(foreign_coord);
    tampered.hash = "tampered_hash_value".to_string();

    let result = chain.adopt_genesis(tampered).await;
    assert!(result.is_err());
    assert!(result
        .expect_err("test: should error")
        .contains("hash verification"),);
}

#[tokio::test]
async fn test_from_blocks_broken_chain_fails() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");

    let genesis = Block::genesis(coord);
    let entry = test_entry(coord);
    // Wrong previous_hash
    let bad_block = Block::new(1, vec![entry], "wrong_hash".to_string());

    let result = NodeBlockchain::from_blocks(coord, vec![genesis, bad_block]);
    assert!(result.is_err());
}
