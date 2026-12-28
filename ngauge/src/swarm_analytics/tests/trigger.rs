// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::super::tests::{test_hash, test_node, test_pos};
use super::*;

// -- ReplicationTrigger tests (7.5) --

#[test]
fn replication_trigger_detects_under_replicated_shards() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(10);
    let node = test_node("requester");

    // 500 requests, only 2 replicas.
    for i in 0..500 {
        analytics.record_request(shard, node, test_pos(0.0, 0.0, 0.0), i);
    }
    analytics.set_replica_count(shard, 2);

    let trigger = ReplicationTrigger::new(ReplicationConfig {
        requests_per_replica_threshold: 100,
        max_replicas: 20,
        min_replicas: 3,
    });

    let signals = trigger.check(&analytics);
    assert!(!signals.is_empty(), "should detect under-replication");
    assert_eq!(signals[0].shard_id, shard);
    assert!(signals[0].suggested_count > 2);
}

#[test]
fn replication_trigger_no_signal_when_sufficient() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(11);
    let node = test_node("light-user");

    // Only 50 requests, 3 replicas -- below threshold.
    for i in 0..50 {
        analytics.record_request(shard, node, test_pos(0.0, 0.0, 0.0), i);
    }
    analytics.set_replica_count(shard, 3);

    let trigger = ReplicationTrigger::new(ReplicationConfig {
        requests_per_replica_threshold: 100,
        max_replicas: 20,
        min_replicas: 3,
    });

    let signals = trigger.check(&analytics);
    assert!(
        signals.is_empty(),
        "should not trigger when replicas are sufficient"
    );
}
