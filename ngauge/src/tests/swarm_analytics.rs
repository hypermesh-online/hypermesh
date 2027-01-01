// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

pub(super) fn test_hash(val: u8) -> ContentHash {
    ContentHash::from_bytes([val; 32])
}

pub(super) fn test_node(name: &str) -> NodeId {
    NodeId::from_public_key(name.as_bytes())
}

pub(super) fn test_pos(x: f64, y: f64, z: f64) -> MatrixPosition {
    MatrixPosition { x, y, z }
}

// -- ShardPopularity / SwarmAnalytics tests (7.4) --

#[test]
fn record_and_retrieve_shard_popularity() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(1);
    let consumer_a = test_node("consumer-a");
    let consumer_b = test_node("consumer-b");

    analytics.record_request(shard, consumer_a, test_pos(1.0, 0.0, 0.0), 1000);
    analytics.record_request(shard, consumer_a, test_pos(1.0, 0.0, 0.0), 2000);
    analytics.record_request(shard, consumer_b, test_pos(5.0, 0.0, 0.0), 3000);

    let pop = analytics
        .get_popularity(&shard)
        .expect("test: popularity should exist");
    assert_eq!(pop.request_count, 3);
    assert_eq!(pop.unique_consumers, 2);
    assert_eq!(pop.last_access_us, 3000);
}

#[test]
fn get_popular_shards_with_threshold() {
    let mut analytics = SwarmAnalytics::new();
    let hot = test_hash(1);
    let cold = test_hash(2);
    let node = test_node("consumer");

    for i in 0..10 {
        analytics.record_request(hot, node, test_pos(0.0, 0.0, 0.0), i);
    }
    analytics.record_request(cold, node, test_pos(0.0, 0.0, 0.0), 0);

    let popular = analytics.get_popular_shards(5);
    assert_eq!(popular.len(), 1, "only hot shard should exceed threshold");
    assert_eq!(popular[0].0, hot);
}

#[test]
fn demand_map_tracks_consumer_positions() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(3);
    let node = test_node("node-x");

    analytics.record_request(shard, node, test_pos(1.0, 2.0, 3.0), 100);
    analytics.record_request(shard, node, test_pos(4.0, 5.0, 6.0), 200);

    let map = analytics.get_demand_map(&shard).expect("test: demand map");
    assert_eq!(map.len(), 2);
    assert!((map[0].x - 1.0).abs() < 1e-9);
    assert!((map[1].x - 4.0).abs() < 1e-9);
}

// -- Windowed fetch-rate tests (R12 swarm scaling) --

#[test]
fn every_request_counts_but_only_the_latest_positions_are_kept() {
    let mut analytics = SwarmAnalytics::new();
    let (shard, consumer) = (ContentHash([7; 32]), NodeId::from_public_key(b"consumer"));
    for (x, requests) in [(1.0, 5000), (2.0, 30)] {
        let at = (MatrixPosition { x, y: 0.0, z: 0.0 }, 9);
        analytics.record_requests_in_network(DEFAULT_NETWORK, shard, consumer, at, requests);
    }
    let popularity = analytics.get_popularity(&shard).expect("test: known");
    assert_eq!(popularity.request_count, 5030);
    assert_eq!(popularity.unique_consumers, 1);
    let places = analytics.get_demand_map(&shard).expect("test: known");
    assert_eq!(places.len(), MAX_POSITIONS);
    assert_eq!(places.iter().filter(|place| place.x == 2.0).count(), 30);
}

fn test_shard_bytes(val: u8) -> [u8; 32] {
    [val; 32]
}

#[test]
fn windowed_new_analytics_has_zero_shards() {
    let analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 5);
    assert_eq!(analytics.tracked_shard_count(), 0);
    assert_eq!(analytics.total_fetches_in_window(), 0);
}

#[test]
fn windowed_record_single_fetch_rate_is_one() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 5);
    let hash = test_shard_bytes(0xAA);
    let now = Instant::now();
    analytics.record_fetch_at(hash, now);

    assert_eq!(analytics.get_fetch_rate_at(&hash, now), 1);
    assert_eq!(analytics.tracked_shard_count(), 1);
}

#[test]
fn windowed_record_multiple_fetches_rate_correct() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 5);
    let hash = test_shard_bytes(0xBB);
    let now = Instant::now();

    for i in 0..7 {
        analytics.record_fetch_at(hash, now + Duration::from_secs(i));
    }
    // All 7 within 60s window when queried at now + 6s.
    assert_eq!(
        analytics.get_fetch_rate_at(&hash, now + Duration::from_secs(6)),
        7
    );
}

#[test]
fn windowed_below_threshold_recommendation_none() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 10);
    let hash = test_shard_bytes(0xCC);
    let now = Instant::now();

    // Only 5 fetches, threshold is 10.
    for i in 0..5 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i * 100));
    }

    let rec = analytics.get_recommendation_at(&hash, now + Duration::from_secs(1));
    assert_eq!(rec, ReplicationRecommendation::None);
}

