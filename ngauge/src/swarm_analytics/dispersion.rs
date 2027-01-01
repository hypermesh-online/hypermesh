// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Where the next copy of a shard should go.

use hypermesh_lib::{ContentHash, MatrixPosition, NetworkId, DEFAULT_NETWORK};
use std::collections::HashMap;

use super::SwarmAnalytics;

// ---------------------------------------------------------------------------
// DispersionAdvisor (Item 7.6)
// ---------------------------------------------------------------------------

/// Recommends optimal placement for new shard replicas based on
/// consumer demand distribution in the matrix.
pub struct DispersionAdvisor {
    /// Existing replica positions to avoid clustering, keyed by `(network, shard)`.
    existing_replicas: HashMap<(NetworkId, ContentHash), Vec<MatrixPosition>>,
}

impl DispersionAdvisor {
    /// Create a new dispersion advisor.
    pub fn new() -> Self {
        Self {
            existing_replicas: HashMap::new(),
        }
    }

    /// Register an existing replica position for a shard in [`DEFAULT_NETWORK`].
    pub fn register_replica(&mut self, shard_id: ContentHash, position: MatrixPosition) {
        self.register_replica_in_network(DEFAULT_NETWORK, shard_id, position);
    }

    /// Register an existing replica position within a network.
    pub fn register_replica_in_network(
        &mut self,
        network_id: NetworkId,
        shard_id: ContentHash,
        position: MatrixPosition,
    ) {
        self.existing_replicas
            .entry((network_id, shard_id))
            .or_default()
            .push(position);
    }

    /// Recommend placement positions for new replicas of a shard in
    /// [`DEFAULT_NETWORK`].
    ///
    /// Uses geographic clustering of consumers to find optimal positions,
    /// then filters out positions too close to existing replicas.
    pub fn recommend_placement(
        &self,
        shard_id: &ContentHash,
        analytics: &SwarmAnalytics,
        count: usize,
    ) -> Vec<MatrixPosition> {
        self.recommend_placement_in_network(DEFAULT_NETWORK, shard_id, analytics, count)
    }

    /// Recommend placement positions for new replicas of a shard within a
    /// specific network.
    pub fn recommend_placement_in_network(
        &self,
        network_id: NetworkId,
        shard_id: &ContentHash,
        analytics: &SwarmAnalytics,
        count: usize,
    ) -> Vec<MatrixPosition> {
        let demand_map = match analytics.get_demand_map_in_network(network_id, shard_id) {
            Some(positions) if !positions.is_empty() => positions,
            _ => return Vec::new(),
        };

        let existing = self.existing_replicas.get(&(network_id, *shard_id));

        // Compute demand centroid clusters using simple grid-based clustering.
        let clusters = cluster_positions(demand_map, count.max(1));

        // Filter out cluster centroids that are too close to existing replicas.
        let min_distance = 2.0; // Minimum matrix distance between replicas.
        let mut recommended: Vec<MatrixPosition> = Vec::new();

        for centroid in clusters {
            let too_close = existing
                .map(|existing_pos| {
                    existing_pos
                        .iter()
                        .any(|ep| matrix_distance(&centroid, ep) < min_distance)
                })
                .unwrap_or(false);

            if !too_close {
                recommended.push(centroid);
            }
            if recommended.len() >= count {
                break;
            }
        }

        recommended
    }
}

impl Default for DispersionAdvisor {
    fn default() -> Self {
        Self::new()
    }
}

/// Euclidean distance between two matrix positions.
pub(super) fn matrix_distance(a: &MatrixPosition, b: &MatrixPosition) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Simple k-means-style clustering of matrix positions.
///
/// Returns up to `k` centroid positions.
pub(super) fn cluster_positions(positions: &[MatrixPosition], k: usize) -> Vec<MatrixPosition> {
    if positions.is_empty() {
        return Vec::new();
    }
    if positions.len() <= k {
        return positions.to_vec();
    }

    // Initialize centroids by evenly sampling from positions.
    let step = positions.len() / k;
    let mut centroids: Vec<MatrixPosition> = (0..k).map(|i| positions[i * step]).collect();

    // Run a few iterations of k-means.
    for _ in 0..10 {
        // Assign each position to nearest centroid.
        let mut groups: Vec<Vec<&MatrixPosition>> = vec![Vec::new(); k];
        for pos in positions {
            let nearest = centroids
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    matrix_distance(pos, a)
                        .partial_cmp(&matrix_distance(pos, b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            groups[nearest].push(pos);
        }

        // Recompute centroids.
        for (i, group) in groups.iter().enumerate() {
            if group.is_empty() {
                continue;
            }
            let count = group.len() as f64;
            let sx: f64 = group.iter().map(|p| p.x).sum();
            let sy: f64 = group.iter().map(|p| p.y).sum();
            let sz: f64 = group.iter().map(|p| p.z).sum();
            centroids[i] = MatrixPosition {
                x: sx / count,
                y: sy / count,
                z: sz / count,
            };
        }
    }

    centroids
}

#[cfg(test)]
#[path = "tests/dispersion.rs"]
mod tests;
