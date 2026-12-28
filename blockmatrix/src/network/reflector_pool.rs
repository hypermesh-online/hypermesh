// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Reflector pool for tracking block availability across the network
//!
//! A reflector is a peer node that holds replicas of blocks for a given
//! Network scope chain. The pool tracks which nodes are available, their
//! health scores, and selects the best reflectors for sync operations.
//!
//! Reflector selection considers:
//! - Health score (uptime, responsiveness)
//! - Block height (how up-to-date the reflector is)
//! - Staleness (when it was last seen)

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::bootstrap::PrivacyMode;
use hypermesh_lib::{MatrixPosition, NetworkId};

/// The reflectors of a single network, plus the wire label that network was
/// registered under.
///
/// The label is retained so `tracked_networks` and log lines reproduce the
/// byte-identical wire string a caller used, even though the pool keys by the
/// canonical [`NetworkId`].
#[derive(Debug, Default)]
struct NetworkReflectors {
    /// Wire/JSON label of this network (its JSON-wire-boundary representation).
    label: String,
    /// Reflectors keyed by node_id.
    nodes: HashMap<String, Reflector>,
}

/// Tracks block replicas across the network for redundancy and availability.
///
/// Each network scope can have multiple reflectors. The pool monitors their
/// health and provides sorted selection for sync operations.
pub struct ReflectorPool {
    /// Available reflectors keyed by canonical [`NetworkId`], then by node_id.
    ///
    /// Callers address networks by their wire string; each method maps it to a
    /// `NetworkId` via [`NetworkId::from_wire_str`] before touching the map.
    reflectors: HashMap<NetworkId, NetworkReflectors>,
    /// Configuration
    config: ReflectorConfig,
}

/// A peer node serving as a block reflector for a network
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reflector {
    /// Unique identifier of the reflector node
    pub node_id: String,
    /// Position in the Block-MATRIX topology
    pub position: MatrixPosition,
    /// Unix timestamp (seconds) when this reflector was last seen
    pub last_seen: u64,
    /// Highest block this reflector has reported
    pub block_height: u64,
    /// Health score from 0.0 (dead) to 1.0 (perfect)
    pub health_score: f64,
    /// Privacy mode of the reflector
    pub privacy_mode: PrivacyMode,
}

/// Configuration for the reflector pool
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflectorConfig {
    /// Minimum number of reflectors needed for a network to be healthy
    pub min_reflectors: usize,
    /// Maximum reflectors to track per network
    pub max_reflectors: usize,
    /// Minimum health score to be eligible for selection
    pub health_threshold: f64,
    /// Milliseconds after which a reflector is considered stale
    pub stale_timeout_ms: u64,
}

impl Default for ReflectorConfig {
    fn default() -> Self {
        Self {
            min_reflectors: 3,
            max_reflectors: 50,
            health_threshold: 0.3,
            stale_timeout_ms: 30_000,
        }
    }
}

impl ReflectorPool {
    /// Create a new reflector pool with the given configuration
    pub fn new(config: ReflectorConfig) -> Self {
        info!(
            min = config.min_reflectors,
            max = config.max_reflectors,
            "ReflectorPool created"
        );

        Self {
            reflectors: HashMap::new(),
            config,
        }
    }

    /// Get the pool configuration
    pub fn config(&self) -> &ReflectorConfig {
        &self.config
    }

