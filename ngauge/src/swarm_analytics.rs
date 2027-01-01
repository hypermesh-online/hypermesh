// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Swarm analytics for shard popularity tracking, replication triggers,
//! dispersion intelligence, and cascade metrics (R12/R13).
//!
//! # Modules
//!
//! - [`ShardPopularity`] tracks per-shard request frequency and consumer distribution.
//! - [`ReplicationTrigger`] detects when replicas are insufficient for demand.
//! - [`DispersionAdvisor`] recommends optimal placement for new replicas.
//! - [`CascadeMetrics`] measures cascade propagation performance.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use hypermesh_lib::{ContentHash, MatrixPosition, NetworkId, NodeId, DEFAULT_NETWORK};

mod cascade;
mod dispersion;
mod trigger;
pub use cascade::{CascadeHop, CascadeStats, CascadeTracker};
pub use dispersion::DispersionAdvisor;
pub use trigger::{ReplicationConfig, ReplicationSignal, ReplicationTrigger};

// ---------------------------------------------------------------------------
// ReplicationRecommendation (windowed fetch-rate API)
// ---------------------------------------------------------------------------

/// Recommendation for a shard's replication based on windowed fetch rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplicationRecommendation {
    /// No action needed -- fetch rate is below the popularity threshold.
    None,
    /// Shard is popular -- recommend additional replicas.
    Replicate {
        shard_hash: [u8; 32],
        suggested_replicas: u32,
        /// Fetches within the current window.
        fetch_rate: u32,
    },
    /// Shard is extremely popular -- urgent replication needed.
    UrgentReplicate {
        shard_hash: [u8; 32],
        suggested_replicas: u32,
        /// Fetches within the current window.
        fetch_rate: u32,
    },
}

// ---------------------------------------------------------------------------
// ShardPopularity (Item 7.4)
// ---------------------------------------------------------------------------

/// Enough to see where a shard is wanted, however often it is asked for.
const MAX_POSITIONS: usize = 100;

/// Per-shard popularity data.
#[derive(Debug, Clone)]
pub struct ShardPopularity {
    /// Total request count for this shard.
    pub request_count: u64,
    /// Number of unique consumers that requested this shard.
    pub unique_consumers: usize,
    /// Unix microsecond timestamp of last access.
    pub last_access_us: u64,
    /// Where the latest requests for this shard came from, at most [`MAX_POSITIONS`].
    consumer_positions: Vec<MatrixPosition>,
}

impl ShardPopularity {
    fn new() -> Self {
        Self {
            request_count: 0,
            unique_consumers: 0,
            last_access_us: 0,
            consumer_positions: Vec::new(),
        }
    }
}

/// Swarm-level analytics for shard demand tracking.
///
/// Provides both cumulative request tracking (via [`record_request`]) and
/// time-windowed fetch-rate tracking (via [`record_fetch`]).  The windowed
/// API powers [`ReplicationRecommendation`] generation for R12 swarm scaling.
pub struct SwarmAnalytics {
    /// Per-shard popularity data (cumulative), keyed by `(network, shard)`.
    /// With a single default network, every key's network is [`DEFAULT_NETWORK`]
    /// and iteration is identical to the old flat `ContentHash`-keyed map.
    shard_data: HashMap<(NetworkId, ContentHash), ShardPopularity>,
    /// Per-shard set of unique consumer node IDs, keyed by `(network, shard)`.
    shard_consumers: HashMap<(NetworkId, ContentHash), HashSet<NodeId>>,
    /// Per-shard replica count (set externally by BlockMatrix), keyed by
    /// `(network, shard)`.
    replica_counts: HashMap<(NetworkId, ContentHash), u32>,

    // -- Windowed fetch-rate tracking --
    /// `(network, shard_hash)` -> list of fetch timestamps (windowed).
    fetch_history: HashMap<(NetworkId, [u8; 32]), Vec<Instant>>,
    /// Sliding window for counting fetches.
    window: Duration,
    /// If fetches in window exceed this, shard is "popular".
    popularity_threshold: u32,
    /// Maximum history entries per shard (prevent unbounded growth).
    max_history_per_shard: usize,
}

