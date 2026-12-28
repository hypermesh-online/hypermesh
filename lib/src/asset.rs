// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Canonical asset type definitions shared across all HyperMesh crates.
//!
//! Three-pillar design: **Kind** (classification) + **Status** (state machine) +
//! **Adapter** (programmable runtime interface).
//!
//! - [`AssetKind`] — two-level classification (system or user-defined).
//! - [`BaseState`] — infrastructure lifecycle states.
//! - [`AssetStatusTrait`] — programmable state machine trait (domain states map to [`BaseState`]).
//! - [`AssetAdapter`] — fully programmable runtime interface for asset behavior.
//! - [`AssetMetadata`] — common metadata for all assets.

use serde::{Deserialize, Serialize};
use std::fmt;

use super::proof::StateProof;
use super::protocol::HardwareCapabilities;
use super::types::{AssetAddress, AssetId, ContentHash, NodeId};

mod state;
pub use state::BaseState;

// ---------------------------------------------------------------------------
// Pillar 1: AssetKind — two-level classification
// ---------------------------------------------------------------------------

/// Two-level asset classification: system-defined or user-defined (via Catalog).
#[derive(Debug, Clone, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum AssetKind {
    /// Built-in system resource types.
    System(SystemAssetKind),
    /// Catalog-registered user-defined types.
    UserDefined(UserAssetKind),
}

impl fmt::Display for AssetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssetKind::System(s) => write!(f, "System({s})"),
            AssetKind::UserDefined(u) => write!(f, "UserDefined({})", u.type_name),
        }
    }
}

impl From<SystemAssetKind> for AssetKind {
    fn from(kind: SystemAssetKind) -> Self {
        AssetKind::System(kind)
    }
}

// ---------------------------------------------------------------------------
// SystemAssetKind — 9 built-in resource types
// ---------------------------------------------------------------------------

/// Built-in system asset types.
///
/// Union of blockmatrix's `BaseSystemType` (9 variants) plus `Dns` and `Transmission`.
/// Each variant has a stable `type_id` used in serialisation and eBPF maps.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum SystemAssetKind {
    Cpu,
    Gpu,
    Memory,
    Storage,
    Network,
    Container,
    Economic,
    Blockchain,
    Dns,
    /// Mesh relay bandwidth as a first-class asset (R10)
    Transmission,
    Dashboard,
    /// FALCON-1024 node identity keypair (R1/R10: every resource is an asset)
    Identity,
    /// Key rotation event recorded on-chain (§6.2.2)
    KeyRotation,
    /// Share invitation registered on-chain
    Invitation,
    /// Direct message registered on-chain
    Message,
}

impl SystemAssetKind {
    /// Every kind, in the order of its [`type_id`](Self::type_id).
    pub const ALL: [Self; 15] = [
        Self::Cpu,
        Self::Gpu,
        Self::Memory,
        Self::Storage,
        Self::Network,
        Self::Container,
        Self::Economic,
        Self::Blockchain,
        Self::Dns,
        Self::Transmission,
        Self::Dashboard,
        Self::Identity,
        Self::KeyRotation,
        Self::Invitation,
        Self::Message,
    ];

    /// Stable numeric identifier (0-14). Must never change once assigned.
    pub fn type_id(&self) -> u8 {
        match self {
            Self::Cpu => 0,
            Self::Gpu => 1,
            Self::Memory => 2,
            Self::Storage => 3,
            Self::Network => 4,
            Self::Container => 5,
            Self::Economic => 6,
            Self::Blockchain => 7,
            Self::Dns => 8,
            Self::Transmission => 9,
            Self::Dashboard => 10,
            Self::Identity => 11,
            Self::KeyRotation => 12,
            Self::Invitation => 13,
            Self::Message => 14,
        }
    }

    /// Human-readable type name.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Cpu => "Cpu",
            Self::Gpu => "Gpu",
            Self::Memory => "Memory",
            Self::Storage => "Storage",
            Self::Network => "Network",
            Self::Container => "Container",
            Self::Economic => "Economic",
            Self::Blockchain => "Blockchain",
            Self::Dns => "Dns",
            Self::Transmission => "Transmission",
            Self::Dashboard => "Dashboard",
            Self::Identity => "Identity",
            Self::KeyRotation => "KeyRotation",
            Self::Invitation => "Invitation",
            Self::Message => "Message",
        }
    }
}

impl fmt::Display for SystemAssetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.type_name())
    }
}

// ---------------------------------------------------------------------------
// UserAssetKind — Catalog-registered types
// ---------------------------------------------------------------------------

/// A user-defined asset type registered through the Catalog.
///
/// Identified by a human-readable name and a content-addressed hash
/// derived from its Catalog package definition.
#[derive(Debug, Clone, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct UserAssetKind {
    /// Human-readable type name (e.g. "MyCustomService").
    pub type_name: String,
    /// Content hash of the Catalog package that defines this type.
    pub type_hash: ContentHash,
}

