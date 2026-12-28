// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Catalog Registry Service
//!
//! Provides indexing and discovery for asset type definitions.
//! The registry itself is stored as a BlockMatrix Asset.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

use blockmatrix::assets::core::{AssetCategory, AssetData, BaseSystemType, NetworkScope};
use blockmatrix::assets::{AssetRegistration, StateProof};
use blockmatrix::blockchain::NodeBlockchain;
use hypermesh_lib::PrivacyMode;

use super::asset_type::AssetTypeDefinition;
use crate::package::Packages;

/// Content-addressed type registration record.
///
/// Created when a type definition is registered. The `type_hash` is the
/// BLAKE3 hash of the canonical JSON-serialized schema, providing a
/// stable, content-addressed identifier for deduplication and lookup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeRegistration {
    /// Human-readable type name (e.g. "Message", "Document")
    pub type_name: String,

    /// BLAKE3 hash of the canonical schema JSON (hex-encoded)
    pub type_hash: String,

    /// The JSON schema defining the type structure
    pub schema: serde_json::Value,

    /// Semantic version at registration time
    pub version: String,

    /// Unix timestamp (seconds) when the type was registered
    pub registered_at: i64,
}

impl TypeRegistration {
    /// The record of `definition` as it is now.
    pub(crate) fn of(definition: &AssetTypeDefinition) -> Result<Self> {
        let schema_json = serde_json::to_string(&definition.schema)
            .map_err(|e| anyhow::anyhow!("failed to serialize schema: {e}"))?;
        Ok(Self {
            type_name: definition.type_name.clone(),
            type_hash: blake3::hash(schema_json.as_bytes()).to_hex().to_string(),
            schema: definition.schema.clone(),
            version: definition.metadata.version.clone(),
            registered_at: definition.metadata.updated_at.timestamp(),
        })
    }
}

/// Between a type's name and the node that published it, for a peer's type.
pub(crate) const PUBLISHER_MARK: char = '@';

/// Catalog Registry - provides indexing/discovery for asset types
///
/// The registry itself is stored as a BlockMatrix Asset
#[derive(Clone)]
pub struct CatalogRegistry {
    /// Registry ID (this registry is an Asset)
    registry_id: AssetRegistration,

    /// Index of type names → asset IDs
    pub(super) index: Arc<RwLock<HashMap<String, AssetRegistration>>>,

    /// Privacy level configuration
    privacy: PrivacyMode,

    /// The newest version of each type, by its name
    pub(super) type_definitions: Arc<RwLock<HashMap<String, AssetTypeDefinition>>>,

    /// Every version of every type, by the hash of its schema
    pub(super) versions: Arc<RwLock<HashMap<String, AssetTypeDefinition>>>,

    /// Trust policy
    pub(crate) trust_policy: TrustPolicy,

    /// Registry configuration
    pub(super) config: RegistryConfig,

    /// The node's chain, where the types are kept. Without one the registry
    /// only lives in memory.
    pub(crate) chain: Option<Arc<NodeBlockchain>>,

    /// The chains already read, with the sequence number they were read up to.
    pub(crate) read_up_to: Arc<Mutex<HashMap<[u8; 32], u64>>>,

    /// Held while a type or a package is written, so that two versions cannot cross.
    pub(crate) registering: Arc<Mutex<()>>,

    /// The packages on the chains read.
    pub(crate) packages: Arc<RwLock<Packages>>,
}

/// Trust policy for registry operations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustPolicy {
    /// Require Proof of State for registration
    pub require_state_proof: bool,

    /// The nodes whose packages may be installed. None named: any
    pub allowed_publishers: Vec<String>,

    /// The nodes whose packages may not, in any case
    pub blocked_publishers: Vec<String>,
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self {
            require_state_proof: true,
            allowed_publishers: Vec::new(),
            blocked_publishers: Vec::new(),
        }
    }
}

/// Registry configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryConfig {
    /// Registry name
    pub name: String,

    /// Registry description
    pub description: Option<String>,

    /// Maximum entries
    pub max_entries: usize,

    /// Enable versioning
    pub enable_versioning: bool,

    /// Enable dependency resolution
    pub enable_dependency_resolution: bool,
}

impl Default for RegistryConfig {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            description: None,
            max_entries: 100_000,
            enable_versioning: true,
            enable_dependency_resolution: true,
        }
    }
}

