// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

fn test_node() -> NodeId {
    NodeId::from_public_key(b"stream-node-001")
}

fn capacity_frame() -> MetricsFrame {
    MetricsFrame {
        source_node: test_node(),
        timestamp_us: 1_700_000_000_000_000,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Capacity(CapacitySnapshot {
            bytes_served: 1024,
            compute_delivered: 500,
            storage_maintained_bytes: 2048,
            bandwidth_available_bps: 1_000_000,
            uptime_ratio: 0.99,
        }),
        sequence: 1,
    }
}

fn congestion_frame() -> MetricsFrame {
    MetricsFrame {
        source_node: test_node(),
        timestamp_us: 1_700_000_000_000_001,
        privacy_mode: PrivacyMode::PRIVATE,
        payload: MetricsPayload::Congestion(CongestionSnapshot {
            buffer_fullness_ratio: 0.75,
            queue_depth: 42,
            dropped_packets_epoch: 3,
            avg_queue_wait_us: 150,
        }),
        sequence: 2,
    }
}

fn routing_frame() -> MetricsFrame {
    MetricsFrame {
        source_node: test_node(),
        timestamp_us: 1_700_000_000_000_002,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Routing(RoutingSnapshot {
            avg_latency_us: 5000,
            throughput_bps: 500_000_000,
            path_count: 3,
            active_connections: 15,
        }),
        sequence: 3,
    }
}

fn economic_frame() -> MetricsFrame {
    MetricsFrame {
        source_node: test_node(),
        timestamp_us: 1_700_000_000_000_003,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Economic(EconomicSnapshot {
            in_flight_float_grams: 42.5,
            settlement_rate_per_epoch: 10.0,
            active_packets: 7,
            holdings_by_tier_grams: [10.0, 15.0, 12.5, 5.0],
            fee_rate_per_epoch_grams: 0.5,
            in_transit_count: 3,
            in_transit_value_grams: 18.0,
        }),
        sequence: 4,
    }
}

#[test]
fn encode_decode_capacity_roundtrip() {
    let frame = capacity_frame();
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode capacity frame");
    assert_eq!(decoded.source_node, test_node());
    assert_eq!(decoded.sequence, 1);
    match &decoded.payload {
        MetricsPayload::Capacity(c) => {
            assert_eq!(c.bytes_served, 1024);
            assert!((c.uptime_ratio - 0.99).abs() < 1e-9);
        }
        _ => panic!("test: expected Capacity payload"),
    }
}

#[test]
fn encode_decode_congestion_roundtrip() {
    let frame = congestion_frame();
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode congestion frame");
    assert_eq!(decoded.sequence, 2);
    match &decoded.payload {
        MetricsPayload::Congestion(c) => {
            assert_eq!(c.queue_depth, 42);
            assert_eq!(c.dropped_packets_epoch, 3);
        }
        _ => panic!("test: expected Congestion payload"),
    }
}

#[test]
fn encode_decode_routing_roundtrip() {
    let frame = routing_frame();
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode routing frame");
    assert_eq!(decoded.sequence, 3);
    match &decoded.payload {
        MetricsPayload::Routing(r) => {
            assert_eq!(r.avg_latency_us, 5000);
            assert_eq!(r.path_count, 3);
        }
        _ => panic!("test: expected Routing payload"),
    }
}

#[test]
fn encode_decode_economic_roundtrip() {
    let frame = economic_frame();
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode economic frame");
    assert_eq!(decoded.sequence, 4);
    match &decoded.payload {
        MetricsPayload::Economic(e) => {
            assert!((e.in_flight_float_grams - 42.5).abs() < 1e-9);
            assert_eq!(e.active_packets, 7);
            // New fields
            assert!((e.holdings_by_tier_grams[0] - 10.0).abs() < 1e-9);
            assert!((e.holdings_by_tier_grams[3] - 5.0).abs() < 1e-9);
            assert!((e.fee_rate_per_epoch_grams - 0.5).abs() < 1e-9);
            assert_eq!(e.in_transit_count, 3);
            assert!((e.in_transit_value_grams - 18.0).abs() < 1e-9);
        }
        _ => panic!("test: expected Economic payload"),
    }
}

#[test]
fn economic_snapshot_default_has_zeroed_new_fields() {
    let snap = EconomicSnapshot::default();
    assert!(snap.in_flight_float_grams.abs() < 1e-9);
    assert_eq!(snap.active_packets, 0);
    assert_eq!(snap.holdings_by_tier_grams, [0.0; 4]);
    assert!(snap.fee_rate_per_epoch_grams.abs() < 1e-9);
    assert_eq!(snap.in_transit_count, 0);
    assert!(snap.in_transit_value_grams.abs() < 1e-9);
}

#[test]
fn economic_backward_compat_deserialization() {
    // Simulate old-format JSON without new fields -- serde(default) should fill zeros
    let old_json = r#"{
            "in_flight_float_grams": 5.0,
            "settlement_rate_per_epoch": 2.0,
            "active_packets": 1
        }"#;
    let snap: EconomicSnapshot =
        serde_json::from_str(old_json).expect("test: deserialize old format");
    assert!((snap.in_flight_float_grams - 5.0).abs() < 1e-9);
    assert_eq!(snap.active_packets, 1);
    // New fields should default to zero
    assert_eq!(snap.holdings_by_tier_grams, [0.0; 4]);
    assert!(snap.fee_rate_per_epoch_grams.abs() < 1e-9);
    assert_eq!(snap.in_transit_count, 0);
}