/// Backward-compatibility alias. Prefer [`BaseState`] in new code.
#[deprecated(note = "renamed to BaseState")]
pub type AssetState = BaseState;

/// Error returned when a state transition is invalid.
#[derive(Debug, Clone, thiserror::Error)]
pub enum StatusTransitionError {
    #[error("invalid transition from '{from}' to '{to}'")]
    InvalidTransition { from: String, to: String },
    #[error("unknown state: '{0}'")]
    UnknownState(String),
}

/// Programmable state machine for any asset type.
///
/// System assets map states 1:1 to [`BaseState`]. User-defined assets
/// (e.g. a Car: Designed->Manufacturing->QA->Shipped->InService->Retired)
/// define domain-specific states that each map to a BaseState.
pub trait AssetStatusTrait: Send + Sync {
    /// Domain-specific state name (e.g. "Manufacturing", "QA").
    fn current_state(&self) -> &str;
    /// The infrastructure-level state this maps to.
    fn base_state(&self) -> BaseState;
    /// Whether a transition to `target` is allowed from the current state.
    fn can_transition_to(&self, target: &str) -> bool;
    /// Execute the transition. Fails if not allowed.
    fn transition(&mut self, target: &str) -> Result<(), StatusTransitionError>;
    /// States reachable from the current state.
    fn available_transitions(&self) -> Vec<&str>;
}

// ---------------------------------------------------------------------------
// Pillar 3: AssetAdapter — fully programmable runtime interface
// ---------------------------------------------------------------------------

/// Error from adapter operations.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AdapterError {
    #[error("validation failed: {0}")]
    ValidationFailed(String),
    #[error("invalid state for operation: {0}")]
    InvalidState(String),
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),
    #[error("security violation: {0}")]
    SecurityViolation(String),
    #[error("adapter error: {0}")]
    Internal(String),
}

/// Result of validating asset data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationOutcome {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Result of inspecting asset integrity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectionReport {
    pub integrity_valid: bool,
    pub state_consistent: bool,
    pub findings: Vec<String>,
}

/// Describes a command the adapter can execute (mutating operation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandDescriptor {
    pub name: String,
    pub description: String,
}

/// Describes a query the adapter supports (read-only operation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryDescriptor {
    pub name: String,
    pub description: String,
}

/// Self-description of what an adapter can do.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterCapabilities {
    /// Commands this adapter can execute.
    pub commands: Vec<CommandDescriptor>,
    /// Queries this adapter supports.
    pub queries: Vec<QueryDescriptor>,
    /// Whether this adapter supports streaming data.
    pub supports_streaming: bool,
    /// Whether this adapter can be composed with others.
    pub supports_composition: bool,
    /// Maximum input data size in bytes (None = unlimited).
    pub max_input_bytes: Option<u64>,
    /// System resource types this adapter depends on.
    pub resource_dependencies: Vec<SystemAssetKind>,
}

/// Fully programmable asset runtime interface.
///
/// Every asset in HyperMesh implements this trait. The adapter IS the asset's
/// behavior -- its executable logic, lifecycle hooks, and command interface.
///
/// # Security Model
///
/// The trait defines the INTERFACE. Security enforcement happens at the
/// runtime level (blockmatrix): state proofs before execution, resource
/// limits, sandboxing. The adapter declares its capabilities; the runtime
/// decides what to allow.
pub trait AssetAdapter: Send + Sync {
    // --- Identity ---

    /// The asset's two-level classification.
    fn kind(&self) -> &AssetKind;
    /// Unique identifier.
    fn id(&self) -> &AssetId;

    // --- Lifecycle hooks ---

    /// Called when the asset is first created/registered.
    fn on_create(&mut self) -> Result<(), AdapterError>;
    /// Called on every state transition (from AssetStatus).
    fn on_transition(&mut self, from: &str, to: &str) -> Result<(), AdapterError>;
    /// Called when the asset is destroyed/deregistered.
    fn on_destroy(&mut self) -> Result<(), AdapterError>;

    // --- Programmable interface ---

    /// Execute a mutating command with input data, returning output.
    fn execute(&mut self, command: &str, input: &[u8]) -> Result<Vec<u8>, AdapterError>;
    /// Run a read-only query with parameters, returning results.
    fn query(&self, query: &str, params: &[u8]) -> Result<Vec<u8>, AdapterError>;

    // --- Validation ---

    /// Validate asset data against this type's rules.
    fn validate(&self, data: &[u8]) -> Result<ValidationOutcome, AdapterError>;

    // --- Self-description ---

    /// Declare what this adapter can do.
    fn capabilities(&self) -> AdapterCapabilities;
}