impl CatalogRegistry {
    /// Create a new registry
    pub fn new(privacy: PrivacyMode, trust_policy: TrustPolicy, config: RegistryConfig) -> Self {
        // Create registry AssetRegistration from registry configuration
        let asset_data = AssetData {
            config: format!("registry_{privacy:?}").as_bytes().to_vec(),
            definition: b"catalog_registry".to_vec(),
            metadata: b"{}".to_vec(),
        };
        let registry_id = AssetRegistration::from_asset_data(
            &asset_data,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Storage),
        );

        Self {
            registry_id,
            index: Arc::new(RwLock::new(HashMap::new())),
            type_definitions: Arc::new(RwLock::new(HashMap::new())),
            versions: Arc::default(),
            privacy,
            trust_policy,
            config,
            chain: None,
            read_up_to: Arc::default(),
            registering: Arc::default(),
            packages: Arc::default(),
        }
    }

    /// Attach the chain that types are written to and read from.
    pub fn with_chain(mut self, chain: Arc<NodeBlockchain>) -> Self {
        self.chain = Some(chain);
        self
    }

    /// Attach or replace the chain in place.
    pub fn set_chain(&mut self, chain: Arc<NodeBlockchain>) {
        self.chain = Some(chain);
    }

    /// Whether a chain is attached.
    pub fn has_chain(&self) -> bool {
        self.chain.is_some()
    }

    /// Construct a minimal state proof for built-in type registration.
    ///
    /// This is public so STOQ API handlers can create type definitions
    /// without requiring callers to construct full proofs during alpha.
    pub fn builtin_state_proof() -> StateProof {
        use blockmatrix::proof_of_state::proof_of_state_integration::{
            SpaceProof, StakeProof, TimeProof, WorkProof,
        };
        use std::time::Duration;

        // Authorization (WHO): a bound "builtin" identity, no magnitude.
        let stake = StakeProof::new("builtin".to_string(), "builtin".to_string());
        let space = SpaceProof::new("builtin".to_string(), "/builtin".to_string(), 0);
        // WHAT: BLAKE3 hash of the built-in registration work.
        let work = WorkProof::from_work("builtin".to_string(), "builtin".to_string(), b"builtin");
        let time = TimeProof::new(Duration::from_secs(0));
        StateProof::new(stake, time, space, work)
    }

    /// Register a type, or a new version of one this registry knows.
    ///
    /// With a chain attached, a name's first registration is the genesis of the
    /// type's own chain and every later one its successor; nothing is recorded
    /// in memory that the chain did not take. Without a chain a name can be
    /// registered once.
    pub async fn register_type(&self, type_def: AssetTypeDefinition) -> Result<AssetRegistration> {
        let _one_at_a_time = self.registering.lock().await;
        self.register_in_turn(type_def).await
    }

    /// [`Self::register_type`] for a caller that holds `registering`.
    pub(super) async fn register_in_turn(
        &self,
        type_def: AssetTypeDefinition,
    ) -> Result<AssetRegistration> {
        if self.trust_policy.require_state_proof {
            self.validate_state_proof(&type_def.state_proof)?;
        }
        super::payload_check::compile(&type_def.schema)?;

        if let Ok(genesis) = self.find_type(&type_def.type_name).await {
            anyhow::ensure!(
                self.chain.is_some(),
                "Type '{}' already registered",
                type_def.type_name
            );
            return self.append_version(type_def, genesis).await;
        }
        anyhow::ensure!(
            self.index.read().await.len() < self.config.max_entries,
            "Registry capacity exceeded"
        );
        if self.chain.is_some() {
            self.write_genesis_on_chain(&type_def).await?;
        }
        let asset_id = type_def.asset_id.clone();
        tracing::info!("Registered asset type: {}", type_def.type_name);
        self.record(type_def).await?;
        Ok(asset_id)
    }

    /// Hold `type_def` in memory as the newest version of its name.
    pub(crate) async fn record(&self, type_def: AssetTypeDefinition) -> Result<()> {
        let name = type_def.type_name.clone();
        let hash = TypeRegistration::of(&type_def)?.type_hash;
        {
            let mut versions = self.versions.write().await;
            // A peer's type must not take the place of ours with the same schema.
            if name.contains(PUBLISHER_MARK) {
                versions.entry(hash).or_insert_with(|| type_def.clone());
            } else {
                versions.insert(hash, type_def.clone());
            }
        }
        self.index
            .write()
            .await
            .insert(name.clone(), type_def.asset_id.clone());
        self.type_definitions.write().await.insert(name, type_def);
        Ok(())
    }

    /// Find asset type by name
    pub async fn find_type(&self, name: &str) -> Result<AssetRegistration> {
        let index = self.index.read().await;
        index
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Type '{name}' not found"))
    }

    /// List all registered types
    pub async fn list_types(&self) -> Result<Vec<String>> {
        let index = self.index.read().await;
        let types: Vec<String> = index.keys().cloned().collect();
        Ok(types)
    }

    /// Get registry statistics
    pub async fn get_statistics(&self) -> RegistryStatistics {
        let index = self.index.read().await;
        RegistryStatistics {
            total_types: index.len(),
            registry_id: self.registry_id.to_string(),
            privacy_level: format!("{:?}", self.privacy),
        }
    }

    /// Validate Proof of State
    fn validate_state_proof(&self, proof: &StateProof) -> Result<()> {
        // Basic validation
        if !proof.validate() {
            return Err(anyhow::anyhow!("Proof of State validation failed"));
        }

        // CANONICAL MODEL: PoStake is authorization (WHO), never a magnitude.
        // Registration requires a bound authorization identity, not a stake
        // amount.
        if proof.stake_proof.stake_holder_id.is_empty() {
            return Err(anyhow::anyhow!(
                "Registration requires a bound authorization identity (WHO)"
            ));
        }

        Ok(())
    }

    /// The newest version of the type called `name`.
    ///
    /// A type that a peer published is called `name@<node id>`; the plain name
    /// finds it as long as no other type has that name.
    pub async fn lookup_type(&self, name: &str) -> Option<TypeRegistration> {
        let definition = self.get_type_definition(name).await?;
        TypeRegistration::of(&definition).ok()
    }

    /// Look up a type registration by its content-addressed hash.
    pub async fn lookup_type_by_hash(&self, hash: &str) -> Option<TypeRegistration> {
        TypeRegistration::of(&self.version(hash).await?).ok()
    }

    /// The version of a type whose schema has this hash.
    pub async fn version(&self, hash: &str) -> Option<AssetTypeDefinition> {
        self.versions.read().await.get(hash).cloned()
    }

    /// List all type registrations.
    pub async fn list_type_registrations(&self) -> Vec<TypeRegistration> {
        let versions = self.versions.read().await;
        let registrations = versions.values().map(TypeRegistration::of);
        registrations.filter_map(Result::ok).collect()
    }

    /// This node's own type called `name`, never a peer's.
    pub(super) async fn own_definition(&self, name: &str) -> Option<AssetTypeDefinition> {
        self.type_definitions.read().await.get(name).cloned()
    }

    /// Get a type definition by name
    pub async fn get_type_definition(&self, name: &str) -> Option<AssetTypeDefinition> {
        let defs = self.type_definitions.read().await;
        if let Some(found) = defs.get(name) {
            return Some(found.clone());
        }
        // This node's own types are held by their plain name.
        if let Some((plain, publisher)) = name.split_once(PUBLISHER_MARK) {
            let own = defs.get(plain)?;
            return (own.metadata.author.as_deref() == Some(publisher)).then(|| own.clone());
        }
        let mut published = defs.iter().filter(|(full_name, _)| {
            full_name
                .split_once(PUBLISHER_MARK)
                .is_some_and(|(plain, _)| plain == name)
        });
        match (published.next(), published.next()) {
            (Some((_, only)), None) => Some(only.clone()),
            _ => None,
        }
    }

    /// Get registry ID
    pub fn registry_id(&self) -> &AssetRegistration {
        &self.registry_id
    }

    /// Get privacy level
    pub fn privacy_level(&self) -> &PrivacyMode {
        &self.privacy
    }
}

/// Registry statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryStatistics {
    /// Total registered types
    pub total_types: usize,

    /// Registry asset ID
    pub registry_id: String,

    /// Privacy level
    pub privacy_level: String,
}

#[cfg(test)]
#[path = "tests/catalog_registry.rs"]
mod tests;
