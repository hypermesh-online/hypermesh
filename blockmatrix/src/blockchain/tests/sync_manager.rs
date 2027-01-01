// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn default_config() -> SyncConfig {
    SyncConfig {
        max_networks: 4,
        ..SyncConfig::default()
    }
}

#[test]
fn test_create_sync_manager() {
    let mgr = SyncManager::new("device-chain-1".to_string(), default_config());

    assert_eq!(mgr.device_chain_id(), "device-chain-1");
    assert_eq!(mgr.active_network_count(), 0);
    assert!(mgr.active_networks().is_empty());
}

#[test]
fn test_join_and_leave_network() {
    let mut mgr = SyncManager::new("dev-chain".to_string(), default_config());

    // Join a network
    let result = mgr.join_network("net-alpha".to_string(), PrivacyMode::PUBLIC, 1000);
    assert!(result.is_ok());
    assert_eq!(mgr.active_network_count(), 1);
    assert!(mgr.is_member("net-alpha"));

    // Verify initial state is Discovering
    let state = mgr
        .sync_state("net-alpha")
        .expect("test: sync state should exist");
    assert_eq!(*state, SyncState::Discovering);

    // Leave the network
    let result = mgr.leave_network("net-alpha");
    assert!(result.is_ok());
    assert_eq!(mgr.active_network_count(), 0);
    assert!(!mgr.is_member("net-alpha"));
}

// ------------------------------------------------------------------
// S3.0/B3 — record_network_genesis (QA follow-up: the refusal branches
// were correct but untested).
// ------------------------------------------------------------------

fn genesis_block(x: i64) -> super::super::block::Block {
    let coord =
        crate::matrix::coordinate::MatrixCoordinate::new(x, 0, 0).expect("test: valid coordinate");
    super::super::block::Block::genesis(coord)
}

#[test]
fn test_record_network_genesis_accepts_then_is_idempotent() {
    let mut mgr = SyncManager::new("dev-chain".to_string(), default_config());
    let genesis = genesis_block(1);

    mgr.record_network_genesis("net-1", genesis.clone())
        .expect("test: first verified root is recorded");
    assert_eq!(
        mgr.network_genesis("net-1").map(|b| b.hash.clone()),
        Some(genesis.hash.clone()),
    );

    // Re-recording the SAME root is a no-op, not an error (a peer may
    // announce the network's genesis more than once).
    mgr.record_network_genesis("net-1", genesis.clone())
        .expect("test: re-recording the identical root is idempotent");
    assert_eq!(
        mgr.network_genesis("net-1").map(|b| b.hash.clone()),
        Some(genesis.hash),
    );
}

#[test]
fn test_record_network_genesis_refuses_conflicting_second_root() {
    let mut mgr = SyncManager::new("dev-chain".to_string(), default_config());
    let first = genesis_block(1);
    let second = genesis_block(2);
    assert_ne!(first.hash, second.hash, "test setup: distinct roots");

    mgr.record_network_genesis("net-1", first.clone())
        .expect("test: first root recorded");

    // A network has exactly one genesis: a second, DIFFERENT root must be
    // refused — and must not overwrite the one already recorded.
    let err = mgr
        .record_network_genesis("net-1", second)
        .expect_err("test: conflicting second root must be refused");
    assert!(
        err.contains("conflicts with the already-recorded"),
        "error should cite the conflicting root, got: {err}",
    );
    assert_eq!(
        mgr.network_genesis("net-1").map(|b| b.hash.clone()),
        Some(first.hash),
        "the originally recorded root must be untouched",
    );
}

#[test]
fn test_record_network_genesis_refuses_non_genesis_and_bad_hash() {
    let mut mgr = SyncManager::new("dev-chain".to_string(), default_config());

    // (a) Not a genesis block (index != 0).
    let mut not_genesis = genesis_block(3);
    not_genesis.index = 7;
    let err = mgr
        .record_network_genesis("net-1", not_genesis)
        .expect_err("test: non-genesis must be refused");
    assert!(err.contains("is not a genesis"), "got: {err}");

    // (b) Genesis-shaped but the hash does not recompute.
    let mut tampered = genesis_block(4);
    tampered.hash = "0".repeat(64);
    let err = mgr
        .record_network_genesis("net-1", tampered)
        .expect_err("test: unverifiable hash must be refused");
    assert!(err.contains("hash verification failed"), "got: {err}");

    assert!(
        mgr.network_genesis("net-1").is_none(),
        "no refused block may be recorded",
    );
}

#[test]
fn test_duplicate_join_rejected() {
    let mut mgr = SyncManager::new("dev-chain".to_string(), default_config());

    mgr.join_network("net-1".to_string(), PrivacyMode::PRIVATE, 100)
        .expect("test: first join should succeed");

    let result = mgr.join_network("net-1".to_string(), PrivacyMode::PRIVATE, 200);
    assert!(result.is_err());
    assert!(result
        .expect_err("test: should have error")
        .contains("Already a member"));
}

