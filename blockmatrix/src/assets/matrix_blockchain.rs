// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! HyperMesh Matrix Chain Architecture
//!
//! Sovereign blockchains per asset and entity with cross-chain validation.
//! In HyperMesh, assets have blockchains (the car-title model), carried across
//! participating entities (DMV, Dealer, Insurance, Bank, Manufacturer, etc.)
//! while nodes maintain BlockMatrix indices that they cache, validate, and sign.

pub use super::asset_record::{AssetRecordType, HyperMeshAssetRecord};
use crate::assets::core::asset_id::AssetRegistration;
use crate::proof_of_state::StateProof;
use hypermesh_lib::PrivacyMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

/// Blockchain-specific matrix coordinate with geographic/organizational dimensions.
/// Unlike hypermesh_lib::MatrixCoordinate (simple x,y,z integers), this type captures
/// rich entity metadata for cross-chain validation scenarios.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockchainMatrixCoordinate {
    /// Geographic location dimension
    pub geographic: GeographicDimension,
    /// Organizational hierarchy dimension
    pub organizational: OrganizationalDimension,
    /// Access level for permissions
    pub access_level: AccessLevel,
    /// Temporal coordination index
    pub temporal_index: u64,
    /// Unique node identifier
    pub node_id: String,
    /// Cell hash for verification
    pub cell_hash: [u8; 32],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeographicDimension {
    /// Geographic region (e.g., "north-america", "europe")
    pub region: String,
    /// Country code (e.g., "US", "CA", "DE")
    pub country: String,
    /// State/province code
    pub state_province: String,
    /// City/locality
    pub locality: String,
    /// Latitude for precise positioning
    pub latitude: f64,
    /// Longitude for precise positioning
    pub longitude: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrganizationalDimension {
    /// Network domain (e.g., "honda.hypermesh.online")
    pub network_id: String,
    /// Division within organization (e.g., "manufacturing")
    pub division_id: String,
    /// Department within division (e.g., "assembly-line-01")
    pub department_id: String,
    /// Unit within department (e.g., "robot-arm-42")
    pub unit_id: String,
    /// Hierarchy level (0=network, 1=division, 2=dept, 3=unit)
    pub hierarchy_level: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AccessLevel {
    /// Public data accessible to all networks
    Public,
    /// Private data within organization only
    Private,
    /// Federated sharing with trusted partners
    Federated,
    /// Peer-to-peer sharing with verified peers
    P2P,
    /// Administrative access for network operators
    Administrative,
}

/// Individual entity blockchain following Proof of State patterns
#[derive(Clone, Serialize, Deserialize)]
pub struct EntityBlockchain {
    /// Entity configuration
    pub config: EntityConfig,
    /// Blockchain for this entity
    pub chain: Vec<EntityBlock>,
    /// Pending transactions
    pub pending_transactions: Vec<EntityBlockData>,
    /// Known neighbor entities and their coordinates
    pub neighbor_entities: HashMap<String, BlockchainMatrixCoordinate>,
    /// Last validated block index
    pub last_validated_index: u64,
    /// Current chain state hash
    pub chain_state_hash: [u8; 32],
    /// Cross-chain validation cache
    pub validation_cache: HashMap<String, CrossChainValidationResult>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EntityConfig {
    /// Entity network domain (e.g., "dmv.hypermesh.online")
    pub network_domain: String,
    /// Entity type (DMV, Dealer, Insurance, Bank, Manufacturer, etc.)
    pub entity_type: EntityType,
    /// Matrix position of this entity
    pub matrix_coordinate: BlockchainMatrixCoordinate,
    /// Privacy policies for cross-chain sharing
    pub privacy_policies: PrivacyPolicyConfig,
    /// Trusted partner entities for federated validation
    pub trusted_partners: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum EntityType {
    /// Department of Motor Vehicles
    DMV,
    /// Vehicle dealer/retailer
    Dealer,
    /// Insurance company
    Insurance,
    /// Financial institution/bank
    Bank,
    /// Vehicle manufacturer
    Manufacturer,
    /// Logistics/shipping company
    Logistics,
    /// User/individual
    User,
    /// Generic organization
    Organization(String),
}

/// Entity-specific blockchain block
#[derive(Clone, Serialize, Deserialize)]
pub struct EntityBlock {
    /// Block index in entity's chain
    pub index: u64,
    /// Previous block hash
    pub previous_hash: [u8; 32],
    /// Block creation timestamp
    pub timestamp: SystemTime,
    /// Block data specific to this entity
    pub data: EntityBlockData,
    /// State proof for this block
    pub state_proof: StateProof,
    /// Block hash
    pub hash: [u8; 32],
    /// Entity signature
    pub entity_signature: Vec<u8>,
}

/// Block data for entity-specific operations
#[derive(Clone, Serialize, Deserialize)]
pub enum EntityBlockData {
    /// Genesis block for entity chain
    Genesis {
        entity_info: EntityInfo,
        initial_policies: PrivacyPolicyConfig,
    },
    /// Asset record on entity chain
    AssetRecord(HyperMeshAssetRecord),
    /// Cross-chain validation request
    CrossChainValidation {
        target_entity: String,
        validation_request: ValidationRequest,
        public_response: Option<PublicValidationResponse>,
    },
    /// Entity policy update
    PolicyUpdate {
        policy_type: String,
        policy_data: Vec<u8>,
        effective_date: SystemTime,
    },
    /// Private entity operation (encrypted)
    PrivateOperation {
        operation_type: String,
        encrypted_data: Vec<u8>,
        public_confirmation: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EntityInfo {
    pub name: String,
    pub entity_type: EntityType,
    pub registration_info: HashMap<String, String>,
    pub public_keys: HashMap<String, Vec<u8>>,
    pub service_endpoints: Vec<String>,
}

/// Privacy policy configuration for cross-chain interactions
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacyPolicyConfig {
    /// Fields that can be publicly validated
    pub public_fields: Vec<String>,
    /// Fields that can be shared with federated partners
    pub federated_fields: HashMap<String, Vec<String>>, // partner -> fields
    /// Fields that require zero-knowledge proofs
    pub zk_proof_fields: Vec<String>,
    /// Default privacy level for new assets
    pub default_privacy_level: PrivacyMode,
}

/// Cross-chain validation request
#[derive(Clone, Serialize, Deserialize)]
pub struct ValidationRequest {
    /// Asset identifier to validate
    pub asset_id: AssetRegistration,
    /// Fields being requested for validation
    pub requested_fields: Vec<String>,
    /// Type of validation needed
    pub validation_type: ValidationType,
    /// Requesting entity information
    pub requester: EntityIdentifier,
    /// Proof requirements
    pub proof_requirements: Vec<ProofRequirement>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum ValidationType {
    /// Simple existence check
    Existence,
    /// Property validation with specific values
    PropertyValidation {
        field: String,
        expected_value: ValidationValue,
    },
    /// Zero-knowledge proof validation
    ZKProof { statement: ZKStatement },
    /// Multi-field validation
    MultiField {
        required_fields: Vec<String>,
        optional_fields: Vec<String>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub enum ValidationValue {
    String(String),
    Number(f64),
    Boolean(bool),
    Range { min: f64, max: f64 },
    GreaterThan(f64),
    LessThan(f64),
}

#[derive(Clone, Serialize, Deserialize)]
pub enum ZKStatement {
    GreaterThan { field: String, threshold: f64 },
    LessThan { field: String, threshold: f64 },
    InRange { field: String, min: f64, max: f64 },
    EqualTo { field: String, value: String },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EntityIdentifier {
    pub network_domain: String,
    pub entity_type: EntityType,
    pub certificate_fingerprint: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum ProofRequirement {
    StateProof,
    DigitalSignature,
    ZeroKnowledgeProof,
    TimestampProof,
}

/// Response to cross-chain validation (public only)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicValidationResponse {
    /// Validation result
    pub validation_result: ValidationResult,
    /// Public confirmations that can be shared
    pub public_confirmations: HashMap<String, String>,
    /// Proof that validation was performed correctly
    pub validation_proof: Vec<u8>,
    /// Timestamp of validation
    pub validated_at: SystemTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ValidationResult {
    /// Validation successful
    Valid,
    /// Validation failed
    Invalid { reason: String },
    /// Partial validation (some fields valid, some not)
    Partial { valid_fields: Vec<String> },
    /// Insufficient permissions for validation
    Unauthorized,
}

/// Cached cross-chain validation result
#[derive(Clone, Serialize, Deserialize)]
pub struct CrossChainValidationResult {
    pub request: ValidationRequest,
    pub response: PublicValidationResponse,
    pub cached_at: SystemTime,
    pub expires_at: SystemTime,
}

impl EntityBlockchain {
    /// Create new entity blockchain
    pub fn new(config: EntityConfig) -> Self {
        let genesis_data = EntityBlockData::Genesis {
            entity_info: EntityInfo {
                name: config.network_domain.clone(),
                entity_type: config.entity_type.clone(),
                registration_info: HashMap::new(),
                public_keys: HashMap::new(),
                service_endpoints: vec![],
            },
            initial_policies: config.privacy_policies.clone(),
        };

        // Create genesis block (would have real state proof in production)
        let genesis_block = EntityBlock {
            index: 0,
            previous_hash: [0u8; 32],
            timestamp: SystemTime::now(),
            data: genesis_data,
            state_proof: StateProof::new(
                // TODO: Generate real state proofs
                // Order: StakeProof, TimeProof, SpaceProof, WorkProof
                crate::proof_of_state::proof::StakeProof::new(
                    config.network_domain.clone(),
                    "genesis-node".to_string(),
                ),
                crate::proof_of_state::proof::TimeProof::new(Duration::from_secs(0)),
                crate::proof_of_state::proof::SpaceProof::new(
                    "genesis-node".to_string(),
                    "/genesis".to_string(),
                    0,
                ),
                crate::proof_of_state::proof::WorkProof::new(
                    "genesis-owner".to_string(),
                    "genesis-workload".to_string(),
                    *blake3::hash(
                        format!(
                            "{}:{}",
                            "genesis-owner".to_string(),
                            "genesis-workload".to_string()
                        )
                        .as_bytes(),
                    )
                    .as_bytes(),
                ),
            ),
            hash: [0u8; 32], // Would be calculated
            entity_signature: vec![],
        };

        Self {
            config,
            chain: vec![genesis_block],
            pending_transactions: vec![],
            neighbor_entities: HashMap::new(),
            last_validated_index: 0,
            chain_state_hash: [0u8; 32],
            validation_cache: HashMap::new(),
        }
    }

    /// Add asset record to entity's private chain
    pub async fn add_asset_record(
        &mut self,
        asset_record: HyperMeshAssetRecord,
        state_proof: StateProof,
    ) -> Result<u64, String> {
        // Validate state proof
        if !state_proof.validate() {
            return Err("Invalid state proof".to_string());
        }

        // Create new block
        let block_index = self.chain.len() as u64;
        let previous_hash = self
            .chain
            .last()
            .ok_or_else(|| "Cannot add block to empty chain - genesis block missing".to_string())?
            .hash;

        let block = EntityBlock {
            index: block_index,
            previous_hash,
            timestamp: SystemTime::now(),
            data: EntityBlockData::AssetRecord(asset_record),
            state_proof,
            hash: [0u8; 32],          // Would be calculated properly
            entity_signature: vec![], // Would be signed by entity
        };

        self.chain.push(block);
        self.last_validated_index = block_index;

        Ok(block_index)
    }

    /// Validate asset across another entity's chain
    pub async fn cross_chain_validate(
        &self,
        target_entity: &str,
        validation_request: ValidationRequest,
    ) -> Result<PublicValidationResponse, String> {
        // Check if target entity is in our network
        if !self.neighbor_entities.contains_key(target_entity) {
            return Err(format!("Unknown target entity: {target_entity}"));
        }

        // Check cache first
        let cache_key = format!(
            "{}:{}",
            target_entity,
            serde_json::to_string(&validation_request).unwrap_or_default()
        );
        if let Some(cached_result) = self.validation_cache.get(&cache_key) {
            if cached_result.expires_at > SystemTime::now() {
                return Ok(cached_result.response.clone());
            }
        }

        // TODO: Actual cross-chain validation implementation
        // This would involve:
        // 1. Sending validation request to target entity
        // 2. Target entity checking their chain privately
        // 3. Target entity returning only public confirmations
        // 4. Verification of the response proof

        Ok(PublicValidationResponse {
            validation_result: ValidationResult::Valid,
            public_confirmations: HashMap::new(),
            validation_proof: vec![],
            validated_at: SystemTime::now(),
        })
    }

    /// Get public asset information that can be shared
    pub fn get_public_asset_info(
        &self,
        asset_id: &AssetRegistration,
    ) -> Option<HashMap<String, String>> {
        for block in &self.chain {
            if let EntityBlockData::AssetRecord(record) = &block.data {
                if record.asset_id == *asset_id {
                    // Only return fields marked as public in privacy policy
                    let mut public_info = HashMap::new();

                    for field in &self.config.privacy_policies.public_fields {
                        match field.as_str() {
                            "asset_type" => {
                                if let Some(asset_type) = record.asset_id.asset_type() {
                                    public_info.insert(
                                        "asset_type".to_string(),
                                        format!("{asset_type:?}"),
                                    );
                                }
                            }
                            "record_type" => {
                                public_info.insert(
                                    "record_type".to_string(),
                                    record.record_type.to_string(),
                                );
                            }
                            "timestamp" => {
                                public_info.insert(
                                    "timestamp".to_string(),
                                    format!("{:?}", record.timestamp),
                                );
                            }
                            "privacy_level" => {
                                public_info.insert(
                                    "privacy_level".to_string(),
                                    format!("{:?}", record.privacy_level),
                                );
                            }
                            _ => {
                                // Custom field handling would go here
                            }
                        }
                    }

                    return Some(public_info);
                }
            }
        }
        None
    }

    /// Add trusted partner entity
    pub fn add_trusted_partner(
        &mut self,
        partner_domain: String,
        coordinate: BlockchainMatrixCoordinate,
    ) {
        self.neighbor_entities
            .insert(partner_domain.clone(), coordinate);
        if !self.config.trusted_partners.contains(&partner_domain) {
            self.config.trusted_partners.push(partner_domain);
        }
    }
}

/// Matrix blockchain manager for managing multiple entity chains
pub struct MatrixBlockchainManager {
    /// All entity blockchains in the matrix
    entity_chains: HashMap<String, EntityBlockchain>,
    /// Matrix routing table
    routing_table: HashMap<String, BlockchainMatrixCoordinate>,
    /// Cross-chain validation protocols
    _validation_protocols: HashMap<String, ValidationProtocol>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ValidationProtocol {
    pub protocol_name: String,
    pub supported_entity_types: Vec<EntityType>,
    pub validation_rules: Vec<ValidationRule>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ValidationRule {
    pub rule_name: String,
    pub source_entity: EntityType,
    pub target_entity: EntityType,
    pub required_fields: Vec<String>,
    pub validation_logic: String, // Could be more sophisticated
}

impl Default for MatrixBlockchainManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MatrixBlockchainManager {
    pub fn new() -> Self {
        Self {
            entity_chains: HashMap::new(),
            routing_table: HashMap::new(),
            _validation_protocols: HashMap::new(),
        }
    }

    /// Register new entity in the matrix
    pub fn register_entity(&mut self, config: EntityConfig) -> anyhow::Result<()> {
        let domain = config.network_domain.clone();
        let coordinate = config.matrix_coordinate.clone();

        let blockchain = EntityBlockchain::new(config);

        self.entity_chains.insert(domain.clone(), blockchain);
        self.routing_table.insert(domain, coordinate);

        Ok(())
    }

    /// Perform multi-entity validation (e.g., car buying scenario)
    pub async fn multi_entity_validation(
        &self,
        asset_id: AssetRegistration,
        validation_chain: Vec<String>, // e.g., ["honda.hypermesh.online", "dealer.hypermesh.online", "bank.hypermesh.online"]
    ) -> Result<HashMap<String, PublicValidationResponse>, String> {
        let mut results = HashMap::new();

        for entity_domain in validation_chain {
            if let Some(entity_chain) = self.entity_chains.get(&entity_domain) {
                if let Some(public_info) = entity_chain.get_public_asset_info(&asset_id) {
                    let response = PublicValidationResponse {
                        validation_result: ValidationResult::Valid,
                        public_confirmations: public_info,
                        validation_proof: vec![], // Would contain cryptographic proof
                        validated_at: SystemTime::now(),
                    };
                    results.insert(entity_domain, response);
                }
            }
        }

        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matrix_coordinate_creation() {
        let coordinate = BlockchainMatrixCoordinate {
            geographic: GeographicDimension {
                region: "north-america".to_string(),
                country: "US".to_string(),
                state_province: "CA".to_string(),
                locality: "San Francisco".to_string(),
                latitude: 37.7749,
                longitude: -122.4194,
            },
            organizational: OrganizationalDimension {
                network_id: "dmv.hypermesh.online".to_string(),
                division_id: "registration".to_string(),
                department_id: "vehicle-services".to_string(),
                unit_id: "station-01".to_string(),
                hierarchy_level: 3,
            },
            access_level: AccessLevel::Administrative,
            temporal_index: 1000,
            node_id: "dmv-sf-01".to_string(),
            cell_hash: [0u8; 32],
        };

        assert_eq!(coordinate.geographic.country, "US");
        assert_eq!(coordinate.organizational.network_id, "dmv.hypermesh.online");
        assert_eq!(coordinate.organizational.hierarchy_level, 3);
    }

    #[test]
    fn test_entity_blockchain_creation() {
        let config = EntityConfig {
            network_domain: "honda.hypermesh.online".to_string(),
            entity_type: EntityType::Manufacturer,
            matrix_coordinate: BlockchainMatrixCoordinate {
                geographic: GeographicDimension {
                    region: "north-america".to_string(),
                    country: "US".to_string(),
                    state_province: "OH".to_string(),
                    locality: "Marysville".to_string(),
                    latitude: 40.2314,
                    longitude: -83.3677,
                },
                organizational: OrganizationalDimension {
                    network_id: "honda.hypermesh.online".to_string(),
                    division_id: "manufacturing".to_string(),
                    department_id: "assembly".to_string(),
                    unit_id: "line-a".to_string(),
                    hierarchy_level: 3,
                },
                access_level: AccessLevel::Administrative,
                temporal_index: 0,
                node_id: "honda-marysville".to_string(),
                cell_hash: [0u8; 32],
            },
            privacy_policies: PrivacyPolicyConfig {
                public_fields: vec!["asset_type".to_string(), "vin".to_string()],
                federated_fields: HashMap::new(),
                zk_proof_fields: vec!["manufacturing_cost".to_string()],
                default_privacy_level: PrivacyMode::PRIVATE,
            },
            trusted_partners: vec!["dealer.hypermesh.online".to_string()],
        };

        let blockchain = EntityBlockchain::new(config);

        assert_eq!(blockchain.chain.len(), 1); // Genesis block
        assert_eq!(blockchain.config.network_domain, "honda.hypermesh.online");
        assert!(matches!(
            blockchain.config.entity_type,
            EntityType::Manufacturer
        ));
    }

    #[test]
    fn test_matrix_manager() {
        let mut manager = MatrixBlockchainManager::new();

        let dmv_config = EntityConfig {
            network_domain: "dmv.hypermesh.online".to_string(),
            entity_type: EntityType::DMV,
            matrix_coordinate: BlockchainMatrixCoordinate {
                geographic: GeographicDimension {
                    region: "north-america".to_string(),
                    country: "US".to_string(),
                    state_province: "CA".to_string(),
                    locality: "Sacramento".to_string(),
                    latitude: 38.5767,
                    longitude: -121.4934,
                },
                organizational: OrganizationalDimension {
                    network_id: "dmv.hypermesh.online".to_string(),
                    division_id: "vehicle-registration".to_string(),
                    department_id: "registration".to_string(),
                    unit_id: "main-office".to_string(),
                    hierarchy_level: 3,
                },
                access_level: AccessLevel::Administrative,
                temporal_index: 0,
                node_id: "dmv-ca-main".to_string(),
                cell_hash: [0u8; 32],
            },
            privacy_policies: PrivacyPolicyConfig {
                public_fields: vec!["registration_status".to_string()],
                federated_fields: HashMap::new(),
                zk_proof_fields: vec![],
                default_privacy_level: PrivacyMode::PUBLIC,
            },
            trusted_partners: vec![],
        };

        assert!(manager.register_entity(dmv_config).is_ok());
        assert!(manager.entity_chains.contains_key("dmv.hypermesh.online"));
        assert!(manager.routing_table.contains_key("dmv.hypermesh.online"));
    }
}
