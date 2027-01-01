// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Asset identification system with blockchain registration
//!
//! Content-based, network-scoped asset IDs that uniquely identify all HyperMesh assets
//! with cryptographic verification, blockchain registration, and network isolation.
//!
//! Key Features:
//! - Content-based hashing: Same asset data always produces same ID
//! - Network scoping: Assets isolated per network/federation/registry
//! - Non-fungible: Each asset instance uniquely identified
//! - Proof of State binding: PoS requirements tied to asset instantiation
//! - Security boundaries: System vs application asset separation

use blake3;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::SystemTime;

use crate::matrix::coordinate::MatrixCoordinate;

mod kinds;
mod text;
pub use kinds::{ApplicationDomain, AssetCategory, AssetType, BaseSystemType};

/// Network scope defining asset isolation boundaries
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum NetworkScope {
    /// Global HyperMesh public network
    Global,
    /// Specific catalog registry
    Registry(RegistryId),
    /// Federated network group
    Federated(FederationId),
    /// Private node registry
    Private(NodeFingerprint),
}

impl NetworkScope {
    /// Create a Private scope from a `ScopedIdentity`, using its node_id
    /// as the `NodeFingerprint`.
    pub fn from_identity(identity: &hypermesh_lib::ScopedIdentity) -> Self {
        NetworkScope::Private(NodeFingerprint::from(identity.node_id))
    }
}

/// Registry identifier (content hash of registry configuration)
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct RegistryId(pub [u8; 32]);

/// Federation identifier (content hash of federation agreement)
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct FederationId(pub [u8; 32]);

/// BlockMatrix's domain-specific node fingerprint (32-byte blockchain ID).
/// Unlike hypermesh_lib::NodeId (a bare 32-byte BLAKE3 hash), this carries a
/// cryptographic 32-byte identifier suitable for blockchain operations,
/// state proof binding, and content-addressed lookups.
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeFingerprint(pub [u8; 32]);

impl From<hypermesh_lib::NodeId> for NodeFingerprint {
    fn from(node_id: hypermesh_lib::NodeId) -> Self {
        NodeFingerprint(*node_id.as_bytes())
    }
}

/// Proof of State scope configuration
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofScope {
    /// Which proofs are required for this asset
    pub required_proofs: ProofRequirements,
    /// Scope binding to instantiation context
    pub scope_binding: ScopeBinding,
}

/// Required proof types
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofRequirements {
    pub require_space: bool,
    pub require_stake: bool,
    pub require_work: bool,
    pub require_time: bool,
}

/// Scope binding for instantiation context
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScopeBinding {
    /// Binding ID (hash of instantiation parameters)
    pub binding_id: [u8; 32],
    /// Scope-specific configuration
    pub scope_config: Vec<u8>,
}

/// Asset data for content-based hashing
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetData {
    /// Asset configuration
    pub config: Vec<u8>,
    /// Asset definition
    pub definition: Vec<u8>,
    /// Asset metadata
    pub metadata: Vec<u8>,
}

/// BlockMatrix's domain-specific asset registration record. Unlike hypermesh_lib::AssetId
/// (simple String wrapper), this is content-addressed with a cryptographic hash,
/// network scope, asset category, and creation timestamp for blockchain registration.
///
/// CANONICAL MODEL: the `authorization` set (owners + grants) rides alongside the
/// identity fields but is NOT part of the asset's identity. Two registrations for
/// the same content/scope/category/time are the SAME asset regardless of who owns
/// or is granted access — so `Hash`/`Eq`/`PartialEq` and the content hash EXCLUDE
/// `authorization`. Authorization is mutable metadata (owners change, grants are
/// added/revoked) that must never re-key the asset in the 84 HashMap sites.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetRegistration {
    /// Content-based hash (derived from asset data, not UUID)
    pub content_hash: [u8; 32],

    /// Network scope (which registry/network)
    pub network_scope: NetworkScope,

    /// Asset category (base system vs application)
    pub category: AssetCategory,

    /// Creation timestamp
    pub creation_timestamp: SystemTime,

    /// Authorization state (owners = distribution right, grants = access/mirror
    /// rights). EXCLUDED from identity (`Hash`/`Eq`/content hash) — see type docs.
    pub authorization: crate::assets::core::authz::AuthorizationSet,
}

