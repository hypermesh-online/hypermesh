// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use hypermesh_lib::MatrixPosition;

fn make_reflector(node_id: &str, health: f64, height: u64, last_seen: u64) -> Reflector {
    Reflector {
        node_id: node_id.to_string(),
        position: MatrixPosition {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        last_seen,
        block_height: height,
        health_score: health,
        privacy_mode: PrivacyMode::PUBLIC,
    }
}

fn test_config() -> ReflectorConfig {
    ReflectorConfig {
        min_reflectors: 2,
        max_reflectors: 5,
        health_threshold: 0.3,
        stale_timeout_ms: 10_000,
    }
}

#[test]
fn test_create_pool() {
    let pool = ReflectorPool::new(test_config());
    assert!(pool.tracked_networks().is_empty());
    assert_eq!(pool.total_count("net"), 0);
}

#[test]
fn test_register_and_remove_reflector() {
    let mut pool = ReflectorPool::new(test_config());

    let r = make_reflector("node-1", 0.9, 100, 5000);
    pool.register_reflector("net-alpha", r);

    assert_eq!(pool.total_count("net-alpha"), 1);

    let removed = pool.remove_reflector("net-alpha", "node-1");
    assert!(removed);
    assert_eq!(pool.total_count("net-alpha"), 0);

    // Removing again returns false
    assert!(!pool.remove_reflector("net-alpha", "node-1"));
}

#[test]
fn test_get_best_reflectors_sorted_by_health() {
    let mut pool = ReflectorPool::new(test_config());

    pool.register_reflector("net", make_reflector("low", 0.4, 50, 100));
    pool.register_reflector("net", make_reflector("high", 0.95, 50, 100));
    pool.register_reflector("net", make_reflector("mid", 0.7, 50, 100));

    let best = pool.get_best_reflectors("net", 2);
    assert_eq!(best.len(), 2);
    assert_eq!(best[0].node_id, "high");
    assert_eq!(best[1].node_id, "mid");
}

#[test]
fn test_health_threshold_filtering() {
    let mut pool = ReflectorPool::new(test_config());

    // Below threshold (0.3)
    pool.register_reflector("net", make_reflector("bad", 0.1, 50, 100));
    // Above threshold
    pool.register_reflector("net", make_reflector("good", 0.5, 50, 100));

    let best = pool.get_best_reflectors("net", 10);
    assert_eq!(best.len(), 1);
    assert_eq!(best[0].node_id, "good");
}

#[test]
fn test_is_healthy() {
    let mut pool = ReflectorPool::new(test_config());

    // Need min_reflectors=2 healthy ones
    pool.register_reflector("net", make_reflector("n1", 0.8, 10, 100));
    assert!(!pool.is_healthy("net")); // Only 1

    pool.register_reflector("net", make_reflector("n2", 0.9, 10, 100));
    assert!(pool.is_healthy("net")); // Now 2

    // Unknown network
    assert!(!pool.is_healthy("nonexistent"));
}

#[test]
fn test_update_health() {
    let mut pool = ReflectorPool::new(test_config());

    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));

    pool.update_health("n1", 0.9);

    let best = pool.get_best_reflectors("net", 1);
    assert_eq!(best.len(), 1);
    assert!((best[0].health_score - 0.9).abs() < f64::EPSILON);
}

#[test]
fn test_update_health_clamped() {
    let mut pool = ReflectorPool::new(test_config());

    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));

    pool.update_health("n1", 1.5); // Should clamp to 1.0
    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 1.0).abs() < f64::EPSILON);
}

#[test]
fn test_prune_stale() {
    let mut pool = ReflectorPool::new(test_config());

    // last_seen is in seconds; stale_timeout_ms = 10_000 (10 seconds)
    // Reflector seen at second 5
    pool.register_reflector("net", make_reflector("old", 0.8, 10, 5));
    // Reflector seen at second 20
    pool.register_reflector("net", make_reflector("new", 0.9, 10, 20));

    assert_eq!(pool.total_count("net"), 2);

    // now_ms = 25_000 (second 25). Cutoff = (25000 - 10000) / 1000 = 15.
    // "old" last_seen=5 < 15 -> pruned
    // "new" last_seen=20 >= 15 -> kept
    let pruned = pool.prune_stale(25_000);
    assert_eq!(pruned, 1);
    assert_eq!(pool.total_count("net"), 1);

    let best = pool.get_best_reflectors("net", 10);
    assert_eq!(best[0].node_id, "new");
}

