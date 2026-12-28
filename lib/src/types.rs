// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Core shared type definitions

use serde::{Deserialize, Serialize};
use std::fmt;

mod address;
mod identity;
mod privacy;
pub use address::{AddressError, AssetAddress, HYPERMESH_PREFIX};
pub use identity::{IdentityScope, NodeEncryptor, NodeSigner, ScopedIdentity, StateProofProvider};
pub use privacy::{AccessScope, BlockchainScope, PrivacyMode};

/// Cryptographic node identity -- BLAKE3 hash of FALCON-1024 public key.
///
/// Derivation: hardware assessment -> BLAKE3(capabilities) -> FALCON-1024 keypair
/// -> BLAKE3(pubkey) -> NodeId
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeId(pub [u8; 32]);

impl NodeId {
    /// Derive a NodeId from a FALCON-1024 public key by BLAKE3-hashing it.
    pub fn from_public_key(pubkey_bytes: &[u8]) -> Self {
        let hash = blake3::hash(pubkey_bytes);
        NodeId(*hash.as_bytes())
    }

    /// Create from raw 32-byte identity.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        NodeId(bytes)
    }

    /// Get the raw 32-byte identity.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Hex-encode the full 32-byte identity.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Create an all-zero NodeId (for defaults/tests).
    pub fn zeroed() -> Self {
        NodeId([0u8; 32])
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Show first 8 hex chars (4 bytes) followed by ellipsis
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}\u{2026}",
            self.0[0], self.0[1], self.0[2], self.0[3]
        )
    }
}

/// Unique asset identifier
#[derive(Debug, Clone, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct AssetId(pub String);

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<String> for AssetId {
    fn from(s: String) -> Self {
        AssetId(s)
    }
}

impl From<&str> for AssetId {
    fn from(s: &str) -> Self {
        AssetId(s.to_string())
    }
}

/// Unique network identifier (128-bit, compatible with UUID bytes)
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct NetworkId(pub [u8; 16]);

/// The default network — the flat, global partition every node belongs to
/// unless a specific [`NetworkId`] is supplied. A shard belongs to its network;
/// clients are mirrors and shards distribute across those mirrors.
///
/// This lives next to [`NetworkId`] because it is a `NetworkId` sentinel and
/// `lib` is the universal dependency every network-keyed structure shares
/// (ngauge, blockmatrix, feature-gated or not) — one definition, zero
/// dependency/feature coupling.
///
/// Keying a map by `(DEFAULT_NETWORK, k)` while only ever inserting this value
/// is byte-for-byte identical to a flat `k`-keyed map: the single default
/// network is today's flat set.
pub const DEFAULT_NETWORK: NetworkId = NetworkId([0u8; 16]);

impl NetworkId {
    /// Map an on-wire / CLI network-id STRING to its canonical [`NetworkId`].
    ///
    /// This is the ONE ingress conversion for the whole system: every place that
    /// receives a network id as a `String` (the JSON handshake `network_id`
    /// field, the CLI `--network-id` flag, a domain-derived hex id) funnels
    /// through here so that two nodes agreeing on the same wire string always map
    /// to the same `NetworkId`.
    ///
    /// Two input shapes are recognised:
    ///  - **32-char lowercase hex** — the DNS/domain form produced by
    ///    [`Display`](fmt::Display) (`hex(BLAKE3(domain)[..16])`). It is
    ///    hex-DECODED to its 16 bytes so it round-trips (`from_wire_str(x).to_string() == x`)
    ///    and equals the domain's own `derive_network_id`.
    ///  - **anything else** — a free-form label (e.g. the CLI default
    ///    `"trustnet-test"`) is folded deterministically via `BLAKE3(s)[..16]`.
    ///
    /// No egress inverse exists: the wire string is always carried verbatim
    /// (it is retained at the CLI-parse + JSON-wire boundary), never
    /// reconstructed from a `NetworkId`, so free-form labels survive byte-exact.
    pub fn from_wire_str(s: &str) -> NetworkId {
        if s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            if let Ok(bytes) = hex::decode(s) {
                if bytes.len() == 16 {
                    let mut id = [0u8; 16];
                    id.copy_from_slice(&bytes);
                    return NetworkId(id);
                }
            }
        }
        let digest = blake3::hash(s.as_bytes());
        let mut id = [0u8; 16];
        id.copy_from_slice(&digest.as_bytes()[..16]);
        NetworkId(id)
    }
}

