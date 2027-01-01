// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn test_node_id(seed: u8) -> NodeId {
    NodeId::from_bytes([seed; 32])
}

fn test_content_hash(seed: u8) -> ContentHash {
    ContentHash([seed; 32])
}

#[tokio::test]
async fn test_mock_send_and_fetch() {
    let transport = MockShardTransport::new();
    let node = test_node_id(1);
    let shard_id = test_content_hash(42);
    let data = vec![0xAB; 1024];

    // Send shard
    transport
        .send_shard(&node, &shard_id, &data)
        .await
        .expect("test: send should succeed");

    assert_eq!(transport.shard_count().await, 1);

    // Fetch shard
    let fetched = transport
        .fetch_shard(&node, &shard_id)
        .await
        .expect("test: fetch should succeed");

    assert_eq!(fetched, data);
}

#[tokio::test]
async fn test_mock_unreachable_node() {
    let transport = MockShardTransport::new();
    let node = test_node_id(2);
    let shard_id = test_content_hash(43);

    transport.set_unreachable(&node).await;

    // Send should fail
    let result = transport.send_shard(&node, &shard_id, &[1, 2, 3]).await;
    assert!(result.is_err());

    // Fetch should fail
    let result = transport.fetch_shard(&node, &shard_id).await;
    assert!(result.is_err());

    // Reachability check
    assert!(!transport.is_reachable(&node).await);
}

#[tokio::test]
async fn test_mock_fetch_nonexistent_shard() {
    let transport = MockShardTransport::new();
    let node = test_node_id(3);
    let shard_id = test_content_hash(44);

    // Node is reachable but shard doesn't exist
    assert!(transport.is_reachable(&node).await);

    let result = transport.fetch_shard(&node, &shard_id).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_mock_pre_populate() {
    let transport = MockShardTransport::new();
    let node = test_node_id(4);
    let shard_id = test_content_hash(45);
    let data = vec![0xFF; 512];

    transport.insert_shard(&node, &shard_id, data.clone()).await;

    let fetched = transport
        .fetch_shard(&node, &shard_id)
        .await
        .expect("test: fetch pre-populated shard");

    assert_eq!(fetched, data);
}
