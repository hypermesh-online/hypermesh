// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::matrix::coordinate::MatrixCoordinate;
use tempfile::TempDir;

#[tokio::test]
async fn test_persistence_manager_creation() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");
    let stats = manager.get_stats().await;

    assert_eq!(stats.block_count, 0);
    assert_eq!(stats.snapshot_count, 0);
}

#[tokio::test]
async fn test_save_and_load_matrix_state() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coordinate");
    let mut state = MatrixState::new(coord);
    state.add_neighbor(
        "node1".to_string(),
        MatrixCoordinate::new(4, 5, 6).expect("test: valid coordinate"),
    );

    // Save
    manager
        .save_matrix_state(&state)
        .await
        .expect("test: async operation");

    // Load
    let loaded = manager
        .load_matrix_state()
        .await
        .expect("test: async operation");
    assert!(loaded.is_some());

    let loaded_state = loaded.expect("test: expected success");
    assert_eq!(loaded_state.coordinate, state.coordinate);
    assert_eq!(loaded_state.neighbors.len(), 1);
}

#[tokio::test]
async fn test_create_snapshot() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    let snapshot_id = manager
        .create_snapshot()
        .await
        .expect("test: async operation");
    assert!(!snapshot_id.is_empty());

    // Refresh stats after snapshot creation (cached stats are stale)
    manager.update_stats().await.expect("test: async operation");

    let stats = manager.get_stats().await;
    assert!(stats.snapshot_count > 0);
}

#[tokio::test]
async fn test_transaction() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    let mut txn = manager
        .begin_transaction()
        .await
        .expect("test: async operation");

    let state = MatrixState::new(MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"));
    txn.add_operation(PersistenceOperation::SaveMatrixState(state));

    txn.commit().await.expect("test: async operation");
}

#[tokio::test]
async fn test_recovery() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    let report = manager.recover().await.expect("test: async operation");
    assert!(
        report.status == crate::persistence::recovery::RecoveryStatus::Completed
            || report.status == crate::persistence::recovery::RecoveryStatus::Partial
    );
}

#[tokio::test]
async fn test_verify_integrity() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    let valid = manager
        .verify_integrity()
        .await
        .expect("test: async operation");
    assert!(valid);
}

#[tokio::test]
async fn test_flush() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: false,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    manager.flush().await.expect("test: async operation");
}

#[tokio::test]
async fn test_shutdown() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let config = PersistenceConfig {
        storage_dir: temp_dir.path().to_path_buf(),
        enable_background: true,
        ..PersistenceConfig::default()
    };

    let manager = PersistenceManager::new(config, "test_node".to_string())
        .await
        .expect("test: expected success");

    // Let background task run briefly
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    manager.shutdown().await.expect("test: async operation");
}
