// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Asset Type Definition System
//!
//! Defines asset types (schemas, validation rules) that are themselves BlockMatrix Assets.
//! This module provides the registry layer over BlockMatrix's core asset system.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

// Import BlockMatrix asset types directly
use blockmatrix::assets::core::{AssetCategory, AssetData, NetworkScope, NodeFingerprint};
use blockmatrix::assets::{AssetRegistration, StateProof};
use hypermesh_lib::ContentHash;

/// Asset Type Definition - defines schema and validation for a type of asset
///
/// This itself IS a BlockMatrix Asset
/// Examples: "Vehicle", "CarInsurance", "HealthRecord", "LoanAgreement"
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetTypeDefinition {
    /// Unique asset ID (this type definition is an asset)
    pub asset_id: AssetRegistration,

    /// Type name (e.g., "Vehicle", "CarInsurance")
    pub type_name: String,

    /// JSON schema defining the structure
    pub schema: JsonValue,

    /// Execution templates (references to contract/script assets)
    pub execution_templates: Vec<AssetRegistration>,

    /// Dependencies on other type definitions, referenced by their canonical
    /// content hash (BLAKE3 of the dependency typedef's schema bytes).
    ///
    /// This is the type-level dependency declaration — pure type-system layer,
    /// NOT data-payload scanning. The schema-content scanner can additionally
    /// surface embedded BLAKE3 references inside the schema body itself; both
    /// streams are unioned by `CatalogRegistry::resolve_dependencies`.
    pub dependencies: Vec<ContentHash>,

    /// Proof of State (all four: PoSp/PoSt/PoWk/PoTm)
    pub state_proof: StateProof,

    /// Metadata
    pub metadata: TypeMetadata,

    /// Canonical asset kind (UserDefined with type_name + schema hash).
    pub asset_kind: hypermesh_lib::AssetKind,
}

impl AssetTypeDefinition {
    /// Whether a publisher gave the same for both.
    pub(super) fn says_the_same_as(&self, other: &Self) -> bool {
        let (ours, theirs) = (&self.metadata, &other.metadata);
        self.type_name == other.type_name
            && self.schema == other.schema
            && self.dependencies == other.dependencies
            && ours.version == theirs.version
            && ours.description == theirs.description
            && ours.tags == theirs.tags
            && ours.license == theirs.license
    }
}

/// Type metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeMetadata {
    /// Type version (semantic versioning)
    pub version: String,

    /// Author/creator
    pub author: Option<String>,

    /// Description
    pub description: Option<String>,

    /// Tags for categorization
    pub tags: Vec<String>,

    /// Creation timestamp
    pub created_at: chrono::DateTime<chrono::Utc>,

    /// Last update timestamp
    pub updated_at: chrono::DateTime<chrono::Utc>,

    /// License information
    pub license: Option<String>,

    /// Number of published versions (for scoring)
    #[serde(default)]
    pub version_count: u32,
}

impl AssetTypeDefinition {
    /// A type is one asset however many versions it has, so its identity is its
    /// name and scope, not its schema.
    fn registration(type_name: &str, scope: NetworkScope) -> AssetRegistration {
        let data = AssetData {
            config: type_name.as_bytes().to_vec(),
            definition: b"catalog_asset_type".to_vec(),
            metadata: b"{}".to_vec(),
        };
        AssetRegistration::from_asset_data(&data, scope, AssetCategory::type_definition())
    }

    /// Create a new asset type definition
    pub fn new(type_name: String, schema: JsonValue, state_proof: StateProof) -> Self {
        let asset_id = Self::registration(&type_name, NetworkScope::Global);

        // Compute UserAssetKind hash from type_name + schema (BLAKE3)
        let mut kind_hasher = blake3::Hasher::new();
        kind_hasher.update(type_name.as_bytes());
        kind_hasher.update(&serde_json::to_vec(&schema).unwrap_or_default());
        let hash_bytes: [u8; 32] = *kind_hasher.finalize().as_bytes();

        let asset_kind = hypermesh_lib::AssetKind::UserDefined(hypermesh_lib::UserAssetKind {
            type_name: type_name.clone(),
            type_hash: hypermesh_lib::ContentHash::from_bytes(hash_bytes),
        });

        Self {
            asset_id,
            type_name,
            schema,
            execution_templates: Vec::new(),
            dependencies: Vec::new(),
            state_proof,
            metadata: TypeMetadata {
                version: "1.0.0".to_string(),
                author: None,
                description: None,
                tags: Vec::new(),
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
                license: None,
                version_count: 1,
            },
            asset_kind,
        }
    }