impl SwarmAnalytics {
    /// Create a new swarm analytics tracker.
    ///
    /// Uses default windowed-fetch settings (5 min window, threshold 10).
    pub fn new() -> Self {
        Self {
            shard_data: HashMap::new(),
            shard_consumers: HashMap::new(),
            replica_counts: HashMap::new(),
            fetch_history: HashMap::new(),
            window: Duration::from_secs(300),
            popularity_threshold: 10,
            max_history_per_shard: 1000,
        }
    }

    /// Create a swarm analytics tracker with explicit windowed-fetch settings.
    pub fn with_window(window: Duration, popularity_threshold: u32) -> Self {
        Self {
            shard_data: HashMap::new(),
            shard_consumers: HashMap::new(),
            replica_counts: HashMap::new(),
            fetch_history: HashMap::new(),
            window,
            popularity_threshold,
            max_history_per_shard: 1000,
        }
    }

    /// Record a request for a shard in [`DEFAULT_NETWORK`] (the default network).
    pub fn record_request(
        &mut self,
        shard_id: ContentHash,
        consumer_id: NodeId,
        consumer_pos: MatrixPosition,
        timestamp_us: u64,
    ) {
        self.record_request_in_network(
            DEFAULT_NETWORK,
            shard_id,
            consumer_id,
            consumer_pos,
            timestamp_us,
        );
    }

    /// Record a request for a shard within a specific network.
    pub fn record_request_in_network(
        &mut self,
        network_id: NetworkId,
        shard_id: ContentHash,
        consumer_id: NodeId,
        consumer_pos: MatrixPosition,
        timestamp_us: u64,
    ) {
        let at = (consumer_pos, timestamp_us);
        self.record_requests_in_network(network_id, shard_id, consumer_id, at, 1);
    }

    /// Record `requests` requests of one consumer for a shard, the last of them at `at`: its place
    /// and its time.
    pub fn record_requests_in_network(
        &mut self,
        network_id: NetworkId,
        shard_id: ContentHash,
        consumer_id: NodeId,
        at: (MatrixPosition, u64),
        requests: u64,
    ) {
        let entry = self
            .shard_data
            .entry((network_id, shard_id))
            .or_insert_with(ShardPopularity::new);
        entry.request_count += requests;
        entry.last_access_us = at.1;
        let positions = &mut entry.consumer_positions;
        let new = usize::try_from(requests).map_or(MAX_POSITIONS, |new| new.min(MAX_POSITIONS));
        positions.extend(std::iter::repeat_n(at.0, new));
        positions.drain(..positions.len().saturating_sub(MAX_POSITIONS));

        let consumers = self
            .shard_consumers
            .entry((network_id, shard_id))
            .or_default();
        consumers.insert(consumer_id);
        entry.unique_consumers = consumers.len();
    }

    /// Get popularity data for a shard in [`DEFAULT_NETWORK`].
    pub fn get_popularity(&self, shard_id: &ContentHash) -> Option<&ShardPopularity> {
        self.get_popularity_in_network(DEFAULT_NETWORK, shard_id)
    }

    /// Get popularity data for a shard within a specific network.
    pub fn get_popularity_in_network(
        &self,
        network_id: NetworkId,
        shard_id: &ContentHash,
    ) -> Option<&ShardPopularity> {
        self.shard_data.get(&(network_id, *shard_id))
    }

    /// Get all shards exceeding a request count threshold, sorted by popularity.
    ///
    /// Spans all networks (only [`DEFAULT_NETWORK`] is present, so
    /// the result is identical to the flat map).
    pub fn get_popular_shards(
        &self,
        min_request_count: u64,
    ) -> Vec<(ContentHash, &ShardPopularity)> {
        let mut popular: Vec<_> = self
            .shard_data
            .iter()
            .filter(|(_, pop)| pop.request_count >= min_request_count)
            .map(|((_network, hash), pop)| (*hash, pop))
            .collect();
        popular.sort_by_key(|item| std::cmp::Reverse(item.1.request_count));
        popular
    }