/// Backward-compatibility alias. Prefer [`AssetAdapter`] in new code.
#[deprecated(note = "replaced by AssetAdapter")]
pub trait AssetDescriptor {
    /// The two-level classification of this asset.
    fn kind(&self) -> &AssetKind;
    /// Current lifecycle state.
    fn state(&self) -> BaseState;
    /// Unique identifier.
    fn id(&self) -> &AssetId;
}

// ---------------------------------------------------------------------------
// AssetMetadata — common metadata
// ---------------------------------------------------------------------------

/// Metadata common to all assets regardless of kind.
///
/// This is the canonical shared metadata. Domain-specific crates may embed
/// this struct or define their own richer metadata types that contain
/// an `AssetMetadata` field (e.g. catalog's `PackageMetadata`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetMetadata {
    /// Human-readable asset name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Semantic version string (e.g. "1.0.0").
    pub version: String,
    /// Content hash of the asset payload.
    pub content_hash: ContentHash,
    /// Size of the asset payload in bytes.
    pub size_bytes: u64,
    /// Two-level asset classification.
    pub kind: AssetKind,
    /// Creation timestamp (UTC milliseconds since epoch).
    pub created_at: i64,
    /// Last-modified timestamp (UTC milliseconds since epoch).
    pub updated_at: i64,
    /// Free-form tags for discovery and filtering.
    pub tags: Vec<String>,
}

// ---------------------------------------------------------------------------
// GenesisAssetRecord — sovereign genesis (R1, R10)
// ---------------------------------------------------------------------------

/// Record of an asset created during genesis — hardware assessed and instantiated
/// as an IPv6-addressed asset with Proof of State (R1, R10).
///
/// Each device resource (CPU, GPU, RAM, Storage, Network, Transmission) gets a
/// genesis record when the node first boots and assesses its hardware.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenesisAssetRecord {
    /// The asset's unique content-addressed identifier.
    pub asset_id: AssetId,
    /// The kind of system asset.
    pub kind: SystemAssetKind,
    /// IPv6-encoded asset address (matrix position + content hash).
    pub address: AssetAddress,
    /// Assessed hardware capabilities for this asset.
    pub capabilities: HardwareCapabilities,
    /// BLAKE3 hash of the genesis block that created this asset.
    pub genesis_block_hash: ContentHash,
    /// Timestamp of genesis assessment (UTC milliseconds since epoch).
    pub assessed_at: u64,
}

/// Genesis identity record — registered as a blockchain asset on first boot (R1, R10).
///
/// Bundles both post-quantum public keys into a single blockchain-registered asset:
/// - **FALCON-1024 pubkey**: signing key — proves provenance (WHO created/sent)
/// - **Kyber-1024 pubkey**: encryption key — enables access control (encrypt FOR this node)
///
/// Content hash = `BLAKE3(Identity_type_id || falcon_pubkey || kyber_pubkey)`
///
/// The Kyber pubkey allows peers to encrypt assets for this node. The node
/// decapsulates the KEM ciphertext to recover the shared secret, then issues
/// tokens (re-encrypted shared secrets) to authorize specific peers to decrypt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentityAssetRecord {
    /// Content-addressed asset ID: `BLAKE3(type_id || falcon_pk || kyber_pk)`
    pub asset_id: AssetId,
    /// Always `SystemAssetKind::Identity`
    pub kind: SystemAssetKind,
    /// IPv6-encoded asset address (matrix position + content hash)
    pub address: AssetAddress,
    /// FALCON-1024 public key (signing/verification)
    pub falcon_public_key: Vec<u8>,
    /// Kyber-1024 public key (KEM encapsulation for asset encryption)
    pub kyber_public_key: Vec<u8>,
    /// BLAKE3 hash of the genesis block that created this asset
    pub genesis_block_hash: ContentHash,
    /// Timestamp of registration (UTC milliseconds since epoch)
    pub registered_at: u64,
}

/// Logical asset identity, constant across content versions and locations.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct LogicalAssetId(pub [u8; 32]);
impl LogicalAssetId {
    /// Derive (`hm:asset:logical:v1`) from the lineage root: origin network genesis
    /// commitment, creator and the asset's genesis entry. Fails closed on any other entry.
    pub fn derive(origin: &[u8; 32], creator: &NodeId, root: &StateProof) -> anyhow::Result<Self> {
        anyhow::ensure!(root.is_asset_genesis(), "not an asset genesis entry");
        let mut h = blake3::Hasher::new();
        h.update(b"hm:asset:logical:v1").update(origin);
        h.update(&creator.0).update(&root.hash()?);
        Ok(Self(*h.finalize().as_bytes()))
    }
}

/// One content version of a logical asset at one location.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct AssetRef {
    pub logical_id: LogicalAssetId,
    pub version: ContentHash,
    pub location: AssetAddress,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "tests/asset.rs"]
mod tests;
