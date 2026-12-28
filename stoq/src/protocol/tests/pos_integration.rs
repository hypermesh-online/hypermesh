// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

use crate::protocol::pos_validator::test_support::signed_test_token;

/// Public-tier admission requires a genuinely verifiable signature —
/// verification is mandatory and there is no degraded fallback.
fn create_test_pos_token() -> PosToken {
    signed_test_token(vec![1, 2, 3, 4], (10, 20, 30), 1, vec![17, 18, 19, 20])
}

#[tokio::test]
async fn test_anonymous_connection() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    let result = integration
        .validate_connection("conn1".to_string(), &NetworkType::Anonymous, None)
        .await
        .expect("test: expected success");

    assert!(result);
    assert_eq!(integration.connection_states.len(), 1);
}

#[tokio::test]
async fn test_public_connection_with_pos() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));
    let token = create_test_pos_token();

    let result = integration
        .validate_connection("conn1".to_string(), &NetworkType::Public, Some(&token))
        .await
        .expect("test: expected success");

    assert!(result);

    let stats = integration
        .get_connection_stats("conn1")
        .expect("test: connection");
    assert_eq!(stats.privacy_tier, PrivacyMode::PUBLIC);
    assert!(stats.has_pos_token);
}

#[tokio::test]
async fn test_public_connection_without_pos_fails() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    let result = integration
        .validate_connection("conn1".to_string(), &NetworkType::Public, None)
        .await;

    assert!(result.is_err());
}

#[test]
fn test_asset_hash_validation() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    // Register connection first
    integration.register_connection("conn1".to_string(), PrivacyMode::PUBLIC, None);

    let data = b"test asset data";

    // Compute correct BLAKE3 hash
    let hash = *blake3::hash(data).as_bytes();

    let result = integration
        .validate_asset_hash("conn1", b"asset123", &hash, data)
        .expect("test: expected success");

    assert!(result);
    assert_eq!(integration.asset_cache.len(), 1);
}

#[test]
fn test_shard_address_registration() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    integration.register_shard_address(
        1,
        MatrixPosition {
            x: 10.0,
            y: 20.0,
            z: 30.0,
        },
        "network1".to_string(),
        Some("node1".to_string()),
    );

    integration.register_shard_address(
        2,
        MatrixPosition {
            x: 50.0,
            y: 60.0,
            z: 70.0,
        },
        "network2".to_string(),
        None,
    );

    let addresses = integration.get_shard_addresses(&[1, 2]);
    assert_eq!(addresses.len(), 2);
    assert_eq!(addresses[0].shard_id, 1);
    assert_eq!(addresses[1].shard_id, 2);
}

#[test]
fn test_shard_position_calculation() {
    use super::super::pos_integration::MatrixPositionExt;

    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    let positions = integration.calculate_shard_positions(10, MatrixPosition::origin(), 5.0, 50.0);

    assert_eq!(positions.len(), 10);

    // Verify positions are distributed
    for i in 0..positions.len() {
        for j in (i + 1)..positions.len() {
            let dist = positions[i].distance_to(&positions[j]);
            assert!(dist > 0.0, "Positions should be distinct");
        }
    }
}

#[test]
fn test_privacy_tier_enforcement() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    // Anonymous connection
    integration.register_connection("anon".to_string(), PrivacyMode::ANONYMOUS, None);

    // Should reject logging operations
    let result = integration.enforce_privacy_tier("anon", "log_data");
    assert!(result.is_err());

    // Public connection without PoS token
    integration.register_connection("public".to_string(), PrivacyMode::PUBLIC, None);

    // Should require PoS token
    let result = integration.enforce_privacy_tier("public", "send_data");
    assert!(result.is_err());
}

#[test]
fn test_statistics() {
    let integration = StoqPosIntegration::new(Duration::from_secs(300));

    integration.register_connection("c1".to_string(), PrivacyMode::ANONYMOUS, None);
    integration.register_connection("c2".to_string(), PrivacyMode::PRIVATE, None);
    integration.register_connection("c3".to_string(), PrivacyMode::PRIVATE, None);
    integration.register_connection("c4".to_string(), PrivacyMode::PUBLIC, None);

    let stats = integration.get_stats();
    assert_eq!(stats.total_connections, 4);
    assert_eq!(stats.anonymous_connections, 1);
    assert_eq!(stats.private_connections, 2);
    assert_eq!(stats.public_connections, 1);
}
