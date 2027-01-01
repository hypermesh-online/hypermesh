// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Network layer for multi-node communication
//!
//! This module provides the actual networking implementation for Block-MATRIX nodes
//! to discover and communicate with each other using STOQ transport.

#[cfg(test)]
#[path = "tests/accept_lifecycle.rs"]
mod accept_lifecycle_tests;
mod accept_loop;
mod manager_types;
pub use manager_types::{
    DemandEntry, NetworkManager, NetworkNode, PeerContext, SwarmDemandTracker,
};

pub mod asset_chain_wire;
mod asset_keys;
pub mod asset_presenter;
pub mod attestation_wire;
pub mod blockchain_integration;
mod called_peers;
pub(crate) mod certificates;
pub(crate) mod chain_question;
pub mod chunk;
pub mod cluster;
pub mod connected_peer_routes;
pub mod consumer_provider;
pub mod discovery;
mod dropped_peers;
mod known_keys;
pub use called_peers::CalledPeers;
pub use dropped_peers::DroppedPeers;
pub use known_keys::KnownKeys;
pub mod gossip;
pub mod hash_bucket;
pub mod in_hand;
pub mod keeping;
mod kept_shards;
pub mod lending;
pub mod load;
pub mod locality;
pub mod message_handlers;
pub mod passing_on;
mod payments;
mod peer_admission;
pub mod peer_auth;
mod peer_connection_setup;
mod peer_discovery;
mod peer_links;
pub use peer_links::BootstrapPeer;
mod peer_metadata;
pub use peer_metadata::SignedEncryptionKey;
pub mod placement;
pub(crate) mod receipt;
pub mod received_files;
pub mod reflector_pool;
/// Replication / placement background loops (H3 demand feed, H4/H5 propagation,
/// E.2 replication-poll). Extracted from the connect command (P8); gated on the
/// `intelligence` feature since the loops consume ngauge's analytics surface.
#[cfg(feature = "intelligence")]
pub mod replication_service;
pub mod shard_dedup;
pub mod shard_distribution;
mod shard_folder;
pub mod shard_locate;
pub(crate) mod shard_search;
pub mod shard_store;
pub mod shard_transport;
pub mod stoq_integration;
pub mod stoq_transfer_transport;
pub mod swarm_provider;
pub mod sync_dispatch;
pub mod told;
pub mod validation;

use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::stoq_integration::MatrixStoqIntegration;
use hypermesh_lib::{NetworkId, Why};
use peer_admission::{Admission, PeerRegistry, PeerSession};

/// On what terms a peer is dialled.
#[derive(Clone, Copy, Default)]
struct Dial<'a> {
    /// The only node to accept at the address.
    expected: Option<&'a str>,
    /// The user asked for this peer now, which ends an earlier disconnect.
    asked_for: bool,
}

/// Check whether an IPv6 address is valid for WAN (non-loopback) connections.
///
/// Returns `false` for loopback (`::1`). All other addresses are considered
/// valid WAN targets. Link-local addresses (`fe80::`) are valid but may not
/// route across subnets.
fn is_valid_wan_address(addr: &Ipv6Addr) -> bool {
    !addr.is_loopback()
}

