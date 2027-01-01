// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Network discovery methods for `NetworkManager`.
//!
//! Contains mDNS discovery and matrix-neighbour queries. Extracted from
//! `network/mod.rs`.

use anyhow::Result;
use tracing::{debug, info, warn};

use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::matrix::neighbors::{find_k_nearest, find_neighbors};
use crate::network::discovery;

use super::{NetworkManager, NetworkNode};

/// Discovery methods for `NetworkManager`.
impl NetworkManager {
    /// Start local-network discovery for the modes that use it.
    ///
    /// Configured peers are dialled by
    /// [`maintain_bootstrap_links`](Self::maintain_bootstrap_links).
    pub async fn start_discovery(&self) -> Result<()> {
        let mode = *self.privacy_mode.read().await;
        if mode == PrivacyMode::PRIVATE || mode == PrivacyMode::ANONYMOUS {
            debug!("{mode:?}: no local-network discovery");
            return Ok(());
        }
        self.start_mdns_discovery().await
    }

    /// Find neighbors in the matrix topology within a given radius.
    pub async fn find_matrix_neighbors(&self, radius: f64) -> Vec<NetworkNode> {
        let nodes = self.nodes.read().await;
        let candidates: Vec<MatrixCoordinate> = nodes.values().map(|n| n.coordinate).collect();
        let neighbors = find_neighbors(&self.local_coordinate, &candidates, radius);

        nodes
            .values()
            .filter(|n| neighbors.contains(&n.coordinate))
            .cloned()
            .collect()
    }

    /// Find K nearest neighbors with their distances.
    pub async fn find_k_nearest_nodes(&self, k: usize) -> Vec<(NetworkNode, f64)> {
        let nodes = self.nodes.read().await;
        let candidates: Vec<MatrixCoordinate> = nodes.values().map(|n| n.coordinate).collect();
        let nearest = find_k_nearest(&self.local_coordinate, &candidates, k);

        nearest
            .into_iter()
            .filter_map(|(coord, dist)| {
                nodes
                    .values()
                    .find(|n| n.coordinate == coord)
                    .map(|n| (n.clone(), dist))
            })
            .collect()
    }

    /// Start mDNS discovery for local network.
    pub(super) async fn start_mdns_discovery(&self) -> Result<()> {
        let node_id = self.get_node_id();
        let stoq_port = self
            .transport
            .local_addr()
            .ok()
            .map(|a| a.port())
            .unwrap_or(9292);

        let mdns = discovery::MdnsDiscovery::new(node_id, self.local_coordinate, stoq_port);
        match mdns.start().await {
            Ok(()) => {
                info!("mDNS discovery started on _hypermesh._udp.local");
            }
            Err(e) => {
                warn!("mDNS discovery failed to start: {e}");
            }
        }
        Ok(())
    }
}