#[test]
fn test_max_networks_enforced() {
    let config = SyncConfig {
        max_networks: 2,
        ..SyncConfig::default()
    };
    let mut mgr = SyncManager::new("dev".to_string(), config);

    mgr.join_network("n1".to_string(), PrivacyMode::PUBLIC, 1)
        .expect("test: join 1");
    mgr.join_network("n2".to_string(), PrivacyMode::PUBLIC, 2)
        .expect("test: join 2");

    let result = mgr.join_network("n3".to_string(), PrivacyMode::PUBLIC, 3);
    assert!(result.is_err());
    assert!(result
        .expect_err("test: should have error")
        .contains("Maximum network memberships"));
}

#[test]
fn test_leave_unknown_network_fails() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    let result = mgr.leave_network("nonexistent");
    assert!(result.is_err());
}

#[test]
fn test_sync_state_transitions() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    mgr.join_network("net".to_string(), PrivacyMode::PUBLIC, 100)
        .expect("test: join");

    // Transition: Discovering -> Syncing
    mgr.update_sync_state(
        "net",
        SyncState::Syncing {
            progress: 0.5,
            peer_count: 3,
        },
    )
    .expect("test: update to syncing");

    if let Some(SyncState::Syncing {
        progress,
        peer_count,
    }) = mgr.sync_state("net")
    {
        assert!((*progress - 0.5).abs() < f64::EPSILON);
        assert_eq!(*peer_count, 3);
    } else {
        unreachable!("test: expected Syncing state");
    }

    // Transition: Syncing -> Synchronized
    mgr.update_sync_state(
        "net",
        SyncState::Synchronized {
            last_block_height: 42,
        },
    )
    .expect("test: update to synchronized");

    assert_eq!(
        mgr.sync_state("net"),
        Some(&SyncState::Synchronized {
            last_block_height: 42
        })
    );
}

#[test]
fn test_process_sync_announce_triggers_resync() {
    let config = SyncConfig {
        max_block_lag: 10,
        ..default_config()
    };
    let mut mgr = SyncManager::new("dev".to_string(), config);

    mgr.join_network("net".to_string(), PrivacyMode::PUBLIC, 100)
        .expect("test: join");
    mgr.update_sync_state(
        "net",
        SyncState::Synchronized {
            last_block_height: 50,
        },
    )
    .expect("test: set synchronized");

    // Announce a block far ahead -- should trigger resync
    let msg = SyncMessage::Announce {
        network_id: "net".to_string(),
        block_height: 200,
        block_hash: "abc123".to_string(),
    };

    let _response = mgr.process_sync_message(msg);

    // State should have transitioned to Syncing
    match mgr.sync_state("net") {
        Some(SyncState::Syncing { .. }) => {}
        other => unreachable!("test: expected Syncing, got {:?}", other),
    }
}

#[test]
fn test_generate_sync_request() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    mgr.join_network("net".to_string(), PrivacyMode::PUBLIC, 100)
        .expect("test: join");

    // Should generate request when Discovering
    let req = mgr.generate_sync_request("net", 10);
    assert!(req.is_some());

    if let Some(SyncMessage::Request {
        network_id,
        from_height,
        max_blocks,
    }) = req
    {
        assert_eq!(network_id, "net");
        assert_eq!(from_height, 10);
        assert_eq!(max_blocks, 50);
    } else {
        unreachable!("test: expected Request message");
    }

    // Should NOT generate request when Synchronized
    mgr.update_sync_state(
        "net",
        SyncState::Synchronized {
            last_block_height: 42,
        },
    )
    .expect("test: set synchronized");

    let req = mgr.generate_sync_request("net", 42);
    assert!(req.is_none());
}

#[test]
fn test_networks_needing_sync() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    mgr.join_network("n1".to_string(), PrivacyMode::PUBLIC, 1)
        .expect("test: join n1");
    mgr.join_network("n2".to_string(), PrivacyMode::PRIVATE, 2)
        .expect("test: join n2");

    // Both start as Discovering
    let needing = mgr.networks_needing_sync();
    assert_eq!(needing.len(), 2);

    // Synchronize n1
    mgr.update_sync_state(
        "n1",
        SyncState::Synchronized {
            last_block_height: 100,
        },
    )
    .expect("test: synchronize n1");

    let needing = mgr.networks_needing_sync();
    assert_eq!(needing.len(), 1);
    assert_eq!(needing[0], "n2");
}

#[test]
fn test_record_sync_timestamp() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    mgr.join_network("net".to_string(), PrivacyMode::PUBLIC, 100)
        .expect("test: join");

    // Initially no last_sync
    let membership = &mgr.active_networks()[0];
    assert!(membership.last_sync.is_none());

    // Record sync
    mgr.record_sync("net", 200);

    let membership = &mgr.active_networks()[0];
    assert_eq!(membership.last_sync, Some(200));
}

#[test]
fn test_membership_scope_is_network() {
    let mut mgr = SyncManager::new("dev".to_string(), default_config());

    mgr.join_network("net".to_string(), PrivacyMode::ANONYMOUS, 50)
        .expect("test: join");

    let membership = &mgr.active_networks()[0];
    assert_eq!(membership.scope, BlockchainScope::Network);
    assert_eq!(membership.privacy_mode, PrivacyMode::ANONYMOUS);
    assert_eq!(membership.joined_at, 50);
}