impl NetworkManager {
    /// Create new network manager with FALCON-1024 identity for PoS signing.
    ///
    /// Accepts a [`NodeSigner`] (typically `FalconIdentity` from trustchain)
    /// and a [`StateProofProvider`] (typically `BlockMatrixProofProvider`).
    pub async fn new(
        local_coordinate: MatrixCoordinate,
        transport: Arc<stoq::StoqTransport>,
        privacy_mode: PrivacyMode,
        bootstrap_nodes: Vec<BootstrapPeer>,
        signer: Arc<dyn hypermesh_lib::NodeSigner>,
        proof_provider: Arc<dyn hypermesh_lib::StateProofProvider>,
        network_id: String,
    ) -> Result<Self> {
        info!(
            "Initializing network manager at ({},{},{}) in {:?} mode",
            local_coordinate.x, local_coordinate.y, local_coordinate.z, privacy_mode
        );

        // Create Matrix-STOQ integration layer
        let node_id = signer.node_id().to_string();
        let stoq_integration = MatrixStoqIntegration::new(
            local_coordinate,
            node_id.clone(),
            transport.clone(),
            privacy_mode,
        )
        .await
        .ok()
        .map(Arc::new);

        if stoq_integration.is_some() {
            info!("Matrix-STOQ integration layer initialized successfully");
        } else {
            warn!("Failed to initialize Matrix-STOQ integration layer");
        }

        Ok(Self {
            local_coordinate,
            transport,
            nodes: Arc::new(RwLock::new(HashMap::new())),
            connected_routes: connected_peer_routes::new_connected_routes(),
            bootstrap_nodes,
            privacy_mode: Arc::new(RwLock::new(privacy_mode)),
            stoq_integration,
            signer,
            proof_provider,
            authenticated_peers: peer_auth::new_authenticated_peers(),
            network_id,
            encryption_key: None,
            dropped: DroppedPeers::default(),
            called: CalledPeers::default(),
            known_keys: KnownKeys::default(),
            kept_links: std::sync::Mutex::default(),
            measured: std::sync::Mutex::default(),
            told: told::Told::default(),
            peer_ctx: std::sync::OnceLock::new(),
        })
    }

    /// Give peers the key they need to encrypt shares and messages to this node.
    pub fn with_encryption_key(mut self, key: SignedEncryptionKey) -> Self {
        self.encryption_key = Some(key);
        self
    }

    /// Neither dial nor let in the peers on this list.
    pub fn with_dropped_peers(mut self, dropped: DroppedPeers) -> Self {
        self.dropped = dropped;
        self
    }

    /// Call the peers on this list.
    pub fn with_called_peers(mut self, called: CalledPeers) -> Self {
        self.called = called;
        self
    }

    /// Refuse keys that their node has replaced since.
    pub fn with_known_keys(mut self, known_keys: KnownKeys) -> Self {
        self.known_keys = known_keys;
        self
    }

    fn registry(&self) -> PeerRegistry<'_> {
        PeerRegistry {
            nodes: &self.nodes,
            routes: &self.connected_routes,
            authenticated: &self.authenticated_peers,
            dropped: &self.dropped,
            known_keys: &self.known_keys,
        }
    }

    // Discovery methods (start_discovery, join_network, etc.) are in
    // peer_discovery.rs as a separate impl block.

    /// Gracefully shut down the network layer.
    ///
    /// Delegates to [`stoq::StoqTransport::shutdown`], which closes every active
    /// connection and the quinn endpoint. Closing the endpoint makes the
    /// `accept_connections` accept loop and every per-peer
    /// `run_peer_message_loop` return an error and break, dropping their
    /// `Arc<Connection>`s and the connection driver so the runtime can tear
    /// down promptly instead of parking on quinn's idle timeout.
    pub async fn shutdown(&self) {
        self.transport.shutdown().await;
    }

    /// Connect to a specific peer.
    ///
    /// When `peer_ctx` is `Some`, a persistent message loop is spawned for the
    /// peer after a successful handshake (mirroring what `accept_connections`
    /// does for incoming peers).
    pub async fn connect_to_peer(
        &self,
        addr: SocketAddr,
        peer_ctx: Option<Arc<PeerContext>>,
    ) -> Result<String> {
        self.dial(addr, peer_ctx, Dial::default()).await
    }

    async fn dial(
        &self,
        addr: SocketAddr,
        peer_ctx: Option<Arc<PeerContext>>,
        dial: Dial<'_>,
    ) -> Result<String> {
        info!("Connecting to peer at {}", addr);
        let endpoint = self.peer_endpoint(addr)?;
        let connection = self.transport.connect(&endpoint).await;
        let connection = connection.map_err(|e| Why::NotReachable.says(format!("{e:#}")))?;
        let our_network_id = peer_ctx
            .as_ref()
            .map(|c| c.network_id.as_str())
            .unwrap_or(self.network_id.as_str());
        let mut session = self
            .exchange_node_info(&connection, our_network_id, dial.expected)
            .await?;
        session.asked_for = dial.asked_for;
        let peer_node_id = session.node.node_id.clone();
        let peer_coord = session.node.coordinate;
        let registry = self.registry();
        let admission = registry.admit(self.signer.node_id(), &connection, session);
        if admission.await? == Admission::AlreadyLinked {
            return Ok(peer_node_id);
        }
        if let Some(ctx) = peer_ctx {
            tokio::spawn(run_peer_message_loop(
                connection,
                peer_node_id.clone(),
                peer_coord,
                ctx,
            ));
        }
        Ok(peer_node_id)
    }

    // mDNS and gossip methods are in peer_discovery.rs.

    // find_matrix_neighbors and find_k_nearest_nodes are in peer_discovery.rs.
}

