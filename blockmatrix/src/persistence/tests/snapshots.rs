// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use tempfile::TempDir;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct TestData {
    value: String,
    counter: u32,
}

#[tokio::test]
async fn test_snapshot_creation() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    let test_data = TestData {
        value: "test".to_string(),
        counter: 42,
    };

    let id = manager
        .create_snapshot(|| Ok(test_data.clone()), SnapshotType::Full)
        .await
        .expect("test: expected success");

    assert!(!id.is_empty());

    // Verify snapshot exists
    let snapshots = manager.list_snapshots().await;
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].id, id);
}

#[tokio::test]
async fn test_snapshot_restore() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    let original = TestData {
        value: "original".to_string(),
        counter: 100,
    };

    // Create snapshot
    let id = manager
        .create_snapshot(|| Ok(original.clone()), SnapshotType::Full)
        .await
        .expect("test: expected success");

    // Restore
    let restored: TestData = manager
        .restore_snapshot(&id)
        .await
        .expect("test: async operation");

    assert_eq!(restored, original);
}

#[tokio::test]
async fn test_time_based_scheduling() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::TimeBased { interval_secs: 1 },
    )
    .await
    .expect("test: expected success");

    // Should snapshot initially
    assert!(manager.should_snapshot().await);

    // Create snapshot
    let _ = manager
        .create_snapshot(
            || {
                Ok(TestData {
                    value: "test".to_string(),
                    counter: 1,
                })
            },
            SnapshotType::Full,
        )
        .await
        .expect("test: expected success");

    // Should not snapshot immediately
    assert!(!manager.should_snapshot().await);

    // Wait for interval
    tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;

    // Should snapshot after interval
    assert!(manager.should_snapshot().await);
}

#[tokio::test]
async fn test_event_based_scheduling() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::EventBased { event_count: 5 },
    )
    .await
    .expect("test: expected success");

    assert!(!manager.should_snapshot().await);

    // Record events
    for _ in 0..5 {
        manager.record_event().await;
    }

    assert!(manager.should_snapshot().await);

    // Create snapshot (resets counter)
    let _ = manager
        .create_snapshot(
            || {
                Ok(TestData {
                    value: "test".to_string(),
                    counter: 1,
                })
            },
            SnapshotType::Full,
        )
        .await
        .expect("test: expected success");

    assert!(!manager.should_snapshot().await);
}

#[tokio::test]
async fn test_size_based_scheduling() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::SizeBased {
            size_threshold: 1000,
        },
    )
    .await
    .expect("test: expected success");

    assert!(!manager.should_snapshot().await);

    // Record size changes
    manager.record_size_change(500).await;
    assert!(!manager.should_snapshot().await);

    manager.record_size_change(600).await;
    assert!(manager.should_snapshot().await);
}

#[tokio::test]
async fn test_snapshot_cleanup() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let mut manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    manager.set_max_snapshots(2);

    // Create multiple snapshots
    for i in 0..5 {
        let data = TestData {
            value: format!("test{i}"),
            counter: i,
        };
        manager
            .create_snapshot(move || Ok(data), SnapshotType::Full)
            .await
            .expect("test: expected success");
    }

    // Should only have 2 snapshots
    let snapshots = manager.list_snapshots().await;
    assert_eq!(snapshots.len(), 2);
}

#[tokio::test]
async fn test_incremental_snapshot() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    // Create full snapshot
    let full_id = manager
        .create_snapshot(
            || {
                Ok(TestData {
                    value: "full".to_string(),
                    counter: 1,
                })
            },
            SnapshotType::Full,
        )
        .await
        .expect("test: expected success");

    // Create incremental snapshot
    let inc_id = manager
        .create_snapshot(
            || {
                Ok(TestData {
                    value: "incremental".to_string(),
                    counter: 2,
                })
            },
            SnapshotType::Incremental,
        )
        .await
        .expect("test: expected success");

    // Verify parent relationship
    let snapshots = manager.list_snapshots().await;
    let incremental = snapshots
        .iter()
        .find(|s| s.id == inc_id)
        .expect("test: query operation");
    assert_eq!(incremental.parent_id, Some(full_id));
}

#[tokio::test]
async fn test_checksum_validation() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    let data = TestData {
        value: "checksum_test".to_string(),
        counter: 99,
    };

    let id = manager
        .create_snapshot(|| Ok(data.clone()), SnapshotType::Full)
        .await
        .expect("test: expected success");

    // Corrupt the snapshot file
    for entry in std::fs::read_dir(&manager.storage_dir).expect("test: directory reading") {
        let entry = entry.expect("test: directory entry");
        if entry
            .file_name()
            .to_str()
            .expect("test: directory entry")
            .contains(&id[..8])
        {
            let mut content = std::fs::read(entry.path()).expect("test: directory entry");
            content[10] ^= 0xFF; // Flip some bits
            std::fs::write(entry.path(), content).expect("test: directory entry");
            break;
        }
    }

    // Restore should fail with checksum error
    let result: Result<TestData, _> = manager.restore_snapshot(&id).await;
    assert!(result.is_err());

    if let Err(PersistenceError::ChecksumMismatch { .. }) = result {
        // Expected error
    } else {
        panic!("Expected checksum mismatch error");
    }
}

#[tokio::test]
async fn test_delete_snapshot() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let manager = SnapshotManager::new(
        temp_dir.path().to_path_buf(),
        "test_node".to_string(),
        SnapshotSchedule::Manual,
    )
    .await
    .expect("test: expected success");

    let id = manager
        .create_snapshot(
            || {
                Ok(TestData {
                    value: "delete_me".to_string(),
                    counter: 1,
                })
            },
            SnapshotType::Full,
        )
        .await
        .expect("test: expected success");

    // Verify exists
    assert_eq!(manager.list_snapshots().await.len(), 1);

    // Delete
    manager
        .delete_snapshot(&id)
        .await
        .expect("test: async operation");

    // Verify deleted
    assert_eq!(manager.list_snapshots().await.len(), 0);
}
