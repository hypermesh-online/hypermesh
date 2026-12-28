// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Shard Transport Layer
//!
//! Abstracts network I/O for sending and receiving shards between matrix nodes.
//! The `ShardTransport` trait enables testing with `MockShardTransport` while
//! `StoqShardTransport` provides the real STOQ-backed implementation.

use async_trait::async_trait;
use hypermesh_lib::{ContentHash, NodeId};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::connected_peer_routes::NetworkNodes;
use super::receipt::Receipt;
use super::shard_store::ShardStore;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::transport::error::TransportError;

mod answer;
mod mock;
use answer::build_enveloped_response;
pub use answer::parse_shard_response;
pub use mock::MockShardTransport;

/// Abstraction for shard-level network operations.
///
/// Implementations handle the actual byte transfer of shards between nodes.
/// The trait is object-safe and designed for both real STOQ connections and
/// in-memory testing mocks.
#[async_trait]
pub trait ShardTransport: Send + Sync {
    /// Send a shard to a target node.
    ///
    /// Success means that the target says it keeps the shard. If it says that it does not, the
    /// error is [`TransportError::Refused`].
    async fn send_shard(
        &self,
        target: &NodeId,
        shard_id: &ContentHash,
        data: &[u8],
    ) -> Result<(), TransportError>;

    /// Fetch a shard from a source node.
    ///
    /// Returns the raw shard bytes. The caller is responsible for verifying
    /// the content hash matches expectations.
    async fn fetch_shard(
        &self,
        source: &NodeId,
        shard_id: &ContentHash,
    ) -> Result<Vec<u8>, TransportError>;

    /// Check if a node is reachable.
    ///
    /// A lightweight probe -- implementations should avoid heavy handshakes.
    async fn is_reachable(&self, node: &NodeId) -> bool;
}

/// A node id as bytes. A text that is none, as tests use, stands for its hash.
pub fn peer_shard_id(node_id: &str) -> NodeId {
    let mut id = [0u8; 32];
    match hex::decode_to_slice(node_id, &mut id) {
        Ok(()) => NodeId::from_bytes(id),
        Err(_) => NodeId::from_bytes(*blake3::hash(node_id.as_bytes()).as_bytes()),
    }
}

/// STOQ-backed shard transport.
///
/// Routes shard send/fetch operations through the STOQ protocol layer.
///
/// A node uses [`with_peers`](Self::with_peers): shards travel only over the
/// connection a peer authenticated on, because the peer refuses them on any
/// other. Without a registry ([`new`](Self::new)) it keeps its own connection
/// pool and dials registered addresses on demand.
pub struct StoqShardTransport {
    /// STOQ transport instance for connection management
    transport: Arc<stoq::StoqTransport>,
    /// Cached connections keyed by node ID hex
    connections: Arc<RwLock<HashMap<String, Arc<stoq::Connection>>>>,
    /// Known node addresses for auto-dialing
    node_addresses: Arc<RwLock<HashMap<String, SocketAddr>>>,
    /// The network manager's live peers, when this node has a network.
    peers: Option<NetworkNodes>,
}

impl StoqShardTransport {
    /// Create a new STOQ shard transport.
    pub fn new(transport: Arc<stoq::StoqTransport>) -> Self {
        Self {
            transport,
            connections: Arc::new(RwLock::new(HashMap::new())),
            node_addresses: Arc::new(RwLock::new(HashMap::new())),
            peers: None,
        }
    }

    /// Create a transport over the network manager's peer registry
    /// ([`NetworkManager::connected_nodes`](crate::network::NetworkManager::connected_nodes)).
    pub fn with_peers(transport: Arc<stoq::StoqTransport>, peers: NetworkNodes) -> Self {
        Self {
            peers: Some(peers),
            ..Self::new(transport)
        }
    }

