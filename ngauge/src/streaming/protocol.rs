// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! MetricsFrame wire format and payload types.
//!
//! Each [`MetricsFrame`] represents a single unit of streaming metrics data
//! flowing between HyperMesh nodes. Frames carry a monotonically increasing
//! sequence number per source and are tagged with the source's privacy mode.

use hypermesh_lib::{NodeId, PrivacyMode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::capacity::CapacityMetrics;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Errors that can occur during frame encoding / decoding.
#[derive(Debug, Error)]
pub enum ProtocolError {
    /// JSON serialization or deserialization failed.
    #[error("frame codec error: {0}")]
    Codec(#[from] serde_json::Error),
}

// ---------------------------------------------------------------------------
// MetricsFrame
// ---------------------------------------------------------------------------

/// A single unit of streaming metrics data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsFrame {
    /// Node that produced this frame.
    pub source_node: NodeId,
    /// Unix epoch timestamp in microseconds.
    pub timestamp_us: u64,
    /// Privacy mode of the source node at frame creation time.
    pub privacy_mode: PrivacyMode,
    /// The metrics payload carried by this frame.
    pub payload: MetricsPayload,
    /// Monotonically increasing sequence number per source node.
    pub sequence: u64,
}

impl MetricsFrame {
    /// Encode this frame to a byte vector (JSON for alpha, swappable to bincode).
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        Ok(serde_json::to_vec(self)?)
    }

    /// Decode a frame from a byte slice.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        Ok(serde_json::from_slice(bytes)?)
    }
}

// ---------------------------------------------------------------------------
// MetricsPayload
// ---------------------------------------------------------------------------

/// Variant payloads carried inside a [`MetricsFrame`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MetricsPayload {
    /// Node capacity measurements (bytes, compute, storage, bandwidth, uptime).
    Capacity(CapacitySnapshot),
    /// Congestion indicators (buffer fullness, queue depth, drops).
    Congestion(CongestionSnapshot),
    /// Routing quality metrics (latency, throughput, paths, connections).
    Routing(RoutingSnapshot),
    /// Economic activity metrics (in-flight float, settlement rate, packets).
    Economic(EconomicSnapshot),
    /// Spatial verification results from PoSPing probes.
    Verification(VerificationSnapshot),
    /// How busy a node is, and how much it keeps and would keep for others.
    Load(LoadSnapshot),
}

// ---------------------------------------------------------------------------
// Snapshot types
// ---------------------------------------------------------------------------

/// Point-in-time capacity measurements for streaming.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapacitySnapshot {
    /// Total bytes served to requestors.
    pub bytes_served: u64,
    /// Total compute units delivered.
    pub compute_delivered: u64,
    /// Bytes of storage currently maintained.
    pub storage_maintained_bytes: u64,
    /// Available bandwidth in bits per second.
    pub bandwidth_available_bps: u64,
    /// Uptime ratio (0.0 - 1.0).
    pub uptime_ratio: f64,
}

impl From<&CapacityMetrics> for CapacitySnapshot {
    fn from(m: &CapacityMetrics) -> Self {
        Self {
            bytes_served: m.bytes_served,
            compute_delivered: m.compute_delivered,
            storage_maintained_bytes: m.storage_maintained_bytes,
            bandwidth_available_bps: m.bandwidth_available_bps,
            uptime_ratio: m.uptime_f64(),
        }
    }
}

/// Point-in-time congestion indicators.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CongestionSnapshot {
    /// Buffer fullness ratio (0.0 = empty, 1.0 = full).
    pub buffer_fullness_ratio: f64,
    /// Current queue depth in items.
    pub queue_depth: u32,
    /// Packets dropped during this epoch.
    pub dropped_packets_epoch: u64,
    /// Average queue wait time in microseconds.
    pub avg_queue_wait_us: u64,
}

/// Point-in-time routing quality metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingSnapshot {
    /// Average latency in microseconds.
    pub avg_latency_us: u64,
    /// Throughput in bits per second.
    pub throughput_bps: u64,
    /// Number of available routing paths.
    pub path_count: u16,
    /// Active connection count.
    pub active_connections: u32,
}

/// Point-in-time economic activity metrics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EconomicSnapshot {
    /// Total in-flight gold-gram float.
    pub in_flight_float_grams: f64,
    /// Settlements completed per epoch.
    pub settlement_rate_per_epoch: f64,
    /// Number of active CAES packets.
    pub active_packets: u32,
    /// Holding amounts per market tier (L0, L1, L2, L3) in gold-grams.
    ///
    /// Index 0 = L0 (Retail), 1 = L1 (Professional), 2 = L2 (Institutional), 3 = L3 (Sovereign).
    #[serde(default)]
    pub holdings_by_tier_grams: [f64; 4],
    /// Fee distribution rate (fees earned per epoch in gold-grams).
    #[serde(default)]
    pub fee_rate_per_epoch_grams: f64,
    /// Number of packets in transit (not yet delivered).
    #[serde(default)]
    pub in_transit_count: u32,
    /// Total value of in-transit packets in gold-grams.
    #[serde(default)]
    pub in_transit_value_grams: f64,
}

/// Point-in-time spatial verification results from PoSPing probes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationSnapshot {
    /// Number of PoSPing probes sent this epoch.
    pub probes_sent: u32,
    /// Number of probes that returned consistent.
    pub probes_passed: u32,
    /// Average response time in microseconds.
    pub avg_response_time_us: u64,
    /// Consistency ratio (probes_passed / probes_sent), 0.0 to 1.0.
    pub consistency_ratio: f64,
    /// Epoch number these results cover.
    pub epoch: u64,
}

/// What a node measured of itself just now. What it could not measure is `None`, never zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadSnapshot {
    /// Share of the processors' time in use (0.0 - 1.0).
    pub cpu: Option<f64>,
    /// Share of the memory in use (0.0 - 1.0).
    pub memory: Option<f64>,
    /// Bytes it keeps for others.
    pub kept_bytes: u64,
    /// Bytes it would still keep for others. Zero is exact: it keeps nothing more.
    pub lendable_bytes: u64,
    /// Seconds since it started.
    pub uptime_secs: u64,
}

impl LoadSnapshot {
    /// The same, with shares that are shares: what comes from another node may be anything.
    pub fn within_bounds(self) -> Self {
        let share = |value: f64| value.is_finite().then(|| value.clamp(0.0, 1.0));
        Self {
            cpu: self.cpu.and_then(share),
            memory: self.memory.and_then(share),
            ..self
        }
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/protocol.rs"]
mod tests;
