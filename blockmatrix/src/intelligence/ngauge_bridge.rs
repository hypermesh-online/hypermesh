// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! NGauge intelligence bridge.
//!
//! Connects blockmatrix subsystems to ngauge's swarm analytics when the `intelligence` feature is enabled. Provides:
//!
//! - [`NGaugeBridge`]: which shards want more copies, by what
//!   `network/replication_service/feed.rs` counted.
//! - [`apply_path_recommendation`]: translates ngauge [`PathPolicyRecommendation`]
//!   into a strategy name string suitable for STOQ's `PathSelector::apply_recommendation`.

#[cfg(feature = "intelligence")]
use std::sync::Arc;

use hypermesh_lib::NetworkId;
#[cfg(feature = "intelligence")]
use ngauge::{
    PathPolicyRecommendation, ReplicationConfig, ReplicationSignal, ReplicationTrigger,
    SwarmAnalytics,
};

use crate::network::SwarmDemandTracker;

/// Translate an ngauge [`PathPolicyRecommendation`] into the
/// `(enable_redundant, strategy_name)` pair expected by
/// STOQ's `PathSelector::apply_recommendation`.
#[cfg(feature = "intelligence")]
pub fn apply_path_recommendation(rec: &PathPolicyRecommendation) -> (bool, &'static str) {
    use ngauge::routing_intel::SchedulingStrategy;
    let strategy_name = match rec.strategy {
        SchedulingStrategy::BandwidthWeighted => "BandwidthWeighted",
        SchedulingStrategy::LowestLatency => "LowestLatency",
        SchedulingStrategy::Redundant => "Redundant",
        SchedulingStrategy::RoundRobin => "RoundRobin",
    };
    (rec.enable_redundant, strategy_name)
}

// ---------------------------------------------------------------------------
// NGaugeBridge — periodic feeder + serialized demand summary
// ---------------------------------------------------------------------------

/// Reads the swarm's demand: which shards want more copies, and a summary to
/// tell another node. The feed itself is `network/replication_service/feed.rs`.
#[cfg(feature = "intelligence")]
pub struct NGaugeBridge {
    tracker: Arc<SwarmDemandTracker>,
    analytics: Arc<std::sync::Mutex<SwarmAnalytics>>,
    /// The network this bridge attributes demand + replication checks to. Under
    /// a single joined network this is that one canonical [`NetworkId`], so the
    /// bridge feeds/reads the same key the replication loops use.
    network_id: NetworkId,
}

#[cfg(feature = "intelligence")]
impl NGaugeBridge {
    /// Create a new bridge scoped to `network_id`.
    pub fn new(
        tracker: Arc<SwarmDemandTracker>,
        analytics: Arc<std::sync::Mutex<SwarmAnalytics>>,
        network_id: NetworkId,
    ) -> Self {
        Self {
            tracker,
            analytics,
            network_id,
        }
    }

    /// Run the ngauge [`ReplicationTrigger`] against the shared analytics
    /// snapshot and return the replication signals it produces.
    ///
    /// Caller is expected to drive the swarm closure: for each
    /// `Replicate` signal, look up providers via `ShardLocationIndex` and
    /// request additional copies via TAG_SHARD_FETCH (see Phase E.2).
    ///
    /// Acquires a synchronous lock on analytics. The lock is released
    /// before this function returns, so the caller can hold the returned
    /// signals across await points.
    pub fn check_replication_signals(&self) -> Vec<ReplicationSignal> {
        self.check_replication_signals_with(ReplicationConfig::default())
    }

    /// Variant of [`check_replication_signals`] that lets the caller
    /// override the trigger configuration.
    pub fn check_replication_signals_with(
        &self,
        config: ReplicationConfig,
    ) -> Vec<ReplicationSignal> {
        let trigger = ReplicationTrigger::new(config);
        match self.analytics.lock() {
            Ok(guard) => trigger.check_in_network(&guard, self.network_id),
            Err(e) => {
                tracing::warn!("ngauge bridge: analytics lock poisoned: {e}");
                Vec::new()
            }
        }
    }

    /// Produce serialized demand summaries suitable for cross-node transmission.
    ///
    /// Returns one JSON-encoded byte vector per tracked shard containing the
    /// shard hash, request count, and unique consumer count.
    pub async fn metrics_to_transmit(&self) -> Vec<Vec<u8>> {
        let snapshot = self.tracker.snapshot().await;
        snapshot
            .iter()
            .filter_map(|(hash, entry)| {
                let summary = serde_json::json!({
                    "shard_hash": hex::encode(hash.0),
                    "request_count": entry.request_count,
                    "unique_consumers": entry.requester_ids.len(),
                    "last_request_us": entry.last_request_us,
                });
                serde_json::to_vec(&summary).ok()
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[cfg(feature = "intelligence")]
mod tests {
    use super::*;
    use ngauge::routing_intel::SchedulingStrategy;
    use ngauge::PathPolicyRecommendation;

    #[test]
    fn path_recommendation_maps_strategies() {
        let rec = PathPolicyRecommendation {
            enable_redundant: false,
            strategy: SchedulingStrategy::BandwidthWeighted,
            congestion_level: 0.1,
        };
        let (redundant, name) = apply_path_recommendation(&rec);
        assert!(!redundant);
        assert_eq!(name, "BandwidthWeighted");

        let rec2 = PathPolicyRecommendation {
            enable_redundant: true,
            strategy: SchedulingStrategy::Redundant,
            congestion_level: 0.9,
        };
        let (redundant2, name2) = apply_path_recommendation(&rec2);
        assert!(redundant2);
        assert_eq!(name2, "Redundant");
    }
}
