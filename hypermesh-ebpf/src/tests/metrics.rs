// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_metrics_collector() {
    let collector = HyperMeshMetricsCollector::new().expect("test: create metrics collector");

    collector.record_pos_validation(true);
    collector.record_pos_validation(false);
    collector.record_asset_validation(true, false);
    collector.record_routing_validation(true, false);
    collector.record_privacy_connection(1);

    let metrics = collector.collect();

    assert_eq!(metrics.pos_metrics.total_validations, 2);
    assert_eq!(metrics.pos_metrics.successful, 1);
    assert_eq!(metrics.pos_metrics.failed, 1);
    assert_eq!(metrics.asset_metrics.total_validations, 1);
    assert_eq!(metrics.routing_metrics.total_validations, 1);
    assert_eq!(metrics.privacy_metrics.private_connections, 1);
}

#[test]
fn test_success_rates() {
    let mut metrics = HyperMeshMetrics::default();
    metrics.pos_metrics.total_validations = 100;
    metrics.pos_metrics.successful = 95;
    metrics.pos_metrics.failed = 5;

    assert_eq!(metrics.pos_metrics.success_rate(), 95.0);
    assert_eq!(metrics.pos_metrics.failure_rate(), 5.0);
}

#[test]
fn test_metrics_reset() {
    let collector = HyperMeshMetricsCollector::new().expect("test: create metrics collector");

    collector.record_pos_validation(true);
    collector.record_asset_validation(true, false);

    let metrics = collector.collect();
    assert!(metrics.pos_metrics.total_validations > 0);

    collector.reset();

    let metrics = collector.collect();
    assert_eq!(metrics.pos_metrics.total_validations, 0);
    assert_eq!(metrics.asset_metrics.total_validations, 0);
}

#[test]
fn test_transport_metrics() {
    let collector = HyperMeshMetricsCollector::new().expect("test: create metrics collector");

    collector.record_transport_packet(1500);
    collector.record_transport_packet(800);
    collector.record_transport_drop();
    collector.record_transport_redirect();
    collector.record_zero_copy();
    collector.record_memcpy();

    let metrics = collector.collect();
    assert_eq!(metrics.transport_metrics.total_packets, 2);
    assert_eq!(metrics.transport_metrics.total_bytes, 2300);
    assert_eq!(metrics.transport_metrics.kernel_drops, 1);
    assert_eq!(metrics.transport_metrics.af_xdp_redirects, 1);
    assert_eq!(metrics.transport_metrics.zero_copy_ops, 1);
    assert_eq!(metrics.transport_metrics.memcpy_ops, 1);
}

#[test]
fn test_transport_metrics_reset() {
    let collector = HyperMeshMetricsCollector::new().expect("test: create metrics collector");

    collector.record_transport_packet(1000);
    collector.record_transport_drop();

    let metrics = collector.collect();
    assert_eq!(metrics.transport_metrics.total_packets, 1);

    collector.reset();

    let metrics = collector.collect();
    assert_eq!(metrics.transport_metrics.total_packets, 0);
    assert_eq!(metrics.transport_metrics.kernel_drops, 0);
}