#[test]
fn windowed_above_threshold_replicate() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 10);
    let hash = test_shard_bytes(0xDD);
    let now = Instant::now();

    // 20 fetches, threshold is 10 => 2x threshold => Replicate.
    for i in 0..20 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i * 50));
    }

    let rec = analytics.get_recommendation_at(&hash, now + Duration::from_secs(1));
    match rec {
        ReplicationRecommendation::Replicate {
            shard_hash,
            suggested_replicas,
            fetch_rate,
        } => {
            assert_eq!(shard_hash, hash);
            assert_eq!(fetch_rate, 20);
            assert_eq!(suggested_replicas, 2); // 20 / 10 = 2
        }
        other => unreachable!("test: expected Replicate, got {:?}", other),
    }
}

#[test]
fn windowed_urgent_replicate_above_3x() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 10);
    let hash = test_shard_bytes(0xEE);
    let now = Instant::now();

    // 40 fetches, threshold is 10 => 4x threshold => UrgentReplicate.
    for i in 0..40 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i * 25));
    }

    let rec = analytics.get_recommendation_at(&hash, now + Duration::from_secs(1));
    match rec {
        ReplicationRecommendation::UrgentReplicate {
            shard_hash,
            suggested_replicas,
            fetch_rate,
        } => {
            assert_eq!(shard_hash, hash);
            assert_eq!(fetch_rate, 40);
            assert_eq!(suggested_replicas, 4); // 40 / 10 = 4
        }
        other => unreachable!("test: expected UrgentReplicate, got {:?}", other),
    }
}

#[test]
fn windowed_popular_shard_recommendations_sorted() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 5);
    let hash_hot = test_shard_bytes(0x01);
    let hash_warm = test_shard_bytes(0x02);
    let hash_cold = test_shard_bytes(0x03);
    let now = Instant::now();

    // Hot: 30 fetches.
    for i in 0..30 {
        analytics.record_fetch_at(hash_hot, now + Duration::from_millis(i * 10));
    }
    // Warm: 10 fetches.
    for i in 0..10 {
        analytics.record_fetch_at(hash_warm, now + Duration::from_millis(i * 10));
    }
    // Cold: 2 fetches (below threshold).
    for i in 0..2 {
        analytics.record_fetch_at(hash_cold, now + Duration::from_millis(i * 10));
    }

    let recs = analytics.get_popular_shard_recommendations();
    // Cold should be excluded (below threshold of 5).
    assert_eq!(recs.len(), 2, "only hot and warm should appear");

    // First should be the hottest.
    match &recs[0] {
        ReplicationRecommendation::UrgentReplicate { fetch_rate, .. } => {
            assert_eq!(*fetch_rate, 30);
        }
        other => unreachable!(
            "test: expected UrgentReplicate for hot shard, got {:?}",
            other
        ),
    }
    match &recs[1] {
        ReplicationRecommendation::Replicate { fetch_rate, .. } => {
            assert_eq!(*fetch_rate, 10);
        }
        other => unreachable!("test: expected Replicate for warm shard, got {:?}", other),
    }
}

#[test]
fn windowed_cleanup_removes_cold_shards() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_millis(50), 5);
    let hash = test_shard_bytes(0xFF);

    // Record a fetch that will expire quickly.
    let past = Instant::now() - Duration::from_millis(200);
    analytics
        .fetch_history
        .entry((DEFAULT_NETWORK, hash))
        .or_default()
        .push(past);

    assert_eq!(analytics.tracked_shard_count(), 1);
    analytics.cleanup_cold_shards();
    assert_eq!(
        analytics.tracked_shard_count(),
        0,
        "cold shard should be removed after cleanup"
    );
}

#[test]
fn windowed_max_history_prevents_unbounded_growth() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(600), 5);
    analytics.max_history_per_shard = 20;
    let hash = test_shard_bytes(0xAB);
    let now = Instant::now();

    // Record 50 fetches; only 20 should be kept.
    for i in 0..50 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i * 10));
    }

    let history = analytics
        .fetch_history
        .get(&(DEFAULT_NETWORK, hash))
        .expect("test: history should exist");
    assert_eq!(
        history.len(),
        20,
        "history should be capped at max_history_per_shard"
    );
}

#[test]
fn windowed_expiry_drops_old_fetches() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_millis(100), 3);
    let hash = test_shard_bytes(0xCD);
    let now = Instant::now();

    // Record 5 fetches at `now`.
    for i in 0..5 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i));
    }

    // At now + 200ms they should all be outside the 100ms window.
    let later = now + Duration::from_millis(200);
    assert_eq!(
        analytics.get_fetch_rate_at(&hash, later),
        0,
        "old fetches should be outside the window"
    );
}

