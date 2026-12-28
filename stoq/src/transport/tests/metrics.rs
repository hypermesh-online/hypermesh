// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn new_metrics_are_zero() {
    let m = TransportMetrics::new();
    let snap = m.get_transport_snapshot(0);
    assert_eq!(snap.bytes_sent, 0);
    assert_eq!(snap.bytes_received, 0);
    assert_eq!(snap.active_connections, 0);
    assert_eq!(snap.avg_latency_us, 0);
    assert_eq!(snap.jitter_us, 0);
    assert_eq!(snap.packet_drops, 0);
    assert_eq!(snap.retransmissions, 0);
    assert!(snap.loss_ratio.abs() < 1e-9);
}

#[test]
fn bytes_tracking() {
    let m = TransportMetrics::new();
    m.record_bytes_sent(1024);
    m.record_bytes_sent(2048);
    m.record_bytes_received(512);

    let snap = m.get_transport_snapshot(0);
    assert_eq!(snap.bytes_sent, 3072);
    assert_eq!(snap.bytes_received, 512);
}

#[test]
fn latency_percentiles() {
    let m = TransportMetrics::new();
    // Record 100 latency samples from 1us to 100us
    for i in 1..=100u64 {
        m.record_latency(Duration::from_micros(i));
    }

    let snap = m.get_transport_snapshot(0);
    assert_eq!(snap.avg_latency_us, 50); // (1+100)/2 = 50.5, integer = 50
    assert_eq!(snap.min_latency_us, 1);
    assert_eq!(snap.max_latency_us, 100);
    assert!(snap.p50_latency_us >= 45 && snap.p50_latency_us <= 55);
    assert!(snap.p95_latency_us >= 90);
    assert!(snap.p99_latency_us >= 95);
    assert_eq!(snap.latency_sample_count, 100);
}

#[test]
fn jitter_computation() {
    let m = TransportMetrics::new();
    // Record alternating latencies to create jitter
    m.record_latency(Duration::from_micros(100));
    m.record_latency(Duration::from_micros(200));
    m.record_latency(Duration::from_micros(100));
    m.record_latency(Duration::from_micros(200));

    let snap = m.get_transport_snapshot(0);
    // Jitter = mean of |200-100|, |100-200|, |200-100| = 100
    assert_eq!(snap.jitter_us, 100);
}

#[test]
fn zero_jitter_for_constant_latency() {
    let m = TransportMetrics::new();
    m.record_latency(Duration::from_micros(50));
    m.record_latency(Duration::from_micros(50));
    m.record_latency(Duration::from_micros(50));

    let snap = m.get_transport_snapshot(0);
    assert_eq!(snap.jitter_us, 0);
}

#[test]
fn loss_ratio_computation() {
    let m = TransportMetrics::new();
    // Simulate 100 packets tokenized, 5 dropped
    for _ in 0..100 {
        m.record_packet_tokenized();
    }
    for _ in 0..5 {
        m.record_packet_drop();
    }

    let snap = m.get_transport_snapshot(2);
    assert!((snap.loss_ratio - 0.05).abs() < 1e-9);
    assert_eq!(snap.packet_drops, 5);
    assert_eq!(snap.active_connections, 2);
}

#[test]
fn retransmission_tracking() {
    let m = TransportMetrics::new();
    m.record_retransmission();
    m.record_retransmission();
    m.record_retransmission();

    let snap = m.get_transport_snapshot(0);
    assert_eq!(snap.retransmissions, 3);
}

#[test]
fn protocol_metrics_include_all_errors() {
    let m = TransportMetrics::new();
    m.record_connection_failure();
    m.record_sharding_error();
    m.record_reassembly_error();
    m.record_token_validation_failure();

    let proto = m.get_protocol_metrics();
    assert_eq!(proto.connection_failures, 1);
    assert_eq!(proto.sharding_errors, 1);
    assert_eq!(proto.reassembly_errors, 1);
    assert_eq!(proto.token_validation_failures, 1);
}

#[test]
fn transport_stats_backward_compat() {
    let m = TransportMetrics::new();
    m.record_bytes_sent(1000);
    m.record_latency(Duration::from_micros(500));

    let stats = m.get_stats(3);
    assert_eq!(stats.bytes_sent, 1000);
    assert_eq!(stats.active_connections, 3);
    assert_eq!(stats.avg_latency_us, 500);
}

#[test]
fn snapshot_serialization() {
    let m = TransportMetrics::new();
    m.record_bytes_sent(42);
    m.record_latency(Duration::from_micros(100));

    let snap = m.get_transport_snapshot(1);
    let json = serde_json::to_string(&snap).expect("test: serialize snapshot");
    let back: TransportSnapshot = serde_json::from_str(&json).expect("test: deserialize snapshot");
    assert_eq!(back.bytes_sent, 42);
    assert_eq!(back.avg_latency_us, 100);
}
