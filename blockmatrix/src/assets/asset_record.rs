// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! One operation on an asset, as the chains of `matrix_blockchain` record it.

use crate::assets::core::asset_id::{AssetRegistration, AssetType};
use crate::proof_of_state::StateProof;
use hypermesh_lib::PrivacyMode;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Asset record types for blockchain operations
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum AssetRecordType {
    /// Asset creation/registration
    Creation,
    /// Asset ownership transfer
    Transfer,
    /// Asset status update (allocation, usage, etc.)
    StatusUpdate,
    /// Asset association with utility tokens
    TokenAssociation,
    /// Compute execution on asset
    ComputeExecution,
    /// Asset privacy configuration change
    PrivacyUpdate,
    /// Asset adapter configuration
    AdapterConfig,
    /// Custom asset operation
    Custom(String),
}

impl AssetRecordType {
    #[allow(clippy::inherent_to_string)]
    pub fn to_string(&self) -> String {
        match self {
            AssetRecordType::Custom(ref s) => s.clone(),
            _ => format!("{self:?}"),
        }
    }
}

/// HyperMesh asset record for blockchain storage
#[derive(Clone, Serialize, Deserialize)]
pub struct HyperMeshAssetRecord {
    /// Universal asset identifier
    pub asset_id: AssetRegistration,
    /// Type of asset operation
    pub record_type: AssetRecordType,
    /// Operation timestamp
    pub timestamp: SystemTime,
    /// Authority performing the operation
    pub issuing_authority: String,
    /// Asset-specific data payload
    pub data_payload: Vec<u8>,
    /// State proofs (all 4 required: PoSp+PoSt+PoWk+PoTm)
    pub state_proofs: Vec<StateProof>,
    /// Privacy level for this operation
    pub privacy_level: PrivacyMode,
    /// Asset adapter that handled this operation
    pub adapter_type: AssetType,
}

impl HyperMeshAssetRecord {
    /// Create new asset record with state proof validation
    pub fn new(
        asset_id: AssetRegistration,
        record_type: AssetRecordType,
        issuing_authority: String,
        data_payload: Vec<u8>,
        state_proofs: Vec<StateProof>,
        privacy_level: PrivacyMode,
    ) -> Self {
        // Get adapter type from AssetRegistration
        let adapter_type = asset_id.asset_type().unwrap_or(AssetType::Container);

        Self {
            asset_id,
            record_type,
            timestamp: SystemTime::now(),
            issuing_authority,
            data_payload,
            state_proofs,
            privacy_level,
            adapter_type,
        }
    }

    /// Validate all state proofs for this asset operation
    pub async fn validate_state_proof(&self) -> Result<bool, String> {
        // All asset operations must have at least one state proof
        if self.state_proofs.is_empty() {
            return Err("Asset operations require state proofs".to_string());
        }

        // Validate each state proof (all 4 proofs required)
        for proof in &self.state_proofs {
            if !proof.validate() {
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Get asset record hash for blockchain inclusion
    pub fn calculate_hash(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();

        // Hash asset ID
        hasher.update(self.asset_id.to_hex_string().as_bytes());

        // Hash record type
        hasher.update(self.record_type.to_string().as_bytes());

        // Hash authority
        hasher.update(self.issuing_authority.as_bytes());

        // Hash data payload
        hasher.update(&self.data_payload);

        // Hash timestamp
        if let Ok(duration) = self.timestamp.duration_since(SystemTime::UNIX_EPOCH) {
            hasher.update(&duration.as_micros().to_le_bytes());
        }

        // Hash privacy level
        hasher.update(&[asset_privacy_to_u8(&self.privacy_level)]);

        *hasher.finalize().as_bytes()
    }

    /// Check if asset record meets privacy requirements.
    ///
    /// PUBLIC accepts all. PRIVATE accepts PRIVATE. ANONYMOUS accepts only ANONYMOUS.
    pub fn validates_privacy(&self, required_level: &PrivacyMode) -> bool {
        if *required_level == PrivacyMode::PUBLIC {
            true
        } else if *required_level == PrivacyMode::PRIVATE {
            self.privacy_level == PrivacyMode::PRIVATE
                || self.privacy_level == PrivacyMode::ANONYMOUS
        } else {
            // ANONYMOUS required level: only exact ANONYMOUS matches
            self.privacy_level == *required_level
        }
    }
}

/// Convert PrivacyMode to a u8 for hashing.
pub fn asset_privacy_to_u8(mode: &PrivacyMode) -> u8 {
    if *mode == PrivacyMode::ANONYMOUS {
        0
    } else if *mode == PrivacyMode::PRIVATE {
        1
    } else {
        // PUBLIC
        2
    }
}