#[test]
fn windowed_suggested_replicas_capped_at_10() {
    let mut analytics = SwarmAnalytics::with_window(Duration::from_secs(60), 1);
    let hash = test_shard_bytes(0xDE);
    let now = Instant::now();

    // 100 fetches with threshold 1 => suggested = 100, but capped at 10.
    for i in 0..100 {
        analytics.record_fetch_at(hash, now + Duration::from_millis(i));
    }

    let rec = analytics.get_recommendation_at(&hash, now + Duration::from_secs(1));
    match rec {
        ReplicationRecommendation::UrgentReplicate {
            suggested_replicas, ..
        } => {
            assert_eq!(
                suggested_replicas, 10,
                "suggested_replicas should be capped at 10"
            );
        }
        other => unreachable!("test: expected UrgentReplicate, got {:?}", other),
    }
}

// -- P6 convergence tests (the replication loop must STOP) -------------

/// The reconciler feedback loop MUST converge: given steady demand on a
/// shard, driving the actuator (fetch a replica → `set_replica_count` to
/// the new provider count) each cycle must make `ReplicationTrigger::check`
/// see `needed <= replicas` and STOP emitting a signal. Without the
/// `set_replica_count` feedback hook (the never-called convergence gap),
/// the replica count stays at 0 and the trigger fires forever.
///
/// This is the pure-logic mirror of the E.2 actuator loop in
/// `node/src/commands/connect.rs`.
#[test]
fn replication_loop_converges_then_stops() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(0x77);
    let node = test_node("hot-consumer");

    // Steady demand: 350 requests. With the default trigger
    // (requests_per_replica_threshold = 100), `needed` = ceil(350/100) = 4.
    for i in 0..350 {
        analytics.record_request(shard, node, test_pos(0.0, 0.0, 0.0), i);
    }

    let trigger = ReplicationTrigger::new(ReplicationConfig::default());

    // Simulate the actuator: each cycle, if a signal fires, "fetch" one
    // more replica (the local node becomes a provider) and feed the new
    // provider count back via set_replica_count. Track the trajectory.
    let mut provider_count: u32 = 0;
    analytics.set_replica_count(shard, provider_count);

    let mut trajectory = vec![provider_count];
    let mut converged_at = None;
    for cycle in 0..20 {
        let signals = trigger.check(&analytics);
        if signals.is_empty() {
            converged_at = Some(cycle);
            break;
        }
        // Actuator fetched one replica this cycle → provider count grows.
        provider_count += 1;
        // THE feedback hook: report the new provider count back.
        analytics.set_replica_count(shard, provider_count);
        trajectory.push(provider_count);
    }

    // 1. The count RISES (monotonic non-decreasing, strictly up while
    //    under-replicated).
    assert!(
        trajectory.windows(2).all(|w| w[1] >= w[0]),
        "replica count must rise monotonically, got {trajectory:?}"
    );
    assert!(
        *trajectory.last().expect("test: trajectory non-empty") > trajectory[0],
        "replica count must actually increase, got {trajectory:?}"
    );

    // 2. It STOPS (converges) — the trigger stops firing once replicas
    //    meet demand. needed = ceil(350/100) = 4 (>= min_replicas 3).
    let cycles = converged_at.expect("loop must converge (trigger must stop firing)");
    assert!(cycles > 0, "should take at least one cycle to converge");
    assert_eq!(
        analytics.get_replica_count(&shard),
        4,
        "converged replica count must equal demand-derived `needed` (ceil(350/100)=4)"
    );

    // 3. Once converged, further checks stay quiet (stable fixed point).
    assert!(
        trigger.check(&analytics).is_empty(),
        "converged loop must not re-fire — stable fixed point"
    );
}

/// Convergence must also STOP at `min_replicas` for lightly-loaded shards
/// (below the per-replica threshold), never over-replicating.
#[test]
fn replication_loop_converges_at_min_replicas() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(0x78);
    let node = test_node("light-consumer");

    // Low demand: 50 requests => needed = max(ceil(50/100), min=3) = 3.
    for i in 0..50 {
        analytics.record_request(shard, node, test_pos(0.0, 0.0, 0.0), i);
    }

    let trigger = ReplicationTrigger::new(ReplicationConfig::default());
    let mut provider_count = 0u32;
    analytics.set_replica_count(shard, provider_count);

    let mut converged = false;
    for _ in 0..10 {
        let signals = trigger.check(&analytics);
        if signals.is_empty() {
            converged = true;
            break;
        }
        provider_count += 1;
        analytics.set_replica_count(shard, provider_count);
    }

    assert!(converged, "light-load loop must converge");
    assert_eq!(
        analytics.get_replica_count(&shard),
        3,
        "must converge at min_replicas (3), not over-replicate"
    );
}
