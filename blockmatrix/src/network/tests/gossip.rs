use super::*;

fn test_coord(x: i64, y: i64, z: i64) -> MatrixCoordinate {
    MatrixCoordinate::new(x, y, z).expect("test: valid coordinate")
}

#[test]
fn test_gossip_state_creation() {
    let state = GossipState::new(
        "node1".to_string(),
        test_coord(10, 20, 30),
        9292,
        "Public".to_string(),
    );

    assert_eq!(state.entries.len(), 1);
    assert_eq!(state.local_version, 1);

    let entry = state
        .entries
        .get("node1")
        .expect("test: entry should exist");
    assert_eq!(entry.stoq_port, 9292);
}

#[test]
fn test_gossip_merge_newer() {
    let mut state = GossipState::new(
        "node1".to_string(),
        test_coord(0, 0, 0),
        9292,
        "Public".to_string(),
    );

    // Merge an entry for a new node
    let remote_entry = GossipEntry {
        node_id: "node2".to_string(),
        version: 5,
        coordinate: test_coord(10, 10, 10),
        stoq_port: 9292,
        available_assets: vec!["asset1".to_string()],
        privacy_mode: "Private".to_string(),
        updated_at: current_timestamp(),
    };

    let updated = state.merge(&[remote_entry]);
    assert_eq!(updated, 1);
    assert_eq!(state.entries.len(), 2);
}

#[test]
fn a_peer_cannot_make_up_nodes_without_end() {
    let us = GossipState::new("us".into(), test_coord(0, 0, 0), 9292, "public".into());
    let entry = |id: String| GossipEntry {
        node_id: id,
        version: 9,
        coordinate: test_coord(1, 1, 1),
        stoq_port: 9292,
        available_assets: Vec::new(),
        privacy_mode: "public".into(),
        updated_at: current_timestamp(),
    };
    let mut state = us.clone();
    let made_up: Vec<_> = (0..MOST_NODES + 5).map(|n| entry(n.to_string())).collect();
    assert_eq!(state.merge(&made_up), MOST_NODES - 1);
    assert_eq!(state.entries.len(), MOST_NODES);

    let mut state = us;
    let from_the_future = GossipEntry {
        updated_at: u64::MAX,
        ..entry("a".into())
    };
    let long = entry("a".repeat(LONGEST + 1));
    let crowded = GossipEntry {
        available_assets: vec![String::new(); LONGEST + 1],
        ..entry("b".into())
    };
    let of_us = entry("us".into());
    assert_eq!(state.merge(&[from_the_future, long, crowded, of_us]), 0);
}

#[test]
fn test_gossip_merge_older_ignored() {
    let mut state = GossipState::new(
        "node1".to_string(),
        test_coord(0, 0, 0),
        9292,
        "Public".to_string(),
    );

    // Insert a remote entry at version 10
    let entry_v10 = GossipEntry {
        node_id: "node2".to_string(),
        version: 10,
        coordinate: test_coord(5, 5, 5),
        stoq_port: 9292,
        available_assets: vec![],
        privacy_mode: "Public".to_string(),
        updated_at: current_timestamp(),
    };
    state.merge(&[entry_v10]);

    // Try to merge an older version (should be ignored)
    let entry_v5 = GossipEntry {
        node_id: "node2".to_string(),
        version: 5,
        coordinate: test_coord(99, 99, 99),
        stoq_port: 9999,
        available_assets: vec![],
        privacy_mode: "Private".to_string(),
        updated_at: current_timestamp(),
    };

    let updated = state.merge(&[entry_v5]);
    assert_eq!(updated, 0);

    // State should still have version 10
    let entry = state.entries.get("node2").expect("test: entry exists");
    assert_eq!(entry.version, 10);
    assert_eq!(entry.stoq_port, 9292);
}

#[tokio::test]
async fn test_gossip_protocol_roundtrip() {
    let proto1 = GossipProtocol::new(
        "node1".to_string(),
        test_coord(0, 0, 0),
        9292,
        "Public".to_string(),
    );

    let proto2 = GossipProtocol::new(
        "node2".to_string(),
        test_coord(10, 10, 10),
        9294,
        "Private".to_string(),
    );

    // Node1 sends gossip to Node2
    let msg1 = proto1.build_outgoing_message().await;
    let updated = proto2.process_incoming(msg1).await;
    assert_eq!(updated, 1); // Node2 learns about Node1

    // Node2 sends gossip to Node1
    let msg2 = proto2.build_outgoing_message().await;
    let updated = proto1.process_incoming(msg2).await;
    assert_eq!(updated, 1); // Node1 learns about Node2

    // Both nodes now know about each other
    assert_eq!(proto1.peer_count().await, 1);
    assert_eq!(proto2.peer_count().await, 1);
}

#[tokio::test]
async fn test_gossip_update_local() {
    let proto = GossipProtocol::new(
        "node1".to_string(),
        test_coord(0, 0, 0),
        9292,
        "Public".to_string(),
    );

    proto
        .update_local(
            test_coord(5, 5, 5),
            vec!["asset-a".to_string(), "asset-b".to_string()],
        )
        .await;

    let msg = proto.build_outgoing_message().await;
    let local_entry = msg
        .entries
        .iter()
        .find(|e| e.node_id == "node1")
        .expect("test: local entry should exist");

    assert_eq!(local_entry.version, 2);
    assert_eq!(local_entry.available_assets.len(), 2);
    assert_eq!(local_entry.coordinate, test_coord(5, 5, 5));
}

#[tokio::test]
async fn test_gossip_prune_stale() {
    let proto = GossipProtocol::new(
        "node1".to_string(),
        test_coord(0, 0, 0),
        9292,
        "Public".to_string(),
    );

    // Add a stale entry
    let stale = GossipEntry {
        node_id: "stale-node".to_string(),
        version: 1,
        coordinate: test_coord(99, 99, 99),
        stoq_port: 1234,
        available_assets: vec![],
        privacy_mode: "Public".to_string(),
        updated_at: 1, // Ancient timestamp
    };

    proto
        .process_incoming(GossipMessage {
            sender: "stale-node".to_string(),
            entries: vec![stale],
        })
        .await;

    assert_eq!(proto.peer_count().await, 1);

    // Prune with short threshold
    proto.prune_stale(60).await;
    assert_eq!(proto.peer_count().await, 0);
}