// ── Peer message loop and handlers ─────────────────────────────────

/// First byte written on every new STOQ connection. A node lets in callers that
/// open with a handshake and refuses every other.
pub const CONN_TYPE_HANDSHAKE: u8 = 0x00;
pub const CONN_TYPE_PEER_MESSAGE: u8 = 0x01;

/// Largest message accepted from, or requested of, an authenticated peer.
///
/// It must hold one whole shard: Reed-Solomon parameters scale with the asset
/// (10+4 up to 100 MB), so a shard of an asset that size is about 10 MB.
pub const MAX_PEER_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

use message_handlers::run_peer_message_loop;
pub use message_handlers::{TAG_GOSSIP, TAG_METRICS};

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_network_manager_creation() {
        let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
        let config = stoq::TransportConfig {
            // Use OS-assigned port to avoid bind conflicts in tests
            port: 0,
            bind_address: std::net::Ipv6Addr::LOCALHOST,
            ..stoq::TransportConfig::default()
        };
        let transport = match stoq::StoqTransport::new(config).await {
            Ok(t) => Arc::new(t),
            Err(e) => {
                // In CI/sandboxed environments, socket binding may fail - skip gracefully
                eprintln!(
                    "Skipping test_network_manager_creation: STOQ transport init failed: {e}"
                );
                return;
            }
        };

        // Generate a test FALCON-1024 identity
        let test_identity = crate::identity::FalconIdentity::generate();
        let signer: Arc<dyn hypermesh_lib::NodeSigner> = Arc::new(test_identity);
        let proof_provider: Arc<dyn hypermesh_lib::StateProofProvider> =
            Arc::new(crate::proof_of_state::BlockMatrixProofProvider::new(
                signer.node_id().to_string(),
                signer.clone(),
            ));
        let manager = NetworkManager::new(
            coord,
            transport,
            PrivacyMode::PRIVATE,
            vec![],
            signer,
            proof_provider,
            "test-network".to_string(),
        )
        .await
        .expect("test: manager creation");

        assert_eq!(manager.get_node_count().await, 0);
    }

    #[tokio::test]
    async fn test_swarm_demand_tracker_records_fetches() {
        let tracker = SwarmDemandTracker::new();
        let hash = hypermesh_lib::ContentHash([0xCC; 32]);

        tracker.record_fetch(hash, "peer-a").await;
        tracker.record_fetch(hash, "peer-b").await;
        tracker.record_fetch(hash, "peer-a").await; // duplicate peer

        let entry = tracker.get(&hash).await.expect("test: entry exists");
        assert_eq!(entry.request_count, 3);
        assert_eq!(entry.requester_ids.len(), 2); // 2 unique peers
        assert!(entry.last_request_us > 0);
    }

    #[tokio::test]
    async fn test_swarm_demand_tracker_snapshot() {
        let tracker = SwarmDemandTracker::new();
        let h1 = hypermesh_lib::ContentHash([0xAA; 32]);
        let h2 = hypermesh_lib::ContentHash([0xBB; 32]);

        tracker.record_fetch(h1, "peer-1").await;
        tracker.record_fetch(h2, "peer-2").await;

        let snap = tracker.snapshot().await;
        assert_eq!(snap.len(), 2);
        assert!(snap.contains_key(&h1));
        assert!(snap.contains_key(&h2));
    }
}
