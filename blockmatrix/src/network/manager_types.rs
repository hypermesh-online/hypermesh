// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Network manager data types and small connection/query methods.

use super::swarm_provider;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::blockchain::propagation::BlockPropagator;
use crate::blockchain::sync_manager::SyncManager;
use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::gossip::GossipProtocol;
use crate::network::hash_bucket::SpatialBucketAssigner;
use crate::network::peer_auth::AuthenticatedPeers;
use crate::network::reflector_pool::ReflectorPool;
use crate::network::shard_store::ShardStore;
use crate::network::stoq_integration::{MatrixNodeInfo, MatrixStoqIntegration};
use anyhow::{anyhow, Result};
use hypermesh_lib::BlockchainScope;
use hypermesh_lib::Why;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

/// Node network information
#[derive(Clone)]
pub struct NetworkNode {
    /// Matrix coordinate
    pub coordinate: MatrixCoordinate,
    /// Network address
    pub address: SocketAddr,
    /// Node ID (hash of genesis block)
    pub node_id: String,
    /// Privacy mode
    pub privacy_mode: PrivacyMode,
    /// STOQ connection (not Debug-able)
    pub connection: Option<Arc<stoq::Connection>>,
    /// What the peer said of its load last.
    pub load: Option<super::load::HeardLoad>,
}

// Custom Debug implementation that skips connection
impl std::fmt::Debug for NetworkNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkNode")
            .field("coordinate", &self.coordinate)
            .field("address", &self.address)
            .field("node_id", &self.node_id)
            .field("privacy_mode", &self.privacy_mode)
            .field("connection", &self.connection.is_some())
            .finish()
    }
}

pub use super::peer_auth::demand::{DemandEntry, SwarmDemandTracker};

