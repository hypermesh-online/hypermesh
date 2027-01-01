// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use tempfile::TempDir;

#[tokio::test]
async fn test_recovery_report() {
    let mut report = RecoveryReport::new();

    report.mark_recovered("component1".to_string());
    report.mark_failed("component2".to_string(), "error".to_string());
    report.add_warning("warning message".to_string());

    assert_eq!(report.recovered_components.len(), 1);
    assert_eq!(report.failed_components.len(), 1);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.errors.len(), 1);

    report.finalize(RecoveryStatus::Partial);
    assert_eq!(report.status, RecoveryStatus::Partial);
    assert!(report.end_time.is_some());
}

#[tokio::test]
async fn test_recovery_manager_creation() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = RecoveryManager::new(temp_dir.path().to_path_buf(), "test_node".to_string());

    let report = manager.get_report();
    assert_eq!(report.status, RecoveryStatus::InProgress);
}

#[tokio::test]
async fn test_detect_incomplete_writes() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let node_dir = temp_dir.path().join("test_node");
    std::fs::create_dir_all(&node_dir).expect("test: expected success");

    // Create temp files
    std::fs::write(node_dir.join(".tmp_test"), "data").expect("test: file write");
    std::fs::write(node_dir.join("test.tmp"), "data").expect("test: file write");

    let mut manager = RecoveryManager::new(temp_dir.path().to_path_buf(), "test_node".to_string());

    manager
        .detect_incomplete_writes()
        .expect("test: expected success");

    // Temp files should be cleaned up
    assert!(!node_dir.join(".tmp_test").exists());
    assert!(!node_dir.join("test.tmp").exists());

    // Warnings should be recorded
    assert!(!manager.report.warnings.is_empty());
}

#[tokio::test]
async fn test_full_recovery() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let mut manager = RecoveryManager::new(temp_dir.path().to_path_buf(), "test_node".to_string());

    let report = manager.recover_all().await.expect("test: async operation");

    // Should complete even with no data
    assert!(report.status == RecoveryStatus::Completed || report.status == RecoveryStatus::Partial);
    assert!(report.end_time.is_some());
}

#[tokio::test]
async fn test_verify_integrity() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let mut manager = RecoveryManager::new(temp_dir.path().to_path_buf(), "test_node".to_string());

    let valid = manager
        .verify_integrity()
        .await
        .expect("test: async operation");
    assert!(valid); // Should be valid with no data
}

#[test]
fn test_recovery_stats_default() {
    let stats = RecoveryStats::default();
    assert_eq!(stats.blocks_recovered, 0);
    assert_eq!(stats.states_recovered, 0);
    assert_eq!(stats.nodes_recovered, 0);
    assert_eq!(stats.snapshots_validated, 0);
    assert_eq!(stats.wal_entries_replayed, 0);
    assert_eq!(stats.corrupted_items, 0);
    assert_eq!(stats.data_size_recovered, 0);
}

#[test]
fn test_recovery_duration() {
    let mut report = RecoveryReport::new();
    assert!(report.duration().is_none());

    report.finalize(RecoveryStatus::Completed);
    assert!(report.duration().is_some());

    if let Some(duration) = report.duration() {
        assert!(duration.num_seconds() >= 0);
    }
}
