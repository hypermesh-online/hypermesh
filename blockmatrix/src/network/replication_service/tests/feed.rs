// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use hypermesh_lib::{ContentHash, DEFAULT_NETWORK};
use ngauge::{ReplicationConfig, ReplicationTrigger};

use super::*;

const SHARD: ContentHash = ContentHash([0xAB; 32]);
const HERE: MatrixPosition = MatrixPosition {
    x: 1.0,
    y: 2.0,
    z: 3.0,
};

/// One round of the feed, with every sender at the same place.
async fn feed(tracker: &SwarmDemandTracker, analytics: &mut SwarmAnalytics) {
    let new = tracker.take_new_in_network(DEFAULT_NETWORK).await;
    let demand: Vec<_> = new.into_iter().map(|new| (DEFAULT_NETWORK, new)).collect();
    let ids = demand.iter().map(|(_, new)| new.requester_id.clone());
    let places = ids.map(|id| (id, HERE)).collect();
    record(analytics, &demand, &places);
}

#[tokio::test]
async fn a_request_is_counted_once_however_long_the_node_runs() {
    let (tracker, mut analytics) = (SwarmDemandTracker::new(), SwarmAnalytics::new());
    tracker.record_fetch(SHARD, "a").await;
    tracker.record_fetch(SHARD, "b").await;
    for _ in 0..1000 {
        feed(&tracker, &mut analytics).await;
    }
    let known = analytics.get_popularity(&SHARD).expect("test: known");
    assert_eq!((known.request_count, known.unique_consumers), (2, 2));

    for _ in 0..3 {
        tracker.record_fetch(SHARD, "a").await;
    }
    feed(&tracker, &mut analytics).await;
    let known = analytics.get_popularity(&SHARD).expect("test: known");
    assert_eq!((known.request_count, known.unique_consumers), (5, 2));
    let places = analytics.get_demand_map(&SHARD).expect("test: known");
    assert_eq!(places.len(), 5);
}

#[tokio::test]
async fn a_shard_asked_for_often_wants_more_copies() {
    let (tracker, mut analytics) = (SwarmDemandTracker::new(), SwarmAnalytics::new());
    for i in 0..450 {
        tracker.record_fetch(SHARD, &format!("peer-{i}")).await;
    }
    feed(&tracker, &mut analytics).await;
    analytics.set_replica_count(SHARD, 3);
    let signals = ReplicationTrigger::new(ReplicationConfig::default()).check(&analytics);
    let wanted: Vec<_> = signals
        .iter()
        .map(|s| (s.shard_id, s.suggested_count))
        .collect();
    assert_eq!(wanted, [(SHARD, 5)]);
}