// Identity of an AssetRegistration is (content_hash, network_scope, category,
// creation_timestamp) — the SAME set the derived impls covered before
// `authorization` was added. `authorization` is deliberately excluded so that
// mutating owners/grants never re-keys the asset in any of the 84 HashMap sites.
impl std::hash::Hash for AssetRegistration {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.content_hash.hash(state);
        self.network_scope.hash(state);
        self.category.hash(state);
        self.creation_timestamp.hash(state);
    }
}

impl PartialEq for AssetRegistration {
    fn eq(&self, other: &Self) -> bool {
        self.content_hash == other.content_hash
            && self.network_scope == other.network_scope
            && self.category == other.category
            && self.creation_timestamp == other.creation_timestamp
    }
}

impl Eq for AssetRegistration {}

impl AssetRegistration {
    /// Create new asset ID from asset data (content-based)
    pub fn from_asset_data(
        data: &AssetData,
        network_scope: NetworkScope,
        category: AssetCategory,
    ) -> Self {
        let content_hash = Self::generate_content_hash(data, &network_scope, &category);

        Self {
            content_hash,
            network_scope,
            category,
            creation_timestamp: SystemTime::now(),
            authorization: crate::assets::core::authz::AuthorizationSet::default(),
        }
    }

    /// Create a new asset ID with a random content hash for the given asset type.
    ///
    /// Uses a random hash for convenience in examples and tests.
    /// For production, prefer `from_asset_data` with actual content-based hashing.
    pub fn new(asset_type: AssetType) -> Self {
        let random_bytes: [u8; 16] = rand::random();
        let mut hasher = blake3::Hasher::new();
        hasher.update(&random_bytes);
        hasher.update(&[asset_type.type_id()]);
        let hash: [u8; 32] = *hasher.finalize().as_bytes();

        let base_type = match asset_type {
            AssetType::Cpu => BaseSystemType::Cpu,
            AssetType::Gpu => BaseSystemType::Gpu,
            AssetType::Memory => BaseSystemType::Memory,
            AssetType::Storage => BaseSystemType::Storage,
            AssetType::Network => BaseSystemType::Network,
            AssetType::Container => BaseSystemType::Container,
            AssetType::Economic => BaseSystemType::Economic,
            AssetType::Blockchain => BaseSystemType::Blockchain,
            AssetType::Dns => BaseSystemType::Dns,
            AssetType::Transmission => BaseSystemType::Transmission,
            AssetType::Dashboard => BaseSystemType::Dashboard,
            AssetType::Identity => BaseSystemType::Identity,
            AssetType::KeyRotation => BaseSystemType::KeyRotation,
            AssetType::Invitation => BaseSystemType::Invitation,
            AssetType::Message => BaseSystemType::Message,
        };

        Self {
            content_hash: hash,
            network_scope: NetworkScope::Global,
            category: AssetCategory::BaseSystem(base_type),
            creation_timestamp: SystemTime::now(),
            authorization: crate::assets::core::authz::AuthorizationSet::default(),
        }
    }

    /// Create asset ID from hash (for default/test purposes)
    pub fn new_from_hash(hash: &[u8; 32]) -> Self {
        Self {
            content_hash: *hash,
            network_scope: NetworkScope::Global,
            category: AssetCategory::BaseSystem(BaseSystemType::Container),
            creation_timestamp: SystemTime::now(),
            authorization: crate::assets::core::authz::AuthorizationSet::default(),
        }
    }

    /// Create the genesis marker asset (`BaseSystem(Blockchain)`) for a node's BlockMatrix index
    pub fn genesis(node_coordinate: MatrixCoordinate) -> Self {
        Self::genesis_at(node_coordinate, SystemTime::now())
    }

