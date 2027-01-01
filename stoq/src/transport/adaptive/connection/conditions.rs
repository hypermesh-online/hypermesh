// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What is measured on a connection, and what is set from it.

use std::time::{Duration, Instant};

use crate::transport::{CongestionControl, NetworkTier};

#[derive(Debug, Clone)]
pub struct AdaptationStats {
    pub adaptation_count: u64,
    pub last_adaptation: Instant,
    pub current_tier: NetworkTier,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct NetworkConditions {
    pub rtt_ms: f64,
    pub packet_loss: f64,
    pub throughput_mbps: f64,
    pub bandwidth_estimate: f64,
    pub retransmissions: u64,
    pub jitter_ms: f64,
    pub last_update: Instant,
}

impl Default for NetworkConditions {
    fn default() -> Self {
        Self {
            rtt_ms: 0.0,
            packet_loss: 0.0,
            throughput_mbps: 0.0,
            bandwidth_estimate: 1000.0,
            retransmissions: 0,
            jitter_ms: 0.0,
            last_update: Instant::now(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionParameters {
    pub stream_window: u64,
    pub connection_window: u64,
    pub max_streams: u32,
    pub max_datagram_size: u16,
    pub keep_alive_interval: Option<Duration>,
    pub idle_timeout: Duration,
    pub congestion_control: CongestionControl,
    pub send_buffer_size: usize,
    pub receive_buffer_size: usize,
}

impl Default for ConnectionParameters {
    fn default() -> Self {
        Self {
            stream_window: 16 * 1024 * 1024,
            connection_window: 32 * 1024 * 1024,
            max_streams: 100,
            max_datagram_size: 1500,
            keep_alive_interval: Some(Duration::from_secs(30)),
            idle_timeout: Duration::from_secs(120),
            congestion_control: CongestionControl::Sparing,
            send_buffer_size: 8 * 1024 * 1024,
            receive_buffer_size: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct HysteresisState {
    pub(super) consecutive_count: u32,
    pub(super) _previous_tier: Option<NetworkTier>,
    pub(super) last_tier_change: Instant,
    pub(super) min_tier_stability: Duration,
    pub(super) required_consecutive: u32,
}

impl Default for HysteresisState {
    fn default() -> Self {
        Self {
            consecutive_count: 0,
            _previous_tier: None,
            last_tier_change: Instant::now(),
            min_tier_stability: Duration::from_secs(5),
            required_consecutive: 3,
        }
    }
}