/// Shared context for peer message processing.
///
/// Passed to the per-connection message loop so that incoming blocks,
/// shards, and sync messages can reach the appropriate subsystems.
pub struct PeerContext {
    /// The node's BlockMatrix storage container (for indexing received blocks and entries).
    pub blockchain: Arc<NodeBlockchain>,
    /// Where the asset chains received from peers are kept.
    pub received_files: super::received_files::ReceivedChainFiles,
    /// Shard store (for shard send/fetch operations).
    pub shard_store: Arc<ShardStore>,
    /// Room for the shards on their way to peers.
    pub outgoing: super::in_hand::InHand,
    /// Room for larger messages on their way here: for those up to 1 MiB, and for the largest.
    pub incoming: [super::in_hand::InHand; 2],
    /// A reflector gets its peers each other's shards.
    pub passing_on: Option<super::passing_on::PassingOn>,
    /// Sync manager for chain synchronization state.
    pub sync_manager: Arc<tokio::sync::Mutex<SyncManager>>,
    /// Reflector pool for tracking block-serving peers.
    pub reflector_pool: Arc<tokio::sync::Mutex<ReflectorPool>>,
    /// Block propagator for re-propagating received blocks.
    pub block_propagator: Arc<tokio::sync::Mutex<BlockPropagator>>,
    /// Our matrix coordinate.
    pub our_coordinate: MatrixCoordinate,
    /// Our node ID.
    pub node_id: String,
    /// Shared network ID for multi-node sync (nodes with the same ID sync blocks).
    pub network_id: String,
    /// Blockchain scope determining block handling behavior.
    pub blockchain_scope: BlockchainScope,
    /// Spatial bucket assigner for Public mode (Network scope + Public transport).
    /// When `Some`, blocks are filtered by shard-placement proximity.
    pub spatial_bucket_assigner: Option<Arc<RwLock<SpatialBucketAssigner>>>,
    /// Session-owned routing hints, independent of authentication/resource grants.
    pub connected_routes: super::connected_peer_routes::ConnectedPeerRoutes,
    /// Shared source metadata, guarded before routes during lifecycle changes.
    pub connected_nodes: super::connected_peer_routes::NetworkNodes,
    /// Authenticated peers map — only peers in this map can send us data.
    pub authenticated_peers: AuthenticatedPeers,
    /// Gossip protocol instance for mesh coordination.
    pub gossip_protocol: Option<Arc<GossipProtocol>>,
    /// Swarm demand tracker for recording shard fetch requests.
    /// Fed into ngauge SwarmAnalytics when the `intelligence` feature is enabled.
    pub swarm_demand_tracker: Arc<SwarmDemandTracker>,
    /// Shard location index for consumer-becomes-provider (R12).
    /// Tracks which peers provide which shards, populated from TAG_SHARD_ANNOUNCE.
    pub shard_location_index: Option<Arc<swarm_provider::ShardLocationIndex>>,
    /// Inbox for received share invitations (P2P file sharing).
    pub inbox_store: Option<Arc<crate::sharing::inbox::InboxStore>>,
    /// Answers peers that ask for the key of an asset shared with them.
    pub key_desk: Arc<crate::sharing::key_desk::KeyDesk>,
    /// Answers peers that ask for certificates for our assets.
    pub certificates: Option<Arc<crate::certificates::CertificateDesk>>,
    /// Hears what peers say about payments between them and this node.
    pub payments: Option<Arc<crate::payments::PaymentDesk>>,
    /// Store for received direct messages (P2P encrypted messaging).
    pub message_store: Option<Arc<crate::messaging::store::MessageStore>>,
    /// Phase G.2 — cross-network transfer coordinator.
    ///
    /// When `Some`, incoming `TAG_TRANSFER_REGISTER_REQ` messages are
    /// routed to [`TransferCoordinator::handle_register_request`] and
    /// the resulting `TAG_TRANSFER_REGISTER_ACK` is written back over
    /// the same stream. Incoming acks are delivered to awaiting
    /// `initiate` futures via `deliver_register_ack`.
    ///
    /// Alpha-default inert: when `None`, handlers fall back to the
    /// G.1 log-only behaviour and drop the messages.
    pub transfer_coordinator: Option<Arc<crate::gateway::TransferCoordinator>>,
    /// P5 unification — optional eBPF orchestrator for mirroring peer
    /// authentication into the kernel fast-path maps.
    ///
    /// When `Some`, a successful bilateral PoS handshake ALSO writes the
    /// peer's IPv6 source into the kernel `pos_header_map` (validated=1)
    /// and `policy_map` (requires_pos=1) via
    /// [`hypermesh_ebpf::HyperMeshEbpf::set_peer_pos_validated`], so the
    /// kernel gate keys on the SAME source P1's userspace gate authorized.
    /// When `None` (or when the XDP program is not attached), the node runs
    /// in the userspace-only tier unchanged — graceful degradation.
    pub ebpf: Option<Arc<hypermesh_ebpf::HyperMeshEbpf>>,
}

/// Network manager for multi-node communication
pub struct NetworkManager {
    /// Local node coordinate
    pub(crate) local_coordinate: MatrixCoordinate,
    /// Local STOQ transport
    pub(crate) transport: Arc<stoq::StoqTransport>,
    /// Known nodes in the network
    pub(crate) nodes: Arc<RwLock<HashMap<String, NetworkNode>>>,
    pub(crate) connected_routes: super::connected_peer_routes::ConnectedPeerRoutes,
    /// Bootstrap nodes
    pub(crate) bootstrap_nodes: Vec<super::BootstrapPeer>,
    /// Current privacy mode
    pub(crate) privacy_mode: Arc<RwLock<PrivacyMode>>,
    /// Matrix-STOQ integration layer
    pub(crate) stoq_integration: Option<Arc<MatrixStoqIntegration>>,
    /// FALCON-1024 node signer (from TrustChain via lib trait)
    pub(crate) signer: Arc<dyn hypermesh_lib::NodeSigner>,
    /// State proof provider (BlockMatrix implementation)
    pub(crate) proof_provider: Arc<dyn hypermesh_lib::StateProofProvider>,
    /// Authenticated peers map shared with PeerContext.
    pub(crate) authenticated_peers: AuthenticatedPeers,
    /// Network ID for multi-node sync (sent in handshake metadata).
    pub(crate) network_id: String,
    /// Our Kyber key, sent in handshake metadata.
    pub(crate) encryption_key: Option<super::SignedEncryptionKey>,
    /// Peers the user disconnected from.
    pub(crate) dropped: super::DroppedPeers,
    /// Peers the user connected to.
    pub(super) called: super::CalledPeers,
    pub(crate) known_keys: super::KnownKeys,
    /// The addresses that are kept linked, one task each, and the node expected there.
    pub(super) kept_links: std::sync::Mutex<HashMap<SocketAddr, Option<String>>>,
    /// What this node measured of itself last.
    pub(super) measured: std::sync::Mutex<Option<super::load::Measured>>,
    /// What the linked peers know of this node's assets.
    pub(super) told: super::told::Told,
    /// What a dialled peer's messages are handled with.
    pub(super) peer_ctx: std::sync::OnceLock<Arc<PeerContext>>,
}