    /// Register or update a reflector for a network.
    ///
    /// If the reflector already exists, its fields are updated.
    /// If the network has reached max_reflectors, the lowest-health
    /// reflector is evicted to make room (only if the new one is better).
    pub fn register_reflector(&mut self, network_id: &str, reflector: Reflector) {
        let entry = self
            .reflectors
            .entry(NetworkId::from_wire_str(network_id))
            .or_default();
        if entry.label.is_empty() {
            entry.label = network_id.to_string();
        }
        let network_pool = &mut entry.nodes;

        // If already registered, just update
        if network_pool.contains_key(&reflector.node_id) {
            debug!(
                network = %network_id,
                node = %reflector.node_id,
                "Updated existing reflector"
            );
            network_pool.insert(reflector.node_id.clone(), reflector);
            return;
        }

        // Check capacity
        if network_pool.len() >= self.config.max_reflectors {
            // Find the worst reflector
            let worst = network_pool
                .values()
                .min_by(|a, b| {
                    a.health_score
                        .partial_cmp(&b.health_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|r| (r.node_id.clone(), r.health_score));

            if let Some((worst_id, worst_score)) = worst {
                if reflector.health_score > worst_score {
                    debug!(
                        network = %network_id,
                        evicted = %worst_id,
                        new = %reflector.node_id,
                        "Evicted low-health reflector for better one"
                    );
                    network_pool.remove(&worst_id);
                } else {
                    debug!(
                        network = %network_id,
                        node = %reflector.node_id,
                        "Rejected reflector: pool full, not better than worst"
                    );
                    return;
                }
            }
        }

        info!(
            network = %network_id,
            node = %reflector.node_id,
            health = reflector.health_score,
            "Registered new reflector"
        );

        network_pool.insert(reflector.node_id.clone(), reflector);
    }

    /// Remove a reflector from a network
    ///
    /// Returns true if the reflector was found and removed.
    pub fn remove_reflector(&mut self, network_id: &str, node_id: &str) -> bool {
        if let Some(entry) = self
            .reflectors
            .get_mut(&NetworkId::from_wire_str(network_id))
        {
            let removed = entry.nodes.remove(node_id).is_some();
            if removed {
                debug!(
                    network = %network_id,
                    node = %node_id,
                    "Removed reflector"
                );
            }
            removed
        } else {
            false
        }
    }

    /// Get the best reflectors for a network, sorted by health score
    /// (highest first), limited to `count`.
    pub fn get_best_reflectors(&self, network_id: &str, count: usize) -> Vec<&Reflector> {
        let Some(entry) = self.reflectors.get(&NetworkId::from_wire_str(network_id)) else {
            return Vec::new();
        };

        let mut eligible: Vec<&Reflector> = entry
            .nodes
            .values()
            .filter(|r| r.health_score >= self.config.health_threshold)
            .collect();

        // Sort by health_score descending, then block_height descending
        eligible.sort_by(|a, b| {
            b.health_score
                .partial_cmp(&a.health_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.block_height.cmp(&a.block_height))
        });

        eligible.truncate(count);
        eligible
    }

    /// Check if a network has enough healthy reflectors
    pub fn is_healthy(&self, network_id: &str) -> bool {
        let healthy_count = self.healthy_count(network_id);
        healthy_count >= self.config.min_reflectors
    }

    /// Count reflectors above the health threshold for a network
    pub fn healthy_count(&self, network_id: &str) -> usize {
        let Some(entry) = self.reflectors.get(&NetworkId::from_wire_str(network_id)) else {
            return 0;
        };

        entry
            .nodes
            .values()
            .filter(|r| r.health_score >= self.config.health_threshold)
            .count()
    }

    /// Total reflector count for a network (regardless of health)
    pub fn total_count(&self, network_id: &str) -> usize {
        self.reflectors
            .get(&NetworkId::from_wire_str(network_id))
            .map_or(0, |entry| entry.nodes.len())
    }

    /// Update the health score for a specific reflector node.
    ///
    /// The node_id is searched across all networks.
    pub fn update_health(&mut self, node_id: &str, health_score: f64) {
        let clamped = health_score.clamp(0.0, 1.0);

        for entry in self.reflectors.values_mut() {
            if let Some(reflector) = entry.nodes.get_mut(node_id) {
                reflector.health_score = clamped;
            }
        }
    }

    /// Remove all reflectors that have not been seen since
    /// `now_ms - stale_timeout_ms`. `now_ms` is in milliseconds.
    ///
    /// Returns the number of reflectors pruned.
    pub fn prune_stale(&mut self, now_ms: u64) -> usize {
        let cutoff_secs = now_ms.saturating_sub(self.config.stale_timeout_ms) / 1000;
        let mut pruned = 0;

        for entry in self.reflectors.values_mut() {
            let before = entry.nodes.len();
            entry.nodes.retain(|_, r| r.last_seen >= cutoff_secs);
            let removed = before - entry.nodes.len();
            if removed > 0 {
                warn!(
                    network = %entry.label,
                    pruned = removed,
                    "Pruned stale reflectors"
                );
            }
            pruned += removed;
        }

        pruned
    }

    /// Update a reflector's health score based on a sync outcome.
    ///
    /// On `success`, the score is incremented by 0.05 (clamped to 1.0).
    /// On failure, it is decremented by 0.1 (clamped to 0.0).
    /// The reflector is looked up by `node_id` within the given `network_id`.
    pub fn update_reflector_health(&mut self, node_id: &str, network_id: &str, success: bool) {
        if let Some(entry) = self
            .reflectors
            .get_mut(&NetworkId::from_wire_str(network_id))
        {
            if let Some(reflector) = entry.nodes.get_mut(node_id) {
                if success {
                    reflector.health_score = (reflector.health_score + 0.05).min(1.0);
                } else {
                    reflector.health_score = (reflector.health_score - 0.1).max(0.0);
                }
                debug!(
                    network = %network_id,
                    node = %node_id,
                    success,
                    new_health = reflector.health_score,
                    "Updated reflector health from sync outcome"
                );
            }
        }
    }

    /// Remove reflectors not seen since `stale_timeout_secs` seconds ago.
    ///
    /// Uses real wall-clock time (seconds since UNIX epoch) for the
    /// comparison. Returns the number of reflectors pruned.
    pub fn prune_stale_by_timeout(&mut self, stale_timeout_secs: u64) -> usize {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let cutoff = now_secs.saturating_sub(stale_timeout_secs);
        let mut pruned = 0;

        for entry in self.reflectors.values_mut() {
            let before = entry.nodes.len();
            entry.nodes.retain(|_, r| r.last_seen >= cutoff);
            let removed = before - entry.nodes.len();
            if removed > 0 {
                warn!(
                    network = %entry.label,
                    pruned = removed,
                    timeout_secs = stale_timeout_secs,
                    "Pruned stale reflectors by timeout"
                );
            }
            pruned += removed;
        }

        pruned
    }

    /// Get all tracked network labels (the wire strings networks were
    /// registered under).
    pub fn tracked_networks(&self) -> Vec<&str> {
        self.reflectors
            .values()
            .map(|entry| entry.label.as_str())
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/reflector_pool.rs"]
mod tests;
