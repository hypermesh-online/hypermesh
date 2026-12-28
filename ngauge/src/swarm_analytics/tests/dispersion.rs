// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::super::tests::{test_hash, test_node, test_pos};
use super::*;

// -- DispersionAdvisor tests (7.6) --

#[test]
fn dispersion_recommends_positions_near_demand() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(20);
    let node = test_node("consumer");

    // Cluster of consumers around (10, 10, 0).
    for i in 0..20 {
        let x = 9.0 + (i as f64 * 0.1);
        analytics.record_request(shard, node, test_pos(x, 10.0, 0.0), i);
    }

    let advisor = DispersionAdvisor::new();
    let recommendations = advisor.recommend_placement(&shard, &analytics, 2);

    assert!(
        !recommendations.is_empty(),
        "should recommend at least one placement"
    );
    // Recommended position should be near the demand cluster.
    for pos in &recommendations {
        let dist = matrix_distance(pos, &test_pos(10.0, 10.0, 0.0));
        assert!(
            dist < 5.0,
            "recommended position should be near demand cluster, got distance {dist}"
        );
    }
}

#[test]
fn dispersion_avoids_existing_replicas() {
    let mut analytics = SwarmAnalytics::new();
    let shard = test_hash(21);
    let node = test_node("consumer");

    // Demand at (5, 5, 0).
    for i in 0..10 {
        analytics.record_request(shard, node, test_pos(5.0, 5.0, 0.0), i);
    }

    let mut advisor = DispersionAdvisor::new();
    // Place existing replica at (5, 5, 0).
    advisor.register_replica(shard, test_pos(5.0, 5.0, 0.0));

    let recommendations = advisor.recommend_placement(&shard, &analytics, 1);
    // With only one demand cluster matching the existing replica,
    // the advisor should filter it out.
    for pos in &recommendations {
        let dist = matrix_distance(pos, &test_pos(5.0, 5.0, 0.0));
        assert!(
            dist >= 2.0,
            "should not recommend position too close to existing replica"
        );
    }
}
