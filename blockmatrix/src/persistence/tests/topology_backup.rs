// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::matrix::coordinate::MatrixCoordinate;
use tempfile::TempDir;

#[tokio::test]
async fn test_backup_creation() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let backup = TopologyBackup::new(temp_dir.path().to_path_buf(), "test_node".to_string())
        .expect("test: creation");

    // Create test topology
    let mut topology = NetworkTopology::new();

    let mut node1 = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    node1.add_peer("node2".to_string());
    topology.add_node(node1);

    let node2 = TopologyNode::new(
        "node2".to_string(),
        MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate"),
    );
    topology.add_node(node2);

    topology.add_edge("node1".to_string(), "node2".to_string(), 1.0);

    // Create full backup
    let backup_path = backup
        .create_full_backup(&topology)
        .await
        .expect("test: async operation");
    assert!(backup_path.exists());
}

#[tokio::test]
async fn test_backup_restore() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let backup = TopologyBackup::new(temp_dir.path().to_path_buf(), "test_node".to_string())
        .expect("test: creation");

    // Create backup data
    let mut data = TopologyBackupData::new(BackupMode::Full);

    let node = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(5, 5, 5).expect("test: valid coordinate"),
    );
    data.nodes.insert("node1".to_string(), node);

    let edge = TopologyEdge {
        source: "node1".to_string(),
        target: "node2".to_string(),
        weight: 1.5,
        metadata: HashMap::new(),
    };
    data.edges.push(edge);

    // Save and restore
    let path = backup
        .save_backup(&data, "test")
        .await
        .expect("test: async operation");
    let restored = backup
        .restore_backup(&path)
        .await
        .expect("test: async operation");

    assert_eq!(restored.nodes.len(), 1);
    assert_eq!(restored.edges.len(), 1);
    assert!(restored.nodes.contains_key("node1"));
}

#[tokio::test]
async fn test_incremental_backup() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let backup = TopologyBackup::new(temp_dir.path().to_path_buf(), "test_node".to_string())
        .expect("test: creation");

    // Create initial topology
    let mut topology = NetworkTopology::new();
    let node1 = TopologyNode::new(
        "node1".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    topology.add_node(node1);

    // Create full backup
    let full_path = backup
        .create_full_backup(&topology)
        .await
        .expect("test: async operation");
    let full_data = backup
        .restore_backup(&full_path)
        .await
        .expect("test: async operation");

    // Modify topology
    let node2 = TopologyNode::new(
        "node2".to_string(),
        MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate"),
    );
    topology.add_node(node2);

    // Create incremental backup
    let inc_path = backup
        .create_incremental_backup(&topology, &full_data)
        .await
        .expect("test: expected success");
    let inc_data = backup
        .restore_backup(&inc_path)
        .await
        .expect("test: async operation");

    // Incremental should only contain the new node
    assert_eq!(inc_data.nodes.len(), 1);
    assert!(inc_data.nodes.contains_key("node2"));
}

#[tokio::test]
async fn test_essential_backup() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let backup = TopologyBackup::new(temp_dir.path().to_path_buf(), "test_node".to_string())
        .expect("test: creation");

    let mut topology = NetworkTopology::new();

    // Add leader node
    let mut leader = TopologyNode::new(
        "leader".to_string(),
        MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate"),
    );
    leader
        .metadata
        .insert("role".to_string(), "leader".to_string());
    topology.add_node(leader);

    // Add regular nodes
    for i in 1..5 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i, i, i).expect("test: valid coordinate"),
        );
        topology.add_node(node);
    }

    // Create essential backup
    let path = backup
        .create_essential_backup(&topology)
        .await
        .expect("test: async operation");
    let data = backup
        .restore_backup(&path)
        .await
        .expect("test: async operation");

    // Should only contain the leader
    assert_eq!(data.nodes.len(), 1);
    assert!(data.nodes.contains_key("leader"));
}

#[tokio::test]
async fn test_backup_cleanup() {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let backup = TopologyBackup::new(temp_dir.path().to_path_buf(), "test_node".to_string())
        .expect("test: creation");

    // Create multiple backups
    for i in 0..5 {
        let data = TopologyBackupData::new(BackupMode::Full);
        backup
            .save_backup(&data, &format!("test{i}"))
            .await
            .expect("test: expected success");
        tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
    }

    // List backups
    let list = backup.list_backups().expect("test: expected success");
    assert_eq!(list.len(), 5);

    // Cleanup keeping only 2
    let deleted = backup.cleanup_old_backups(2).expect("test: cleanup");
    assert_eq!(deleted, 3);

    // Verify only 2 remain
    let list = backup.list_backups().expect("test: expected success");
    assert_eq!(list.len(), 2);
}

#[test]
fn test_backup_size_estimate() {
    let mut data = TopologyBackupData::new(BackupMode::Full);

    for i in 0..10 {
        let node = TopologyNode::new(
            format!("node{i}"),
            MatrixCoordinate::new(i, i, i).expect("test: valid coordinate"),
        );
        data.nodes.insert(format!("node{i}"), node);
    }

    for i in 0..5 {
        data.edges.push(TopologyEdge {
            source: format!("node{i}"),
            target: format!("node{}", i + 1),
            weight: 1.0,
            metadata: HashMap::new(),
        });
    }

    let size = data.size_estimate();
    assert!(size > 0);
    assert!(size < 10000); // Reasonable upper bound
}

#[test]
fn test_nodes_equal() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coordinate");
    let mut node1 = TopologyNode::new("test".to_string(), coord);
    let mut node2 = TopologyNode::new("test".to_string(), coord);

    assert!(TopologyBackup::nodes_equal(&node1, &node2));

    node1.add_peer("peer1".to_string());
    assert!(!TopologyBackup::nodes_equal(&node1, &node2));

    node2.add_peer("peer1".to_string());
    assert!(TopologyBackup::nodes_equal(&node1, &node2));
}