    /// The live connection of a linked peer.
    async fn linked_connection(
        peers: &NetworkNodes,
        node_id: &NodeId,
    ) -> Result<Arc<stoq::Connection>, TransportError> {
        let peers = peers.read().await;
        let linked = peers.values().find_map(|node| {
            let connection = node.connection.as_ref().filter(|c| c.is_active())?;
            (peer_shard_id(&node.node_id) == *node_id).then(|| connection.clone())
        });
        linked.ok_or_else(|| {
            TransportError::NoConnection(format!("node {} is not linked", node_id.to_hex()))
        })
    }

    /// Register an existing connection for a node.
    pub async fn register_connection(&self, node_id: &NodeId, connection: Arc<stoq::Connection>) {
        self.connections
            .write()
            .await
            .insert(node_id.to_hex(), connection);
    }

    /// Register a node's network address for auto-dialing.
    pub async fn register_node_address(&self, node_id: &NodeId, addr: SocketAddr) {
        self.node_addresses
            .write()
            .await
            .insert(node_id.to_hex(), addr);
    }

    /// Get an existing connection or auto-dial the node if we know its address.
    async fn get_or_connect(
        &self,
        node_id: &NodeId,
    ) -> Result<Arc<stoq::Connection>, TransportError> {
        if let Some(peers) = &self.peers {
            return Self::linked_connection(peers, node_id).await;
        }
        let hex = node_id.to_hex();

        // Try cached connection first
        {
            let conns = self.connections.read().await;
            if let Some(conn) = conns.get(&hex) {
                if conn.is_active() {
                    return Ok(conn.clone());
                }
            }
        }

        // Try auto-dial if we know the address
        let addr = {
            let addrs = self.node_addresses.read().await;
            addrs.get(&hex).copied()
        };

        let addr = addr.ok_or_else(|| {
            TransportError::NoConnection(format!("no address registered for node {hex}"))
        })?;

        // Connect via STOQ (IPv6 only)
        let endpoint = stoq::Endpoint::new(
            match addr {
                SocketAddr::V6(v6) => *v6.ip(),
                _ => return Err(TransportError::Network("only IPv6 supported".into())),
            },
            addr.port(),
        );

        let connection = self
            .transport
            .connect(&endpoint)
            .await
            .map_err(|e| TransportError::Network(format!("auto-dial to {addr} failed: {e}")))?;

        // Cache the connection
        self.connections
            .write()
            .await
            .insert(hex, connection.clone());

        Ok(connection)
    }
}

#[async_trait]
impl ShardTransport for StoqShardTransport {
    async fn send_shard(
        &self,
        target: &NodeId,
        shard_id: &ContentHash,
        data: &[u8],
    ) -> Result<(), TransportError> {
        let connection = self.get_or_connect(target).await?;

        // Build message: tag(1) + shard_id(32) + data_len(8) + data
        let mut message = Vec::with_capacity(1 + 32 + 8 + data.len());
        message.push(0x01); // SHARD_SEND tag
        message.extend_from_slice(&shard_id.0);
        message.extend_from_slice(&(data.len() as u64).to_le_bytes());
        message.extend_from_slice(data);

        match Receipt::of(&connection, &message).await {
            Ok(Receipt::Accepted) => Ok(()),
            Ok(Receipt::Refused(reason)) => Err(TransportError::Refused(reason)),
            Err(e) => Err(TransportError::Network(e.to_string())),
        }
    }

    async fn fetch_shard(
        &self,
        source: &NodeId,
        shard_id: &ContentHash,
    ) -> Result<Vec<u8>, TransportError> {
        let connection = self.get_or_connect(source).await?;

        // Open stream and request shard
        let mut stream = connection
            .open_stream()
            .await
            .map_err(|e| TransportError::Network(format!("failed to open stream: {e}")))?;

        // Send request: tag(1) + shard_id(32)
        let mut request = Vec::with_capacity(33);
        request.push(0x02); // SHARD_FETCH tag
        request.extend_from_slice(&shard_id.0);

        stream
            .send(&request)
            .await
            .map_err(|e| TransportError::Network(format!("failed to send fetch request: {e}")))?;

        // Receive response
        let response = stream
            .receive_limited(crate::network::MAX_PEER_MESSAGE_BYTES)
            .await
            .map_err(|e| TransportError::Network(format!("failed to receive shard: {e}")))?;

        Ok(response.to_vec())
    }