fn verification_frame() -> MetricsFrame {
    MetricsFrame {
        source_node: test_node(),
        timestamp_us: 1_700_000_000_000_004,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Verification(VerificationSnapshot {
            probes_sent: 100,
            probes_passed: 95,
            avg_response_time_us: 1200,
            consistency_ratio: 0.95,
            epoch: 42,
        }),
        sequence: 5,
    }
}

#[test]
fn encode_decode_verification_roundtrip() {
    let frame = verification_frame();
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode verification frame");
    assert_eq!(decoded.sequence, 5);
    match &decoded.payload {
        MetricsPayload::Verification(v) => {
            assert_eq!(v.probes_sent, 100);
            assert_eq!(v.probes_passed, 95);
            assert_eq!(v.avg_response_time_us, 1200);
            assert!((v.consistency_ratio - 0.95).abs() < 1e-9);
            assert_eq!(v.epoch, 42);
        }
        _ => unreachable!("test: expected Verification payload"), // test-only
    }
}

#[test]
fn capacity_snapshot_from_capacity_metrics() {
    let metrics = CapacityMetrics::new(
        1_073_741_824,
        1_000_000,
        10_737_418_240,
        1_000_000_000,
        0.95,
    );
    let snapshot = CapacitySnapshot::from(&metrics);
    assert_eq!(snapshot.bytes_served, 1_073_741_824);
    assert_eq!(snapshot.compute_delivered, 1_000_000);
    assert_eq!(snapshot.storage_maintained_bytes, 10_737_418_240);
    assert_eq!(snapshot.bandwidth_available_bps, 1_000_000_000);
    assert!((snapshot.uptime_ratio - 0.95).abs() < 1e-3);
}

#[test]
fn frame_with_each_privacy_mode_serializes() {
    for mode in &[
        PrivacyMode::ANONYMOUS,
        PrivacyMode::PRIVATE,
        PrivacyMode::PUBLIC,
    ] {
        let frame = MetricsFrame {
            source_node: test_node(),
            timestamp_us: 100,
            privacy_mode: *mode,
            payload: MetricsPayload::Capacity(CapacitySnapshot {
                bytes_served: 0,
                compute_delivered: 0,
                storage_maintained_bytes: 0,
                bandwidth_available_bps: 0,
                uptime_ratio: 0.0,
            }),
            sequence: 0,
        };
        let bytes = frame.encode().expect("test: encode frame");
        let decoded = MetricsFrame::decode(&bytes).expect("test: decode frame with privacy mode");
        assert_eq!(decoded.privacy_mode, *mode);
    }
}

#[test]
fn zero_values_handle_correctly() {
    let frame = MetricsFrame {
        source_node: NodeId::from_public_key(b"zero-node"),
        timestamp_us: 0,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Capacity(CapacitySnapshot {
            bytes_served: 0,
            compute_delivered: 0,
            storage_maintained_bytes: 0,
            bandwidth_available_bps: 0,
            uptime_ratio: 0.0,
        }),
        sequence: 0,
    };
    let bytes = frame.encode().expect("test: encode frame");
    let decoded = MetricsFrame::decode(&bytes).expect("test: decode zero-value frame");
    assert_eq!(decoded.timestamp_us, 0);
    assert_eq!(decoded.sequence, 0);
    match &decoded.payload {
        MetricsPayload::Capacity(c) => {
            assert_eq!(c.bytes_served, 0);
            assert!((c.uptime_ratio).abs() < 1e-9);
        }
        _ => panic!("test: expected Capacity payload"),
    }
}

#[test]
fn sequence_numbering_monotonic() {
    let frames: Vec<MetricsFrame> = (0..5)
        .map(|i| MetricsFrame {
            source_node: test_node(),
            timestamp_us: 100 + i,
            privacy_mode: PrivacyMode::PUBLIC,
            payload: MetricsPayload::Capacity(CapacitySnapshot {
                bytes_served: i,
                compute_delivered: 0,
                storage_maintained_bytes: 0,
                bandwidth_available_bps: 0,
                uptime_ratio: 0.0,
            }),
            sequence: i,
        })
        .collect();

    for window in frames.windows(2) {
        assert!(
            window[1].sequence > window[0].sequence,
            "sequence must be monotonically increasing"
        );
    }
}

#[test]
fn a_load_says_what_was_not_measured_and_its_shares_are_shares() {
    let load = LoadSnapshot {
        cpu: None,
        memory: Some(1e300),
        kept_bytes: 5,
        lendable_bytes: 0,
        uptime_secs: 7,
    };
    let frame = MetricsFrame {
        payload: MetricsPayload::Load(load.clone()),
        ..capacity_frame()
    };
    let text = frame.encode().expect("test: encode");
    assert!(String::from_utf8_lossy(&text).contains("\"cpu\":null"));
    let decoded = MetricsFrame::decode(&text).expect("test: decode");
    let MetricsPayload::Load(got) = decoded.payload else {
        unreachable!("test: a load went in");
    };
    assert_eq!(got, load);
    assert_eq!(got.within_bounds().memory, Some(1.0));
    let nonsense = LoadSnapshot {
        cpu: Some(f64::NAN),
        memory: Some(-3.0),
        ..load
    };
    let bounded = nonsense.within_bounds();
    assert_eq!((bounded.cpu, bounded.memory), (None, Some(0.0)));
}