impl fmt::Display for NetworkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Content hash (256-bit BLAKE3 digest) used across blockchain operations
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct ContentHash(pub [u8; 32]);

impl ContentHash {
    /// Create from raw bytes
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        ContentHash(bytes)
    }

    /// Get raw bytes
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Create zeroed hash (for defaults/tests)
    pub fn zeroed() -> Self {
        ContentHash([0u8; 32])
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0[..8] {
            write!(f, "{byte:02x}")?;
        }
        write!(f, "...")
    }
}

/// Proof of State proof types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProofType {
    /// WHERE - storage location and physical/network location (PoSpace)
    Space,
    /// WHO - ownership, access rights, economic stake (PoStake)
    Stake,
    /// WHAT/HOW - computational resources and processing (PoWork)
    Work,
    /// WHEN - temporal ordering and timestamp validation (PoTime)
    Time,
}

impl fmt::Display for ProofType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProofType::Space => write!(f, "ProofOfSpace"),
            ProofType::Stake => write!(f, "ProofOfStake"),
            ProofType::Work => write!(f, "ProofOfWork"),
            ProofType::Time => write!(f, "ProofOfTime"),
        }
    }
}

impl fmt::Display for PipelineStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineStage::Compress => write!(f, "Compress"),
            PipelineStage::Encrypt => write!(f, "Encrypt"),
            PipelineStage::Shard => write!(f, "Shard"),
            PipelineStage::Distribute => write!(f, "Distribute"),
        }
    }
}

/// Matrix coordinate in Block-MATRIX topology
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MatrixPosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Asset pipeline stage ordering
/// CORRECT ORDER: Compress -> Encrypt -> Shard -> Distribute
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PipelineStage {
    /// Stage 1: Brotli compression
    Compress,
    /// Stage 2: Kyber-1024 encryption (whole blob)
    Encrypt,
    /// Stage 3: Reed-Solomon erasure coding
    Shard,
    /// Stage 4: Tensor-based matrix distribution
    Distribute,
}

// ---------------------------------------------------------------------------
// ScopedIdentity types
// ---------------------------------------------------------------------------

/// What kind of workload this identity represents.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum WorkloadType {
    /// Physical/virtual node in the mesh
    Node,
    /// Long-running service on a node
    Service,
    /// Autonomous agent operating on behalf of a node
    Agent,
}

impl fmt::Display for WorkloadType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkloadType::Node => write!(f, "Node"),
            WorkloadType::Service => write!(f, "Service"),
            WorkloadType::Agent => write!(f, "Agent"),
        }
    }
}

/// Founding record of a Network chain; the founder's Device genesis is referenced by hash only.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct NetworkGenesis {
    pub network_id: NetworkId,
    pub founder: NodeId,
    pub founder_device_genesis: ContentHash,
    pub created_epoch: u64,
}
impl NetworkGenesis {
    /// Deterministic commitment (`hm:net:genesis:v1`) over every field.
    pub fn commitment(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:net:genesis:v1").update(&self.network_id.0);
        h.update(&self.founder.0);
        h.update(&self.founder_device_genesis.0);
        h.update(&self.created_epoch.to_le_bytes());
        *h.finalize().as_bytes()
    }
}

/// Admission of a node, with its unchanged Device genesis hash, to one network's genesis.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct NetworkMembership {
    pub network_genesis: [u8; 32],
    pub member: NodeId,
    pub member_device_genesis: ContentHash,
    pub admitted_epoch: u64,
}
impl NetworkMembership {
    /// Deterministic commitment (`hm:net:member:v1`) over every field.
    pub fn commitment(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:net:member:v1").update(&self.network_genesis);
        h.update(&self.member.0);
        h.update(&self.member_device_genesis.0);
        h.update(&self.admitted_epoch.to_le_bytes());
        *h.finalize().as_bytes()
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/types.rs"]
mod tests;
