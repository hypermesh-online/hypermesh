// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! STOQ Integration Layer for Matrix Foundation
//!
//! This module provides the integration between the Matrix Foundation and STOQ transport layer.
//! All matrix node communication goes through STOQ for secure, efficient transport.

use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;
use stoq::{Connection, StoqTransport};

mod messages;
pub use messages::{
    MatrixMessage, MatrixNodeAnnouncement, MatrixNodeInfo, NeighborDiscoveryRequest,
    NeighborDiscoveryResponse,
};

/// Service discovery tag for matrix nodes
const MATRIX_SERVICE_TAG: &str = "blockmatrix.node";

/// Protocol version for matrix communication
const MATRIX_PROTOCOL_VERSION: &str = "1.0.0";

/// STOQ-integrated Matrix communication manager
pub struct MatrixStoqIntegration {
    /// Local matrix coordinate
    local_coordinate: MatrixCoordinate,
    /// Local node ID
    node_id: String,
    /// STOQ transport instance
    transport: Arc<StoqTransport>,
    /// Privacy mode
    privacy_mode: PrivacyMode,
    /// Connected matrix nodes
    connected_nodes: Arc<RwLock<HashMap<String, MatrixNodeConnection>>>,
}

/// Connection to a matrix node
struct MatrixNodeConnection {
    coordinate: MatrixCoordinate,
    node_id: String,
    connection: Arc<Connection>,
    last_heartbeat: u64,
}