    /// [`genesis`](Self::genesis) with an EXPLICIT creation instant.
    ///
    /// S3.0/B2: the genesis registration used to stamp `SystemTime::now()`
    /// into BOTH its metadata (which feeds `content_hash`) and its
    /// `creation_timestamp` (which feeds `to_string()`, and hence the genesis
    /// entry's `asset_hash`). That made the genesis BLOCK unreproducible even
    /// once the four proofs were made deterministic — the registration is the
    /// fourth hidden clock read on the genesis path. Passing the genesis epoch
    /// in removes it.
    pub fn genesis_at(node_coordinate: MatrixCoordinate, created_at: SystemTime) -> Self {
        let genesis_data = AssetData {
            config: format!(
                "Genesis asset for node at ({}, {}, {})",
                node_coordinate.x, node_coordinate.y, node_coordinate.z
            )
            .into_bytes(),
            definition: b"GENESIS_BLOCK".to_vec(),
            metadata: format!("Created at {created_at:?}").into_bytes(),
        };

        let mut registration = Self::from_asset_data(
            &genesis_data,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Blockchain),
        );
        registration.creation_timestamp = created_at;
        registration
    }

    /// Generate content-based hash
    fn generate_content_hash(
        data: &AssetData,
        network_scope: &NetworkScope,
        category: &AssetCategory,
    ) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();

        // Hash network scope
        match network_scope {
            NetworkScope::Global => hasher.update(b"GLOBAL"),
            NetworkScope::Registry(id) => {
                hasher.update(b"REGISTRY");
                hasher.update(&id.0)
            }
            NetworkScope::Federated(id) => {
                hasher.update(b"FEDERATED");
                hasher.update(&id.0)
            }
            NetworkScope::Private(id) => {
                hasher.update(b"PRIVATE");
                hasher.update(&id.0)
            }
        };

        // Hash category
        match category {
            AssetCategory::BaseSystem(system_type) => {
                hasher.update(b"SYSTEM");
                hasher.update(&[match system_type {
                    BaseSystemType::Cpu => 0,
                    BaseSystemType::Gpu => 1,
                    BaseSystemType::Memory => 2,
                    BaseSystemType::Storage => 3,
                    BaseSystemType::Network => 4,
                    BaseSystemType::Container => 5,
                    BaseSystemType::Economic => 6,
                    BaseSystemType::Blockchain => 7,
                    BaseSystemType::Dns => 8,
                    BaseSystemType::Transmission => 9,
                    BaseSystemType::Dashboard => 10,
                    BaseSystemType::Identity => 11,
                    BaseSystemType::KeyRotation => 12,
                    BaseSystemType::Invitation => 13,
                    BaseSystemType::Message => 14,
                }]);
            }
            AssetCategory::Application(domain) => {
                hasher.update(b"APPLICATION");
                hasher.update(domain.domain_name.as_bytes());
                hasher.update(&domain.domain_hash);
            }
        }

        // Hash asset data (this ensures content-based uniqueness)
        hasher.update(&data.config);
        hasher.update(&data.definition);
        hasher.update(&data.metadata);

        *hasher.finalize().as_bytes()
    }

    /// Verify content matches hash
    pub fn verify_content(&self, data: &AssetData) -> bool {
        let expected_hash = Self::generate_content_hash(data, &self.network_scope, &self.category);
        self.content_hash == expected_hash
    }

    /// Check if asset can exist in network
    pub fn can_exist_in_network(&self, network: &NetworkScope) -> bool {
        match (&self.network_scope, network) {
            (NetworkScope::Global, _) => true, // Global assets visible everywhere
            (NetworkScope::Registry(id1), NetworkScope::Registry(id2)) => id1 == id2,
            (NetworkScope::Federated(id1), NetworkScope::Federated(id2)) => id1 == id2,
            (NetworkScope::Private(id1), NetworkScope::Private(id2)) => id1 == id2,
            _ => false,
        }
    }

    /// Validate security boundaries
    pub fn validate_security_boundary(&self) -> Result<(), SecurityError> {
        match &self.category {
            AssetCategory::BaseSystem(_) => {
                // System assets have strict security requirements
                if !matches!(
                    self.network_scope,
                    NetworkScope::Global | NetworkScope::Registry(_)
                ) {
                    return Err(SecurityError::InvalidScope {
                        asset_category: "BaseSystem".to_string(),
                        network_scope: format!("{:?}", self.network_scope),
                    });
                }
                Ok(())
            }
            AssetCategory::Application(_) => {
                // Application assets can exist in any scope
                Ok(())
            }
        }
    }

    /// Get age since creation
    pub fn age(&self) -> Option<std::time::Duration> {
        SystemTime::now()
            .duration_since(self.creation_timestamp)
            .ok()
    }

    /// Get AssetType from category
    pub fn asset_type(&self) -> Option<AssetType> {
        match &self.category {
            AssetCategory::BaseSystem(base_type) => Some(match base_type {
                BaseSystemType::Cpu => AssetType::Cpu,
                BaseSystemType::Gpu => AssetType::Gpu,
                BaseSystemType::Memory => AssetType::Memory,
                BaseSystemType::Storage => AssetType::Storage,
                BaseSystemType::Network => AssetType::Network,
                BaseSystemType::Container => AssetType::Container,
                BaseSystemType::Economic => AssetType::Economic,
                BaseSystemType::Blockchain => AssetType::Blockchain,
                BaseSystemType::Dns => AssetType::Dns,
                BaseSystemType::Transmission => AssetType::Transmission,
                BaseSystemType::Dashboard => AssetType::Dashboard,
                BaseSystemType::Identity => AssetType::Identity,
                BaseSystemType::KeyRotation => AssetType::KeyRotation,
                BaseSystemType::Invitation => AssetType::Invitation,
                BaseSystemType::Message => AssetType::Message,
            }),
            AssetCategory::Application(_) => None,
        }
    }

    /// Attach a single owner (distribution right) to this registration and
    /// return it. Chainable at construction sites (e.g. genesis self-ownership).
    pub fn with_owner(mut self, identity_id: impl Into<String>) -> Self {
        self.authorization = crate::assets::core::authz::AuthorizationSet::with_owner(identity_id);
        self
    }

    /// Set the full authorization set (owners + grants) and return self.
    pub fn with_authorization(
        mut self,
        authorization: crate::assets::core::authz::AuthorizationSet,
    ) -> Self {
        self.authorization = authorization;
        self
    }
}

