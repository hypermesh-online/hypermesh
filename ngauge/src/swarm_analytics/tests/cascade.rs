// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::super::tests::{test_hash, test_node};
use super::*;

// -- CascadeMetrics tests (7.7) --

#[test]
fn cascade_metrics_track_hops() {
    let mut tracker = CascadeTracker::new(100);
    let shard = test_hash(30);
    let node_a = test_node("node-a");
    let node_b = test_node("node-b");
    let node_c = test_node("node-c");

    tracker.record_cascade_hop(shard, node_a, node_b, 10, 1000);
    tracker.record_cascade_hop(shard, node_b, node_c, 20, 2000);

    let stats = tracker
        .get_cascade_stats(&shard)
        .expect("test: stats should exist");
    assert_eq!(stats.hop_count, 2);
    assert!((stats.avg_latency_ms - 15.0).abs() < 1e-9);
    assert_eq!(stats.total_latency_ms, 30);
    assert_eq!(stats.max_hop_latency_ms, 20);
}

#[test]
fn cascade_metrics_identifies_bottleneck() {
    let mut tracker = CascadeTracker::new(100);
    let shard = test_hash(31);
    let hub = test_node("hub-node");
    let leaf_a = test_node("leaf-a");
    let leaf_b = test_node("leaf-b");
    let leaf_c = test_node("leaf-c");

    // Hub relays to three leaves.
    tracker.record_cascade_hop(shard, hub, leaf_a, 5, 1000);
    tracker.record_cascade_hop(shard, hub, leaf_b, 8, 2000);
    tracker.record_cascade_hop(shard, hub, leaf_c, 6, 3000);

    let stats = tracker
        .get_cascade_stats(&shard)
        .expect("test: stats should exist");
    assert_eq!(
        stats.bottleneck_node,
        Some(hub),
        "hub with 3 outbound hops should be bottleneck"
    );
}

#[test]
fn relay_loads_aggregate_across_shards() {
    let mut tracker = CascadeTracker::new(100);
    let shard_a = test_hash(40);
    let shard_b = test_hash(41);
    let hub = test_node("relay");
    let target = test_node("target");

    tracker.record_cascade_hop(shard_a, hub, target, 5, 1000);
    tracker.record_cascade_hop(shard_b, hub, target, 5, 2000);

    let loads = tracker.get_relay_loads();
    assert_eq!(loads.get(&hub).copied().unwrap_or(0), 2);
}