    /// Get the demand map for a shard in [`DEFAULT_NETWORK`] (consumer positions).
    pub fn get_demand_map(&self, shard_id: &ContentHash) -> Option<&[MatrixPosition]> {
        self.get_demand_map_in_network(DEFAULT_NETWORK, shard_id)
    }

    /// Get the demand map for a shard within a specific network.
    pub fn get_demand_map_in_network(
        &self,
        network_id: NetworkId,
        shard_id: &ContentHash,
    ) -> Option<&[MatrixPosition]> {
        self.shard_data
            .get(&(network_id, *shard_id))
            .map(|pop| pop.consumer_positions.as_slice())
    }

    /// Set the replica count for a shard in [`DEFAULT_NETWORK`].
    pub fn set_replica_count(&mut self, shard_id: ContentHash, count: u32) {
        self.set_replica_count_in_network(DEFAULT_NETWORK, shard_id, count);
    }

    /// Set the replica count for a shard within a specific network.
    pub fn set_replica_count_in_network(
        &mut self,
        network_id: NetworkId,
        shard_id: ContentHash,
        count: u32,
    ) {
        self.replica_counts.insert((network_id, shard_id), count);
    }

    /// Get the replica count for a shard in [`DEFAULT_NETWORK`].
    pub fn get_replica_count(&self, shard_id: &ContentHash) -> u32 {
        self.get_replica_count_in_network(DEFAULT_NETWORK, shard_id)
    }

    /// Get the replica count for a shard within a specific network.
    pub fn get_replica_count_in_network(
        &self,
        network_id: NetworkId,
        shard_id: &ContentHash,
    ) -> u32 {
        self.replica_counts
            .get(&(network_id, *shard_id))
            .copied()
            .unwrap_or(0)
    }

    // -- Windowed fetch-rate API (R12 swarm scaling) --

    /// Record a shard fetch event at a specific instant in [`DEFAULT_NETWORK`]
    /// (test-friendly).
    pub fn record_fetch_at(&mut self, shard_hash: [u8; 32], at: Instant) {
        self.record_fetch_at_in_network(DEFAULT_NETWORK, shard_hash, at);
    }

    /// Record a shard fetch event at a specific instant within a network.
    pub fn record_fetch_at_in_network(
        &mut self,
        network_id: NetworkId,
        shard_hash: [u8; 32],
        at: Instant,
    ) {
        let history = self
            .fetch_history
            .entry((network_id, shard_hash))
            .or_default();
        history.push(at);

        // Trim entries outside the window.
        let cutoff = at.checked_sub(self.window).unwrap_or(at);
        history.retain(|t| *t >= cutoff);

        // Cap at max_history_per_shard (drop oldest).
        while history.len() > self.max_history_per_shard {
            history.remove(0);
        }
    }

    /// Record a shard fetch event at the current time in [`DEFAULT_NETWORK`].
    pub fn record_fetch(&mut self, shard_hash: [u8; 32]) {
        self.record_fetch_at(shard_hash, Instant::now());
    }

    /// Record a shard fetch event at the current time within a network.
    pub fn record_fetch_in_network(&mut self, network_id: NetworkId, shard_hash: [u8; 32]) {
        self.record_fetch_at_in_network(network_id, shard_hash, Instant::now());
    }

    /// Count of fetches for a shard within the current window ([`DEFAULT_NETWORK`]).
    pub fn get_fetch_rate(&self, shard_hash: &[u8; 32]) -> u32 {
        let now = Instant::now();
        self.get_fetch_rate_at(shard_hash, now)
    }

    /// Count of fetches within the window relative to a given instant
    /// ([`DEFAULT_NETWORK`]).
    fn get_fetch_rate_at(&self, shard_hash: &[u8; 32], now: Instant) -> u32 {
        self.get_fetch_rate_at_in_network(DEFAULT_NETWORK, shard_hash, now)
    }

    /// Count of fetches within the window for a `(network, shard)` at an instant.
    fn get_fetch_rate_at_in_network(
        &self,
        network_id: NetworkId,
        shard_hash: &[u8; 32],
        now: Instant,
    ) -> u32 {
        let history = match self.fetch_history.get(&(network_id, *shard_hash)) {
            Some(h) => h,
            None => return 0,
        };
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        history.iter().filter(|t| **t >= cutoff).count() as u32
    }

