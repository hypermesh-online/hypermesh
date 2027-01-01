// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! How a shard is passed on from node to node.

use hypermesh_lib::{ContentHash, NodeId};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// CascadeMetrics (Item 7.7)
// ---------------------------------------------------------------------------

/// A single cascade hop record.
#[derive(Debug, Clone)]
pub struct CascadeHop {
    /// Shard being relayed.
    pub shard_id: ContentHash,
    /// Node that sent the shard.
    pub from_node: NodeId,
    /// Node that received the shard.
    pub to_node: NodeId,
    /// Latency in milliseconds for this hop.
    pub latency_ms: u64,
    /// Unix microsecond timestamp.
    pub timestamp_us: u64,
}

/// Aggregated cascade statistics for a shard.
#[derive(Debug, Clone)]
pub struct CascadeStats {
    /// Number of hops recorded.
    pub hop_count: usize,
    /// Average latency per hop in milliseconds.
    pub avg_latency_ms: f64,
    /// Total propagation time (sum of all hop latencies) in ms.
    pub total_latency_ms: u64,
    /// Node with the highest relay load (most outbound hops).
    pub bottleneck_node: Option<NodeId>,
    /// Maximum latency of any single hop.
    pub max_hop_latency_ms: u64,
}

/// Tracks cascade propagation performance across the swarm.
pub struct CascadeTracker {
    /// Per-shard cascade hops.
    hops: HashMap<ContentHash, Vec<CascadeHop>>,
    /// Maximum hops to retain per shard.
    max_hops_per_shard: usize,
}

impl CascadeTracker {
    /// Create a new cascade tracker.
    pub fn new(max_hops_per_shard: usize) -> Self {
        Self {
            hops: HashMap::new(),
            max_hops_per_shard,
        }
    }

    /// Record a cascade hop.
    pub fn record_cascade_hop(
        &mut self,
        shard_id: ContentHash,
        from_node: NodeId,
        to_node: NodeId,
        latency_ms: u64,
        timestamp_us: u64,
    ) {
        let hop_list = self.hops.entry(shard_id).or_default();
        hop_list.push(CascadeHop {
            shard_id,
            from_node,
            to_node,
            latency_ms,
            timestamp_us,
        });

        // Trim to max.
        while hop_list.len() > self.max_hops_per_shard {
            hop_list.remove(0);
        }
    }

    /// Get cascade statistics for a shard.
    pub fn get_cascade_stats(&self, shard_id: &ContentHash) -> Option<CascadeStats> {
        let hops = self.hops.get(shard_id)?;
        if hops.is_empty() {
            return None;
        }

        let hop_count = hops.len();
        let total_latency_ms: u64 = hops.iter().map(|h| h.latency_ms).sum();
        let avg_latency_ms = total_latency_ms as f64 / hop_count as f64;
        let max_hop_latency_ms = hops.iter().map(|h| h.latency_ms).max().unwrap_or(0);

        // Find bottleneck: node with most outbound relays.
        let mut relay_counts: HashMap<NodeId, usize> = HashMap::new();
        for hop in hops {
            *relay_counts.entry(hop.from_node).or_insert(0) += 1;
        }
        let bottleneck_node = relay_counts
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map(|(node, _)| node);

        Some(CascadeStats {
            hop_count,
            avg_latency_ms,
            total_latency_ms,
            bottleneck_node,
            max_hop_latency_ms,
        })
    }

    /// Get per-node relay load (outbound hop counts).
    pub fn get_relay_loads(&self) -> HashMap<NodeId, usize> {
        let mut loads: HashMap<NodeId, usize> = HashMap::new();
        for hop_list in self.hops.values() {
            for hop in hop_list {
                *loads.entry(hop.from_node).or_insert(0) += 1;
            }
        }
        loads
    }
}

impl Default for CascadeTracker {
    fn default() -> Self {
        Self::new(1000)
    }
}

#[cfg(test)]
#[path = "tests/cascade.rs"]
mod tests;