impl NetworkNode {
    /// Send `[tag] ++ payload` to this peer over its registered connection.
    pub async fn send_tagged(&self, tag: u8, payload: &[u8]) -> Result<()> {
        let connection = self
            .connection
            .as_ref()
            .ok_or_else(|| anyhow!("no live connection for peer {}", self.node_id))?;
        send_tagged(connection, tag, payload).await.map(drop)
    }
}

/// Frame `[tag] ++ payload` on a new stream, as `run_peer_message_loop` reads it.
pub(super) async fn send_tagged(
    connection: &stoq::Connection,
    tag: u8,
    payload: &[u8],
) -> Result<stoq::Stream> {
    let (size, most) = (
        1 + payload.len(),
        super::message_handlers::largest_message(tag),
    );
    if size > most {
        return Err(anyhow!("a message of {size} bytes; {most} are the most"));
    }
    let mut framed = Vec::with_capacity(size);
    framed.push(tag);
    framed.extend_from_slice(payload);
    let mut stream = connection.open_stream().await?;
    stream.send(&framed).await?;
    Ok(stream)
}

impl NetworkManager {
    /// Get all connected nodes
    pub async fn get_connected_nodes(&self) -> Vec<NetworkNode> {
        self.nodes.read().await.values().cloned().collect()
    }

    /// The peers with a live connection on this node's own network.
    pub async fn linked_peers(&self) -> Vec<(NetworkNode, Arc<stoq::Connection>)> {
        let mut linked = Vec::new();
        for node in self.get_connected_nodes().await {
            let connection = node.connection.clone().filter(|c| c.is_active());
            let Some(connection) = connection else {
                continue;
            };
            let peers = &self.authenticated_peers;
            if super::peer_auth::is_same_network(peers, &node.node_id, &self.network_id).await {
                linked.push((node, connection));
            }
        }
        linked
    }

    /// Send `[tag] ++ payload` to a connected peer and wait for its
    /// [`Receipt`](super::receipt::Receipt).
    ///
    /// Succeeds only when the peer says it accepted the message. It does not
    /// dial: the peer must be connected already.
    pub async fn deliver_to_peer(&self, node_id: &str, tag: u8, payload: &[u8]) -> Result<()> {
        let mut stream = self.send_to_peer(node_id, tag, payload).await?;
        super::receipt::Receipt::read(&mut stream).await?.accepted()
    }

    /// Send `[tag] ++ payload` to a connected peer. Its answer, if the tag has
    /// one, comes on the returned stream.
    pub(super) async fn send_to_peer(
        &self,
        node_id: &str,
        tag: u8,
        payload: &[u8],
    ) -> Result<stoq::Stream> {
        let connection = {
            let nodes = self.nodes.read().await;
            let node = nodes.get(node_id).ok_or_else(|| {
                Why::NotReachable.says(format!("peer {node_id} is not connected"))
            })?;
            node.connection
                .clone()
                .filter(|connection| connection.is_active())
                .ok_or_else(|| {
                    Why::NotReachable.says(format!("no live connection for peer {node_id}"))
                })?
        };
        send_tagged(&connection, tag, payload)
            .await
            .map_err(|e| anyhow!("failed to send to peer {node_id}: {e}"))
    }