impl MatrixStoqIntegration {
    /// Create new Matrix-STOQ integration
    pub async fn new(
        local_coordinate: MatrixCoordinate,
        node_id: String,
        transport: Arc<StoqTransport>,
        privacy_mode: PrivacyMode,
    ) -> Result<Self> {
        info!(
            "Initializing Matrix-STOQ integration at ({},{},{}) with node_id: {}",
            local_coordinate.x, local_coordinate.y, local_coordinate.z, node_id
        );

        // Register with STOQ service discovery
        if let Err(e) =
            Self::register_service_discovery(&transport, &local_coordinate, &node_id).await
        {
            warn!("Failed to register with STOQ service discovery: {}", e);
        }

        Ok(Self {
            local_coordinate,
            node_id,
            transport,
            privacy_mode,
            connected_nodes: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    /// Register with STOQ service discovery
    async fn register_service_discovery(
        _transport: &Arc<StoqTransport>,
        coordinate: &MatrixCoordinate,
        node_id: &str,
    ) -> Result<()> {
        // Create service metadata
        let metadata = serde_json::json!({
            "service": MATRIX_SERVICE_TAG,
            "coordinate": {
                "x": coordinate.x,
                "y": coordinate.y,
                "z": coordinate.z,
            },
            "node_id": node_id,
            "protocol_version": MATRIX_PROTOCOL_VERSION,
        });

        debug!(
            "Registering matrix node with STOQ service discovery: {}",
            metadata
        );

        // TODO: Call STOQ service discovery registration when API is available
        // transport.register_service(MATRIX_SERVICE_TAG, metadata).await?;

        Ok(())
    }

    // ── Legacy unsigned-PoS handshake path REMOVED (F2) ────────────────────
    //
    // `connect_to_node`, `exchange_node_info`, `handle_incoming_connection`,
    // `generate_pos_token`, and `validate_peer_pos_token` implemented the old
    // `MatrixMessage::Announcement` handshake that exchanged a RAW, UNSIGNED
    // `StateProof` and accepted it after only a structural `.validate()` — no
    // signature, no signer↔identity binding. That is exactly the F2 Sybil
    // vector. These methods were never reachable from production: the real
    // handshake goes through `NetworkManager::exchange_node_info`, which uses
    // `stoq::initiate_handshake_on_stream` / `accept_handshake` (the bilateral
    // FALCON-signed path). `connect_to_node` / `handle_incoming_connection`
    // were the only writers of `connected_nodes`, so `broadcast_position` /
    // `discover_neighbors` iterate an always-empty map in production; they were
    // exercised only by `tests/matrix_stoq_integration.rs`. Path deleted.

    /// Broadcast matrix position to all connected nodes
    pub async fn broadcast_position(&self) -> Result<()> {
        let message = MatrixMessage::PositionBroadcast {
            coordinate: self.local_coordinate,
            node_id: self.node_id.clone(),
        };

        let data = serde_json::to_vec(&message)?;
        let nodes = self.connected_nodes.read().await;

        for (node_id, node_conn) in nodes.iter() {
            debug!("Broadcasting position to node {}", node_id);

            match node_conn.connection.open_stream().await {
                Ok(mut stream) => {
                    if let Err(e) = stream.send(&data).await {
                        warn!("Failed to broadcast position to {}: {}", node_id, e);
                    }
                }
                Err(e) => {
                    warn!("Failed to open stream to {}: {}", node_id, e);
                }
            }
        }

        Ok(())
    }

    /// Discover matrix neighbors via STOQ
    pub async fn discover_neighbors(
        &self,
        max_distance: f64,
        max_count: usize,
    ) -> Result<Vec<MatrixNodeInfo>> {
        let mut all_neighbors = Vec::new();

        // Query connected nodes for their neighbors
        let nodes = self.connected_nodes.read().await;

        for (node_id, node_conn) in nodes.iter() {
            debug!("Querying node {} for neighbors", node_id);

            let request = MatrixMessage::DiscoveryRequest(NeighborDiscoveryRequest {
                from_coordinate: self.local_coordinate,
                max_distance,
                max_neighbors: max_count,
            });

            let data = serde_json::to_vec(&request)?;

            match node_conn.connection.open_stream().await {
                Ok(mut stream) => {
                    if let Err(e) = stream.send(&data).await {
                        warn!("Failed to send discovery request to {}: {}", node_id, e);
                        continue;
                    }

                    match stream.receive().await {
                        Ok(response_data) => {
                            match serde_json::from_slice::<MatrixMessage>(&response_data) {
                                Ok(MatrixMessage::DiscoveryResponse(response)) => {
                                    all_neighbors.extend(response.neighbors);
                                }
                                Ok(_) => {
                                    warn!("Unexpected response from {}", node_id);
                                }
                                Err(e) => {
                                    warn!("Failed to parse response from {}: {}", node_id, e);
                                }
                            }
                        }
                        Err(e) => {
                            warn!("Failed to receive response from {}: {}", node_id, e);
                        }
                    }
                }
                Err(e) => {
                    warn!("Failed to open stream to {}: {}", node_id, e);
                }
            }
        }

        // Filter and deduplicate neighbors
        let mut unique_neighbors = HashMap::new();
        for neighbor in all_neighbors {
            if neighbor.distance <= max_distance {
                unique_neighbors
                    .entry(neighbor.node_id.clone())
                    .or_insert(neighbor);
            }
        }

        let mut result: Vec<_> = unique_neighbors.into_values().collect();
        result.sort_by(|a, b| {
            a.distance
                .partial_cmp(&b.distance)
                .expect("distance comparison should be valid")
        });
        result.truncate(max_count);

        Ok(result)
    }

    /// Send heartbeat to all connected nodes
    pub async fn send_heartbeat(&self) -> Result<()> {
        let message = MatrixMessage::Heartbeat {
            coordinate: self.local_coordinate,
            timestamp: Self::current_timestamp(),
        };

        let data = serde_json::to_vec(&message)?;
        let nodes = self.connected_nodes.read().await;

        for (node_id, node_conn) in nodes.iter() {
            match node_conn.connection.open_stream().await {
                Ok(mut stream) => {
                    if let Err(e) = stream.send(&data).await {
                        debug!("Failed to send heartbeat to {}: {}", node_id, e);
                    }
                }
                Err(e) => {
                    debug!("Failed to open stream for heartbeat to {}: {}", node_id, e);
                }
            }
        }

        Ok(())
    }

    /// Get all connected matrix nodes
    pub async fn get_connected_nodes(&self) -> Vec<MatrixNodeInfo> {
        let nodes = self.connected_nodes.read().await;

        nodes
            .values()
            .map(|node| MatrixNodeInfo {
                coordinate: node.coordinate,
                node_id: node.node_id.clone(),
                address: String::new(), // Address not stored in connection
                privacy_mode: format!("{:?}", self.privacy_mode),
                distance: self.local_coordinate.euclidean_distance(&node.coordinate),
            })
            .collect()
    }

    /// Clean up stale connections
    pub async fn cleanup_stale_connections(&self) -> Result<()> {
        let mut nodes = self.connected_nodes.write().await;
        let now = Self::current_timestamp();
        let stale_timeout = 60; // 60 seconds

        let stale_nodes: Vec<_> = nodes
            .iter()
            .filter(|(_, conn)| now - conn.last_heartbeat > stale_timeout)
            .map(|(id, _)| id.clone())
            .collect();

        for node_id in stale_nodes {
            info!("Removing stale connection to node {}", node_id);
            nodes.remove(&node_id);
        }

        Ok(())
    }

    /// Get the local IPv6 address that the STOQ transport is bound to.
    ///
    /// Returns the configured bind address. When the transport is bound
    /// to UNSPECIFIED (`::`) and a `public_ipv6` is configured, the
    /// public address is returned instead.
    pub fn get_local_addr(&self) -> Option<std::net::Ipv6Addr> {
        let bind = self.transport.bind_address();
        if bind.is_unspecified() {
            // Prefer the explicitly configured public address
            self.transport.public_ipv6().or(Some(bind))
        } else {
            Some(bind)
        }
    }

    /// Build a serialized reflector status announcement.
    ///
    /// The announcement advertises this node as a reflector for the
    /// given `network_scope` at the specified `block_height`. It is
    /// encoded as a JSON `MatrixMessage::ReflectorHeartbeat` and
    /// returned as raw bytes ready for STOQ transmission.
    pub fn announce_reflector_status(&self, network_scope: &str, block_height: u64) -> Vec<u8> {
        let msg = MatrixMessage::ReflectorHeartbeat {
            network_id: network_scope.to_string(),
            block_height,
            health_score: 1.0, // self-reported as healthy
        };

        serde_json::to_vec(&msg).unwrap_or_default()
    }

    /// Get current timestamp in seconds
    fn current_timestamp() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time should be after UNIX epoch")
            .as_secs()
    }
}

#[cfg(test)]
#[path = "tests/stoq_integration.rs"]
mod tests;
