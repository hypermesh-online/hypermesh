// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[tokio::test]
async fn test_node_bootstrap_initialization() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coordinate");
    let bootstrap = NodeBootstrap::initialize(coord)
        .await
        .expect("test: async operation");

    // Verify genesis block
    assert_eq!(bootstrap.genesis_block().index, 0);
    assert!(bootstrap.genesis_block().belongs_to_node(&coord));

    // Verify localhost certificate
    let cert = bootstrap.localhost_certificate();
    assert_eq!(cert.subject, "localhost");
    assert!(cert.is_self_signed);

    // Verify DNS
    let localhost = bootstrap.dns().resolve("localhost").await;
    assert_eq!(localhost, Some(IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1])));

    // Verify privacy mode
    assert_eq!(bootstrap.privacy_mode().await, PrivacyMode::PRIVATE);
}

/// Regression test for the double-genesis chain integrity bug:
/// `bootstrap.genesis_block` is persisted to disk while
/// `bootstrap.blockchain.head` is used to compute block 1's
/// `previous_hash`. If the two diverge (because `Block::genesis` is
/// non-deterministic via TimeProof's SystemTime+nonce), reload after
/// restart fails with "Chain integrity violation at block 1".
#[tokio::test]
async fn genesis_in_bootstrap_matches_blockchain_head() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
    let bootstrap = NodeBootstrap::initialize(coord)
        .await
        .expect("test: initialize");

    let head = bootstrap
        .blockchain()
        .get_head()
        .await
        .expect("test: head must exist immediately after initialize");

    assert_eq!(
        bootstrap.genesis_block().hash,
        head.hash,
        "bootstrap.genesis_block.hash must equal blockchain.head.hash; \
         otherwise block 1 will be persisted with previous_hash that \
         disagrees with the on-disk genesis, breaking restart replay"
    );
}

#[tokio::test]
async fn test_privacy_mode_transitions() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate");
    let bootstrap = NodeBootstrap::initialize(coord)
        .await
        .expect("test: async operation");

    // Start in Private mode
    assert_eq!(bootstrap.privacy_mode().await, PrivacyMode::PRIVATE);

    // Transition to Anonymous
    bootstrap
        .set_privacy_mode(PrivacyMode::ANONYMOUS)
        .await
        .expect("test: expected success");
    assert_eq!(bootstrap.privacy_mode().await, PrivacyMode::ANONYMOUS);

    // Transition to Public (network registration)
    bootstrap
        .set_privacy_mode(PrivacyMode::PUBLIC)
        .await
        .expect("test: expected success");
    assert_eq!(bootstrap.privacy_mode().await, PrivacyMode::PUBLIC);

    // Transition back to Private
    bootstrap
        .set_privacy_mode(PrivacyMode::PRIVATE)
        .await
        .expect("test: expected success");
    assert_eq!(bootstrap.privacy_mode().await, PrivacyMode::PRIVATE);
}

#[tokio::test]
async fn test_node_self_sufficiency() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate");
    let bootstrap = NodeBootstrap::initialize(coord)
        .await
        .expect("test: async operation");

    // Verify self-sufficiency
    bootstrap
        .verify_self_sufficient()
        .await
        .expect("test: async operation");
}

#[test]
fn test_select_certificate_strategy_anonymous() {
    let strategy = select_certificate_strategy(
        &PrivacyMode::ANONYMOUS,
        "node-1",
        "localhost",
        vec![std::net::Ipv6Addr::LOCALHOST],
    );
    assert_eq!(strategy.strategy_name(), "Anonymous");
    assert!(!strategy.requires_certificate());
}

#[test]
fn test_select_certificate_strategy_private() {
    let strategy = select_certificate_strategy(
        &PrivacyMode::PRIVATE,
        "node-1",
        "localhost",
        vec![std::net::Ipv6Addr::LOCALHOST],
    );
    assert_eq!(strategy.strategy_name(), "Private");
    assert!(strategy.requires_certificate());
}

#[test]
fn test_select_certificate_strategy_public() {
    let strategy = select_certificate_strategy(
        &PrivacyMode::PUBLIC,
        "node-1",
        "localhost",
        vec![std::net::Ipv6Addr::LOCALHOST],
    );
    assert_eq!(strategy.strategy_name(), "Public");
    assert!(strategy.requires_certificate());
}

#[tokio::test]
async fn test_unique_genesis_per_node() {
    let coord1 = MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate");
    let coord2 = MatrixCoordinate::new(2, 2, 2).expect("test: valid coordinate");

    let bootstrap1 = NodeBootstrap::initialize(coord1)
        .await
        .expect("test: async operation");
    let bootstrap2 = NodeBootstrap::initialize(coord2)
        .await
        .expect("test: async operation");

    // Each node has unique genesis block
    assert_ne!(
        bootstrap1.genesis_block().hash,
        bootstrap2.genesis_block().hash
    );

    // Each genesis belongs to its node
    assert!(bootstrap1.genesis_block().belongs_to_node(&coord1));
    assert!(bootstrap2.genesis_block().belongs_to_node(&coord2));
}