    async fn is_reachable(&self, node: &NodeId) -> bool {
        if let Some(peers) = &self.peers {
            return Self::linked_connection(peers, node).await.is_ok();
        }
        let hex = node.to_hex();
        // Check connection cache first
        if self.connections.read().await.contains_key(&hex) {
            return true;
        }
        // Check if we know the address (we could potentially connect)
        self.node_addresses.read().await.contains_key(&hex)
    }
}

/// The shard in a SHARD_SEND message, `tag(1) + shard_id(32) + data_len(8) + data`, if it is what its
/// id says. The length is the peer's word, so nothing is added to it.
fn pushed_shard(message: &[u8]) -> Result<(ContentHash, &[u8]), TransportError> {
    let malformed = || TransportError::Protocol("SHARD_SEND is cut short".into());
    let (id, rest) = message
        .get(1..)
        .and_then(|rest| rest.split_first_chunk::<32>())
        .ok_or_else(malformed)?;
    let (length, rest) = rest.split_first_chunk::<8>().ok_or_else(malformed)?;
    let data = usize::try_from(u64::from_le_bytes(*length))
        .ok()
        .and_then(|length| rest.get(..length))
        .ok_or_else(malformed)?;
    if blake3::hash(data).as_bytes() != id {
        tracing::warn!("Shard {} does not hash to its id", hex::encode(id));
        return Err(TransportError::Network("shard hash mismatch".into()));
    }
    Ok((ContentHash(*id), data))
}

/// Answer a shard message of the peer `peer`, a node id proven by its handshake.
///
/// `data` is the full message payload INCLUDING the tag byte at `data[0]`:
/// - 0x01 (SHARD_SEND): keep the shard, within what this node lends. The answer is a receipt.
/// - 0x02 (SHARD_FETCH): the answer is the shard, or nothing if it is not here.
///
/// A6.6: `blockchain` is the serving node's chain. On a SHARD_FETCH hit the
/// response is an ENVELOPE (`len(4)+shard+registration_json`) so the fetcher
/// can re-anchor the shard's registration on its own chain. Pass `None` to
/// attach no registration.
pub async fn handle_shard_message(
    data: &[u8],
    peer: &str,
    store: &ShardStore,
    blockchain: Option<&NodeBlockchain>,
) -> Result<Vec<u8>, TransportError> {
    match data.first() {
        Some(0x01) => {
            let kept = pushed_shard(data).and_then(|(shard_id, shard_data)| {
                let stored = store.store_for_peer(shard_id, shard_data, peer);
                stored.map_err(|refusal| TransportError::Refused(refusal.to_string()))
            });
            let receipt = match kept {
                Ok(()) => Receipt::Accepted,
                Err(e) => {
                    tracing::debug!("Shard of {peer} not kept: {e}");
                    Receipt::Refused(e.to_string())
                }
            };
            serde_json::to_vec(&receipt)
                .map_err(|e| TransportError::SerializationError(e.to_string()))
        }
        Some(0x02) => {
            let shard_id = data.get(1..33).and_then(|id| <[u8; 32]>::try_from(id).ok());
            let shard_id = shard_id
                .map(ContentHash)
                .ok_or_else(|| TransportError::Protocol("SHARD_FETCH too short".into()))?;
            // Empty response indicates shard not found
            let Some(shard_data) = store.get(&shard_id).await else {
                return Ok(Vec::new());
            };
            tracing::debug!("Serving shard {} to peer", hex::encode(shard_id.0));
            // A6.6: attach the shard's on-chain registration (when
            // present) so the fetcher can re-anchor it on its own chain.
            Ok(build_enveloped_response(&shard_id, &shard_data, blockchain).await)
        }
        Some(tag) => Err(TransportError::Protocol(format!(
            "unknown shard tag: 0x{tag:02x}"
        ))),
        None => Err(TransportError::Protocol("empty shard message".into())),
    }
}

#[cfg(test)]
#[path = "tests/shard_transport.rs"]
mod tests;