    /// The same definition, published by `node`: two nodes may each publish a
    /// type of this name, and they are two assets.
    pub fn published_by(mut self, node: NodeFingerprint) -> Self {
        self.metadata.author = Some(hex::encode(node.0));
        self.asset_id = Self::registration(&self.type_name, NetworkScope::Private(node));
        self
    }

    /// Add a dependency by its content-addressed typedef hash.
    pub fn add_dependency(&mut self, dependency: ContentHash) {
        self.dependencies.push(dependency);
        self.metadata.updated_at = chrono::Utc::now();
    }

    /// Add execution template
    pub fn add_execution_template(&mut self, template_id: AssetRegistration) {
        self.execution_templates.push(template_id);
        self.metadata.updated_at = chrono::Utc::now();
    }

    /// Whether `instance_data` is a value of this type.
    pub fn validate_instance(&self, instance_data: &JsonValue) -> Result<TypeValidationResult> {
        let errors = super::payload_check::problems(&self.schema, instance_data)?;
        Ok(TypeValidationResult {
            valid: errors.is_empty(),
            errors,
        })
    }

    /// Convert to storage format (JSON)
    pub fn to_storage_format(&self) -> Result<Vec<u8>> {
        let json = serde_json::to_vec_pretty(self)?;
        Ok(json)
    }

    /// Load from storage format (JSON)
    pub fn from_storage_format(data: &[u8]) -> Result<Self> {
        let type_def = serde_json::from_slice(data)?;
        Ok(type_def)
    }
}

/// Result of validating an instance against an asset type definition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeValidationResult {
    /// Whether validation passed
    pub valid: bool,

    /// Validation errors (empty if valid)
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn create_test_state_proof() -> StateProof {
        use blockmatrix::proof_of_state::proof_of_state_integration::{
            SpaceProof, StakeProof, TimeProof, WorkProof,
        };
        use std::time::Duration;

        let stake_proof = StakeProof::new("test-holder".to_string(), "test-id".to_string());
        let space_proof = SpaceProof::new("test-node".to_string(), "/test".to_string(), 1024);
        let work_proof = WorkProof::from_work(
            "test-owner".to_string(),
            "test-workload".to_string(),
            b"work",
        );
        let time_proof = TimeProof::new(Duration::from_secs(10));

        StateProof::new(stake_proof, time_proof, space_proof, work_proof)
    }

    #[test]
    fn test_create_asset_type_definition() {
        let schema = json!({
            "type": "object",
            "properties": {
                "vin": { "type": "string" },
                "make": { "type": "string" },
                "model": { "type": "string" },
                "year": { "type": "integer" }
            },
            "required": ["vin", "make", "model", "year"]
        });

        let state_proof = create_test_state_proof();
        let type_def = AssetTypeDefinition::new("Vehicle".to_string(), schema, state_proof);

        assert_eq!(type_def.type_name, "Vehicle");
        // asset_type is a method on AssetRegistration, not a field
        // We can't compare AssetType here without importing blockmatrix types
        // Just verify the asset_id exists
        assert!(!type_def.asset_id.to_string().is_empty());
    }

    #[test]
    fn test_validate_instance() {
        let schema = json!({
            "type": "object",
            "properties": {
                "vin": { "type": "string" }
            }
        });

        let state_proof = create_test_state_proof();
        let type_def = AssetTypeDefinition::new("Vehicle".to_string(), schema, state_proof);

        let instance = json!({
            "vin": "1HGBH41JXMN109186",
            "make": "Honda",
            "model": "Accord"
        });

        let result = type_def
            .validate_instance(&instance)
            .expect("test: validation");
        assert!(result.valid);
    }
}
