// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn default_bridge_config_has_ipv6_bind() {
    let config = StoqBridgeConfig::default();
    assert!(config.bind_addr.is_ipv6());
    assert_eq!(config.bind_addr.port(), 8444);
    assert_eq!(config.max_connections, 100);
    assert_eq!(config.default_privacy_mode, PrivacyMode::PUBLIC);
    assert_eq!(config.default_blockchain_scope, BlockchainScope::Device);
}

#[test]
fn bridge_stats_snapshot_initial_values() {
    let stats = BridgeStats::new();
    assert_eq!(stats.connections_accepted.load(Ordering::Relaxed), 0);
    assert_eq!(stats.connections_initiated.load(Ordering::Relaxed), 0);
    assert_eq!(stats.bytes_bridged.load(Ordering::Relaxed), 0);
    assert_eq!(stats.errors.load(Ordering::Relaxed), 0);
}

#[test]
fn bridge_stats_snapshot_from_counters() {
    let stats = Arc::new(BridgeStats::new());
    stats.connections_accepted.store(10, Ordering::Relaxed);
    stats.connections_initiated.store(5, Ordering::Relaxed);
    stats.bytes_bridged.store(1024, Ordering::Relaxed);
    stats.errors.store(2, Ordering::Relaxed);

    let snapshot = BridgeStatsSnapshot {
        connections_accepted: stats.connections_accepted.load(Ordering::Relaxed),
        connections_initiated: stats.connections_initiated.load(Ordering::Relaxed),
        bytes_bridged: stats.bytes_bridged.load(Ordering::Relaxed),
        errors: stats.errors.load(Ordering::Relaxed),
        active_connections: 7,
    };

    assert_eq!(snapshot.connections_accepted, 10);
    assert_eq!(snapshot.connections_initiated, 5);
    assert_eq!(snapshot.bytes_bridged, 1024);
    assert_eq!(snapshot.errors, 2);
    assert_eq!(snapshot.active_connections, 7);
}

#[test]
fn bridge_config_custom_values() {
    let config = StoqBridgeConfig {
        bind_addr: "[::1]:9000".parse().expect("test: valid addr"),
        max_connections: 50,
        default_privacy_mode: PrivacyMode::PRIVATE,
        default_blockchain_scope: BlockchainScope::Network,
        auth_mode: StoqAuthMode::FullStoqPos,
        local_coordinate: (3, 4, 5),
    };

    assert_eq!(config.bind_addr.port(), 9000);
    assert_eq!(config.max_connections, 50);
    assert_eq!(config.default_privacy_mode, PrivacyMode::PRIVATE);
    assert_eq!(config.default_blockchain_scope, BlockchainScope::Network);
    assert_eq!(config.auth_mode, StoqAuthMode::FullStoqPos);
    assert_eq!(config.local_coordinate, (3, 4, 5));
}

#[test]
fn default_bridge_config_auth_mode_is_http_proxy() {
    let config = StoqBridgeConfig::default();
    assert_eq!(config.auth_mode, StoqAuthMode::HttpProxy);
    assert!(!config.auth_mode.requires_pos_handshake());
}

#[tokio::test]
async fn new_rejects_full_stoq_pos_without_signer() {
    let config = StoqBridgeConfig {
        bind_addr: "[::1]:0".parse().expect("test: valid addr"),
        auth_mode: StoqAuthMode::FullStoqPos,
        ..StoqBridgeConfig::default()
    };
    // new() (no signer) must refuse to build a FullStoqPos bridge —
    // silently degrading a secure listener to passthrough is the bug F8
    // is fixing.
    assert!(StoqBridge::new(config).await.is_err());
}