impl fmt::Display for AssetRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_hex_string())
    }
}

/// Asset ID related errors
#[derive(Debug, thiserror::Error)]
pub enum AssetIdError {
    /// Invalid format for asset ID string
    #[error("Invalid asset ID format: {input}")]
    InvalidFormat { input: String },

    /// Invalid asset type name
    #[error("Invalid asset type: {type_name}")]
    InvalidAssetType { type_name: String },

    /// Invalid UUID format
    #[error("Invalid UUID: {uuid_str}")]
    InvalidUuid { uuid_str: String },

    /// Invalid hash format
    #[error("Invalid hash: {hash_str}")]
    InvalidHash { hash_str: String },

    /// Invalid hash length
    #[error("Invalid hash length: expected {expected}, got {actual}")]
    InvalidHashLength { expected: usize, actual: usize },
}

/// Security-related errors for asset validation
#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    /// Invalid network scope for asset category
    #[error("Invalid scope {network_scope} for {asset_category} asset")]
    InvalidScope {
        asset_category: String,
        network_scope: String,
    },

    /// Asset cannot cross security boundary
    #[error("Asset cannot cross security boundary from {from} to {to}")]
    BoundaryViolation { from: String, to: String },

    /// Insufficient proof requirements
    #[error("Insufficient proof requirements: {missing}")]
    InsufficientProof { missing: String },
}

#[cfg(test)]
#[path = "tests/asset_id.rs"]
mod tests;
