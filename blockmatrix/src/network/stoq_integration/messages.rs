// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What nodes tell each other about their place in the matrix.

use serde::{Deserialize, Serialize};

use crate::matrix::coordinate::MatrixCoordinate;

/// Matrix node announcement message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatrixNodeAnnouncement {
    /// Matrix coordinate of the node
    pub coordinate: MatrixCoordinate,
    /// Node ID (hash of genesis block)
    pub node_id: String,
    /// Privacy mode of the node
    pub privacy_mode: String,
    /// Protocol version
    pub protocol_version: String,
    /// Optional PoS validation token
    pub pos_token: Option<Vec<u8>>,
    /// Service capabilities
    pub services: Vec<String>,
}

/// Matrix neighbor discovery message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeighborDiscoveryRequest {
    /// Requesting node's coordinate
    pub from_coordinate: MatrixCoordinate,
    /// Maximum distance for neighbors
    pub max_distance: f64,
    /// Maximum number of neighbors to return
    pub max_neighbors: usize,
}

/// Matrix neighbor discovery response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeighborDiscoveryResponse {
    /// List of neighbor nodes
    pub neighbors: Vec<MatrixNodeInfo>,
}

/// Information about a matrix node
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatrixNodeInfo {
    pub coordinate: MatrixCoordinate,
    pub node_id: String,
    pub address: String,
    pub privacy_mode: String,
    pub distance: f64,
}

/// Matrix message types
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum MatrixMessage {
    /// Node announcement
    Announcement(MatrixNodeAnnouncement),
    /// Neighbor discovery request
    DiscoveryRequest(NeighborDiscoveryRequest),
    /// Neighbor discovery response
    DiscoveryResponse(NeighborDiscoveryResponse),
    /// Position broadcast
    PositionBroadcast {
        coordinate: MatrixCoordinate,
        node_id: String,
    },
    /// Heartbeat/keepalive
    Heartbeat {
        coordinate: MatrixCoordinate,
        timestamp: u64,
    },
    /// Error message
    Error { message: String },

    // --- Sync-related messages (Device <-> Network scope) ---
    /// Request blocks from a peer for chain synchronization
    SyncRequest {
        /// Network scope identifier
        network_id: String,
        /// Start syncing from this block height
        from_height: u64,
        /// Maximum blocks to return in the response
        max_blocks: u32,
    },
    /// Response containing blocks for synchronization
    SyncResponse {
        /// Network scope identifier
        network_id: String,
        /// Serialized block hashes (actual block data fetched separately)
        block_hashes: Vec<String>,
        /// The responding peer's current chain height
        peer_height: u64,
    },
    /// Announce a new block to the network
    SyncAnnounce {
        /// Network scope identifier
        network_id: String,
        /// Height of the announced block
        block_height: u64,
        /// Hash of the announced block
        block_hash: String,
    },
    /// Periodic heartbeat from a reflector node advertising availability
    ReflectorHeartbeat {
        /// Network scope identifier
        network_id: String,
        /// Reflector's current block height
        block_height: u64,
        /// Reflector's self-reported health score (0.0 to 1.0)
        health_score: f64,
    },

    /// Request specific blocks by hash from a peer
    BlockFetchRequest {
        /// BLAKE3 hex hashes of blocks to fetch
        block_hashes: Vec<String>,
    },
    /// Response containing requested blocks
    BlockFetchResponse {
        /// Serialized blocks (JSON strings)
        blocks: Vec<String>,
    },

    // --- Genesis adoption and header-based sync ---
    /// Request the genesis block for a network
    GenesisRequest {
        /// Network scope identifier
        network_id: String,
    },
    /// Response with the network's genesis block (JSON-serialized)
    GenesisResponse {
        /// Network scope identifier
        network_id: String,
        /// JSON-serialized genesis block
        genesis_block_json: String,
    },
    /// Request block headers for lightweight chain verification
    HeaderRequest {
        /// Network scope identifier
        network_id: String,
        /// Start from this block height
        from_height: u64,
        /// Maximum number of headers to return
        max_count: u32,
    },
    /// Response with block headers
    HeaderResponse {
        /// Network scope identifier
        network_id: String,
        /// JSON-serialized block headers
        headers_json: Vec<String>,
        /// Peer's current chain height
        peer_height: u64,
    },
    /// Request full blocks by hash for segments the node participates in
    SyncBlockRequest {
        /// Network scope identifier
        network_id: String,
        /// BLAKE3 hex hashes of blocks to fetch
        block_hashes: Vec<String>,
    },
    /// Response with full blocks
    SyncBlockResponse {
        /// Network scope identifier
        network_id: String,
        /// JSON-serialized blocks
        blocks_json: Vec<String>,
    },

    // --- Cross-network asset transfer messages ---
    /// Request to transfer an asset across network scopes.
    TransferRequest {
        /// Unique transfer identifier.
        transfer_id: String,
        /// Asset being transferred.
        asset_id: String,
        /// Scope the asset is leaving (e.g. "Device").
        source_scope: String,
        /// Scope the asset is entering (e.g. "Network").
        target_scope: String,
        /// PoS proof bytes from the source scope.
        #[serde(with = "serde_bytes")]
        proof_bytes: Vec<u8>,
    },
    /// Response to a cross-scope transfer request.
    TransferResponse {
        /// Transfer identifier this response corresponds to.
        transfer_id: String,
        /// Whether the target scope accepted the transfer.
        accepted: bool,
        /// PoS proof bytes from the target scope (empty if rejected).
        #[serde(with = "serde_bytes")]
        target_proof_bytes: Vec<u8>,
    },

    // --- Distributed CA messages ---
    /// A CA key share being distributed to a reflector node.
    KeyShareDistribute {
        /// Share index (1-based).
        share_index: u8,
        /// Serialized share data.
        #[serde(with = "serde_bytes")]
        share_data: Vec<u8>,
        /// CA key fingerprint (BLAKE3 of public key).
        fingerprint: [u8; 32],
    },

    /// Request for a threshold signature from a peer holding a key share.
    ThresholdSignRequest {
        /// Unique request ID.
        request_id: String,
        /// BLAKE3 hash of message to sign.
        message_hash: [u8; 32],
        /// The actual message bytes to sign.
        #[serde(with = "serde_bytes")]
        message: Vec<u8>,
        /// CA fingerprint (which CA's shares).
        ca_fingerprint: [u8; 32],
    },

    /// Response to a threshold signing request (peer's contribution).
    ThresholdSignResponse {
        /// Matches the request_id.
        request_id: String,
        /// The peer's partial signature data (serialized).
        #[serde(with = "serde_bytes")]
        share_data: Vec<u8>,
        /// Whether the peer accepts the request.
        accepted: bool,
    },

    /// Key rotation announcement (§6.2.2 identity distribution).
    KeyRotation {
        /// Hex fingerprint (BLAKE3 hash) of the outgoing FALCON public key.
        old_key_fingerprint: String,
        /// Hex fingerprint (BLAKE3 hash) of the incoming FALCON public key.
        new_key_fingerprint: String,
        /// Reason for the rotation (Scheduled, Compromise, Upgrade, Recovery).
        reason: String,
        /// FALCON-1024 signature proving old key authorized the transition.
        #[serde(with = "serde_bytes")]
        rotation_proof: Vec<u8>,
        /// Block index at which this rotation was recorded.
        block_index: u64,
        /// Unix timestamp (seconds) of the rotation event.
        timestamp: i64,
    },
}
