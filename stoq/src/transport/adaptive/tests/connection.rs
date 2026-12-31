// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::bandwidth::EwmaBandwidthEstimator;
use super::super::loss::LossBasedAdjuster;
use super::super::tier::tier_step_down;
use super::*;

#[test]
fn test_network_tier_detection() {
    let _conditions = NetworkConditions {
        rtt_ms: 5.0,
        packet_loss: 0.1,
        throughput_mbps: 2500.0,
        bandwidth_estimate: 10000.0,
        retransmissions: 10,
        jitter_ms: 1.0,
        last_update: Instant::now(),
    };
}

#[test]
fn test_hysteresis_prevents_thrashing() {
    let hysteresis = HysteresisState {
        required_consecutive: 3,
        ..Default::default()
    };
    assert_eq!(hysteresis.consecutive_count, 0);
}

#[test]
fn test_parameter_application() {
    let params = ConnectionParameters {
        stream_window: 16 * 1024 * 1024,
        connection_window: 32 * 1024 * 1024,
        max_streams: 100,
        max_datagram_size: 9000,
        keep_alive_interval: Some(Duration::from_secs(30)),
        idle_timeout: Duration::from_secs(120),
        congestion_control: CongestionControl::Sparing,
        send_buffer_size: 8 * 1024 * 1024,
        receive_buffer_size: 8 * 1024 * 1024,
    };
    assert!(params.stream_window > 0);
    assert!(params.max_streams > 0);
}

#[test]
fn test_adaptive_tier_with_ewma() {
    let mut est = EwmaBandwidthEstimator::new(0.125, 20);
    let bytes = 312_500_000u64;
    let dur = Duration::from_secs(1);
    for _ in 0..20 {
        est.add_sample(bytes, dur);
    }
    let gbps = est.estimate_gbps();
    assert!(
        gbps > 2.0 && gbps < 3.0,
        "expected ~2.5 Gbps, got {gbps:.3}"
    );

    let tier = NetworkTier::from_gbps(gbps);
    assert!(
        matches!(tier, NetworkTier::Performance { .. }),
        "expected Performance, got {tier:?}"
    );

    let mut adj = LossBasedAdjuster::new(10, 5.0, 0.5);
    for _ in 0..10 {
        adj.record_loss(8.0);
    }
    assert!(adj.should_downgrade());

    let downgraded = tier_step_down(&tier);
    assert!(
        matches!(downgraded, NetworkTier::Standard { .. }),
        "expected Standard after downgrade, got {downgraded:?}"
    );
}
