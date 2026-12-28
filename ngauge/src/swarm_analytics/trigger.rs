// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! When a shard should be copied once more.

use hypermesh_lib::{ContentHash, NetworkId};

use super::SwarmAnalytics;

// ---------------------------------------------------------------------------
// ReplicationTrigger (Item 7.5)
// ---------------------------------------------------------------------------

/// Signal emitted when a shard needs more replicas.
#[derive(Debug, Clone)]
pub struct ReplicationSignal {
    /// The shard that needs replication.
    pub shard_id: ContentHash,
    /// Urgency level (higher = more urgent).
    pub urgency: f64,
    /// Suggested new replica count.
    pub suggested_count: u32,
    /// Requests counted since the node started.
    pub current_request_rate: u64,
    /// Current replica count.
    pub current_replicas: u32,
}

/// Configuration for replication triggers.
#[derive(Debug, Clone)]
pub struct ReplicationConfig {
    /// One more replica is wanted for each time this many requests were counted.
    pub requests_per_replica_threshold: u64,
    /// Maximum replicas to suggest.
    pub max_replicas: u32,
    /// Minimum replicas below which urgency is high.
    pub min_replicas: u32,
}

impl Default for ReplicationConfig {
    fn default() -> Self {
        Self {
            requests_per_replica_threshold: 100,
            max_replicas: 20,
            min_replicas: 3,
        }
    }
}

/// Monitors shard demand vs replica count and emits replication signals.
pub struct ReplicationTrigger {
    config: ReplicationConfig,
}

impl ReplicationTrigger {
    /// Create a new replication trigger with the given configuration.
    pub fn new(config: ReplicationConfig) -> Self {
        Self { config }
    }

    /// Check all tracked shards (across all networks) and return signals for those
    /// needing replication. Only [`DEFAULT_NETWORK`] is present,
    /// so this is identical to the flat check.
    pub fn check(&self, analytics: &SwarmAnalytics) -> Vec<ReplicationSignal> {
        self.check_filtered(analytics, None)
    }

    /// Check only the shards in a specific network.
    pub fn check_in_network(
        &self,
        analytics: &SwarmAnalytics,
        network_id: NetworkId,
    ) -> Vec<ReplicationSignal> {
        self.check_filtered(analytics, Some(network_id))
    }

    /// Shared implementation: `network_filter = None` spans all networks, `Some(w)`
    /// restricts to network `w`.
    fn check_filtered(
        &self,
        analytics: &SwarmAnalytics,
        network_filter: Option<NetworkId>,
    ) -> Vec<ReplicationSignal> {
        let mut signals = Vec::new();

        for ((network, shard_id), popularity) in &analytics.shard_data {
            if let Some(w) = network_filter {
                if *network != w {
                    continue;
                }
            }
            let replicas = analytics.get_replica_count_in_network(*network, shard_id);
            let rate = popularity.request_count;
            let threshold = self.config.requests_per_replica_threshold;

            // Demand exceeds what current replicas can serve.
            let needed = if threshold > 0 {
                ((rate as f64 / threshold as f64).ceil() as u32).max(self.config.min_replicas)
            } else {
                self.config.min_replicas
            };

            if needed > replicas {
                let suggested = needed.min(self.config.max_replicas);
                let urgency = if replicas < self.config.min_replicas {
                    1.0 // Critical: below minimum
                } else {
                    (needed as f64 - replicas as f64) / needed as f64
                };

                signals.push(ReplicationSignal {
                    shard_id: *shard_id,
                    urgency,
                    suggested_count: suggested,
                    current_request_rate: rate,
                    current_replicas: replicas,
                });
            }
        }

        // Sort by urgency descending.
        signals.sort_by(|a, b| {
            b.urgency
                .partial_cmp(&a.urgency)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        signals
    }
}

#[cfg(test)]
#[path = "tests/trigger.rs"]
mod tests;