    /// The Kyber-1024 key a connected peer proved to be its own.
    pub async fn peer_encryption_key(&self, node_id: &str) -> Option<Vec<u8>> {
        let peers = self.authenticated_peers.read().await;
        peers.get(node_id)?.kyber_pubkey.clone()
    }

    /// Returns the matrix coordinates of all currently connected peers.
    /// Used by BlockPropagator to determine propagation targets.
    pub async fn get_connected_coordinates(&self) -> Vec<MatrixCoordinate> {
        super::connected_peer_routes::refresh_routes(&self.nodes, &self.connected_routes).await;
        super::connected_peer_routes::coordinate_snapshot(&self.connected_routes).await
    }

    pub fn connected_routes(&self) -> super::connected_peer_routes::ConnectedPeerRoutes {
        self.connected_routes.clone()
    }

    pub fn connected_nodes(&self) -> super::connected_peer_routes::NetworkNodes {
        self.nodes.clone()
    }

    /// Returns a map of coordinate string -> (node_id, socket_addr) for all connected peers.
    /// Used by StoqBlockTransportAdapter for block propagation routing.
    pub async fn get_node_address_map(&self) -> HashMap<String, (String, SocketAddr)> {
        self.nodes
            .read()
            .await
            .values()
            .map(|n| {
                let key = format!("{},{},{}", n.coordinate.x, n.coordinate.y, n.coordinate.z);
                (key, (n.node_id.clone(), n.address))
            })
            .collect()
    }

    /// Get node count
    pub async fn get_node_count(&self) -> usize {
        self.nodes.read().await.len()
    }

    /// Update privacy mode
    pub async fn set_privacy_mode(&self, mode: PrivacyMode) -> Result<()> {
        *self.privacy_mode.write().await = mode;

        // Restart discovery with new mode
        self.start_discovery().await?;

        Ok(())
    }

    /// Get the shared authenticated peers map.
    ///
    /// Callers constructing a [`PeerContext`] should clone this to ensure
    /// the peer context and network manager share the same map.
    pub fn authenticated_peers(&self) -> AuthenticatedPeers {
        self.authenticated_peers.clone()
    }

    /// An anonymous node tells its peers nothing about itself or what it holds.
    pub async fn is_anonymous(&self) -> bool {
        *self.privacy_mode.read().await == PrivacyMode::ANONYMOUS
    }

    /// Get local node ID
    pub(crate) fn get_node_id(&self) -> String {
        self.signer.node_id().to_string()
    }

    /// Broadcast matrix position to connected nodes via STOQ
    pub async fn broadcast_matrix_position(&self) -> Result<()> {
        if let Some(ref stoq_integration) = self.stoq_integration {
            stoq_integration.broadcast_position().await?;
        }
        Ok(())
    }

    /// Connect to peers belonging to a specific domain network.
    ///
    /// Attempts to connect to each address in `peers`, logging successes and
    /// failures. Returns the list of successfully connected node IDs.
    pub async fn connect_to_domain_network(
        &self,
        domain_name: &str,
        peers: Vec<std::net::SocketAddr>,
    ) -> Result<Vec<String>> {
        info!(
            "Connecting to domain network '{}' via {} peer(s)",
            domain_name,
            peers.len()
        );
        let mut connected_ids = Vec::new();
        for addr in peers {
            match self.connect_to_peer(addr, None).await {
                Ok(node_id) => {
                    info!("Connected to domain '{}' peer: {}", domain_name, node_id);
                    connected_ids.push(node_id);
                }
                Err(e) => {
                    warn!(
                        "Failed to connect to domain '{}' peer {}: {}",
                        domain_name, addr, e
                    );
                }
            }
        }
        Ok(connected_ids)
    }

    /// Discover neighbors using STOQ integration
    pub async fn discover_matrix_neighbors_stoq(
        &self,
        max_distance: f64,
        max_count: usize,
    ) -> Result<Vec<MatrixNodeInfo>> {
        if let Some(ref stoq_integration) = self.stoq_integration {
            stoq_integration
                .discover_neighbors(max_distance, max_count)
                .await
        } else {
            Ok(Vec::new())
        }
    }
}