    /// Produce a replication recommendation for a single shard.
    ///
    /// - Below `popularity_threshold` -> `None`
    /// - 1x-3x threshold -> `Replicate`
    /// - >3x threshold -> `UrgentReplicate`
    ///
    /// `suggested_replicas` = `fetch_rate / popularity_threshold`, capped at 10.
    pub fn get_recommendation(&self, shard_hash: &[u8; 32]) -> ReplicationRecommendation {
        self.get_recommendation_at(shard_hash, Instant::now())
    }

    /// Recommendation relative to a given instant ([`DEFAULT_NETWORK`],
    /// test-friendly).
    fn get_recommendation_at(
        &self,
        shard_hash: &[u8; 32],
        now: Instant,
    ) -> ReplicationRecommendation {
        self.get_recommendation_at_in_network(DEFAULT_NETWORK, shard_hash, now)
    }

    /// Recommendation for a `(network, shard)` relative to a given instant.
    fn get_recommendation_at_in_network(
        &self,
        network_id: NetworkId,
        shard_hash: &[u8; 32],
        now: Instant,
    ) -> ReplicationRecommendation {
        let rate = self.get_fetch_rate_at_in_network(network_id, shard_hash, now);
        if self.popularity_threshold == 0 || rate < self.popularity_threshold {
            return ReplicationRecommendation::None;
        }
        let suggested = (rate / self.popularity_threshold).min(10);
        if rate > self.popularity_threshold.saturating_mul(3) {
            ReplicationRecommendation::UrgentReplicate {
                shard_hash: *shard_hash,
                suggested_replicas: suggested,
                fetch_rate: rate,
            }
        } else {
            ReplicationRecommendation::Replicate {
                shard_hash: *shard_hash,
                suggested_replicas: suggested,
                fetch_rate: rate,
            }
        }
    }

    /// Return recommendations for ALL shards above the popularity threshold,
    /// sorted by fetch_rate descending.
    pub fn get_popular_shard_recommendations(&self) -> Vec<ReplicationRecommendation> {
        let now = Instant::now();
        let mut recs: Vec<ReplicationRecommendation> = self
            .fetch_history
            .keys()
            .filter_map(|(network, hash)| {
                let rec = self.get_recommendation_at_in_network(*network, hash, now);
                if rec == ReplicationRecommendation::None {
                    None
                } else {
                    Some(rec)
                }
            })
            .collect();
        recs.sort_by(|a, b| {
            let rate_a = match a {
                ReplicationRecommendation::Replicate { fetch_rate, .. }
                | ReplicationRecommendation::UrgentReplicate { fetch_rate, .. } => *fetch_rate,
                ReplicationRecommendation::None => 0,
            };
            let rate_b = match b {
                ReplicationRecommendation::Replicate { fetch_rate, .. }
                | ReplicationRecommendation::UrgentReplicate { fetch_rate, .. } => *fetch_rate,
                ReplicationRecommendation::None => 0,
            };
            rate_b.cmp(&rate_a)
        });
        recs
    }

    /// Remove shards with zero fetches in the current window (GC for cold shards).
    pub fn cleanup_cold_shards(&mut self) {
        let now = Instant::now();
        let window = self.window;
        self.fetch_history.retain(|_, history| {
            let cutoff = now.checked_sub(window).unwrap_or(now);
            history.retain(|t| *t >= cutoff);
            !history.is_empty()
        });
    }

    /// Number of shards currently tracked in the windowed fetch history.
    pub fn tracked_shard_count(&self) -> usize {
        self.fetch_history.len()
    }

    /// Total fetch events across all shards currently within the window.
    pub fn total_fetches_in_window(&self) -> usize {
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        self.fetch_history
            .values()
            .flat_map(|h| h.iter())
            .filter(|t| **t >= cutoff)
            .count()
    }
}

impl Default for SwarmAnalytics {
    fn default() -> Self {
        Self::new()
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/swarm_analytics.rs"]
mod tests;