#[test]
fn test_max_reflectors_eviction() {
    let config = ReflectorConfig {
        max_reflectors: 3,
        ..test_config()
    };
    let mut pool = ReflectorPool::new(config);

    pool.register_reflector("net", make_reflector("a", 0.5, 10, 100));
    pool.register_reflector("net", make_reflector("b", 0.6, 10, 100));
    pool.register_reflector("net", make_reflector("c", 0.7, 10, 100));

    // Pool is full (3). Add a better one -> should evict "a" (lowest health)
    pool.register_reflector("net", make_reflector("d", 0.8, 10, 100));

    assert_eq!(pool.total_count("net"), 3);

    let best = pool.get_best_reflectors("net", 10);
    let ids: Vec<&str> = best.iter().map(|r| r.node_id.as_str()).collect();
    assert!(!ids.contains(&"a")); // "a" was evicted
    assert!(ids.contains(&"d")); // "d" was added
}

#[test]
fn test_register_update_existing() {
    let mut pool = ReflectorPool::new(test_config());

    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));
    // Update same node with new height and health
    pool.register_reflector("net", make_reflector("n1", 0.9, 50, 200));

    assert_eq!(pool.total_count("net"), 1);

    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 0.9).abs() < f64::EPSILON);
    assert_eq!(best[0].block_height, 50);
}

#[test]
fn test_tracked_networks() {
    let mut pool = ReflectorPool::new(test_config());

    pool.register_reflector("alpha", make_reflector("n1", 0.8, 10, 100));
    pool.register_reflector("beta", make_reflector("n2", 0.8, 10, 100));

    let networks = pool.tracked_networks();
    assert_eq!(networks.len(), 2);
    assert!(networks.contains(&"alpha"));
    assert!(networks.contains(&"beta"));
}

#[test]
fn test_update_reflector_health_success() {
    let mut pool = ReflectorPool::new(test_config());
    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));

    pool.update_reflector_health("n1", "net", true);
    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 0.55).abs() < f64::EPSILON);
}

#[test]
fn test_update_reflector_health_failure() {
    let mut pool = ReflectorPool::new(test_config());
    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));

    pool.update_reflector_health("n1", "net", false);
    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 0.4).abs() < f64::EPSILON);
}

#[test]
fn test_update_reflector_health_clamped_bounds() {
    let mut pool = ReflectorPool::new(test_config());
    pool.register_reflector("net", make_reflector("n1", 0.98, 10, 100));

    // Multiple successes should clamp at 1.0
    pool.update_reflector_health("n1", "net", true);
    pool.update_reflector_health("n1", "net", true);
    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 1.0).abs() < f64::EPSILON);

    // Now fail enough to reach 0.0
    let mut pool2 = ReflectorPool::new(test_config());
    pool2.register_reflector("net", make_reflector("n2", 0.05, 10, 100));
    pool2.update_reflector_health("n2", "net", false);
    // 0.05 - 0.1 = clamped to 0.0
    let all: Vec<_> = pool2.get_best_reflectors("net", 10);
    // Below health_threshold so won't appear in best
    assert!(all.is_empty());
}

#[test]
fn test_update_reflector_health_unknown_noop() {
    let mut pool = ReflectorPool::new(test_config());
    pool.register_reflector("net", make_reflector("n1", 0.5, 10, 100));

    // Unknown node_id or network_id should be a no-op
    pool.update_reflector_health("nonexistent", "net", true);
    pool.update_reflector_health("n1", "other-net", true);

    let best = pool.get_best_reflectors("net", 1);
    assert!((best[0].health_score - 0.5).abs() < f64::EPSILON);
}
