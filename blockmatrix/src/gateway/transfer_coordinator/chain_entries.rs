// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The entries a transfer leaves on the chain.

use hypermesh_lib::{AssetId, BlockchainScope};
use trustchain::proof_of_state::StateProof;

use super::TransferCoordinator;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::gateway::asset_transfer::{
    TransferLockEntry, TransferReceipt, TransferRegistrationEntry, TransferReleaseEntry,
};
use crate::gateway::GatewayError;

impl TransferCoordinator {
    pub(super) async fn write_lock_entry(
        &self,
        transfer_id: &str,
        asset_id: &AssetId,
        source_scope: BlockchainScope,
        target_scope: BlockchainScope,
        state_proof: &StateProof,
    ) -> Result<String, GatewayError> {
        let entry = TransferLockEntry {
            transfer_id: transfer_id.to_string(),
            asset_id: asset_id.to_string(),
            source_scope,
            target_scope,
            locked_at: chrono::Utc::now().timestamp(),
            proof_hash: *blake3::hash(b"transfer-lock").as_bytes(),
        };
        let bytes = serde_json::to_vec(&entry).map_err(|e| GatewayError::TransportFailure {
            transfer_id: transfer_id.to_string(),
            detail: format!("serialize lock entry: {e}"),
        })?;
        self.append_block(&bytes, "lock", state_proof.clone()).await
    }

    pub(super) async fn write_register_entry(
        &self,
        transfer_id: &str,
        asset_id: &AssetId,
        source_scope: BlockchainScope,
        target_scope: BlockchainScope,
        state_proof: &StateProof,
    ) -> Result<String, GatewayError> {
        let entry = TransferRegistrationEntry {
            transfer_id: transfer_id.to_string(),
            asset_id: asset_id.to_string(),
            source_scope,
            target_scope,
            registered_at: chrono::Utc::now().timestamp(),
            proof_hash: *blake3::hash(b"transfer-register").as_bytes(),
        };
        let bytes = serde_json::to_vec(&entry).map_err(|e| GatewayError::TransportFailure {
            transfer_id: transfer_id.to_string(),
            detail: format!("serialize register entry: {e}"),
        })?;
        self.append_block(&bytes, "register", state_proof.clone())
            .await
    }

    pub(super) async fn write_release_entry(
        &self,
        transfer_id: &str,
        asset_id: &AssetId,
        reason: &str,
        state_proof: StateProof,
    ) -> Result<String, GatewayError> {
        let entry = TransferReleaseEntry {
            transfer_id: transfer_id.to_string(),
            asset_id: asset_id.to_string(),
            released_at: chrono::Utc::now().timestamp(),
            reason: reason.to_string(),
        };
        let bytes = serde_json::to_vec(&entry).map_err(|e| GatewayError::TransportFailure {
            transfer_id: transfer_id.to_string(),
            detail: format!("serialize release entry: {e}"),
        })?;
        self.append_block(&bytes, "release", state_proof).await
    }

    pub(super) async fn write_receipt_entry(
        &self,
        transfer_id: &str,
        asset_id: &AssetId,
        source_block_hash: &str,
        target_block_hash: &str,
        source_scope: BlockchainScope,
        target_scope: BlockchainScope,
        completed_at: i64,
        state_proof: StateProof,
    ) -> Result<String, GatewayError> {
        let receipt = TransferReceipt {
            transfer_id: transfer_id.to_string(),
            source_chain_id: self.local_chain_id.clone(),
            target_chain_id: self.local_chain_id.clone(),
            source_block_hash: source_block_hash.to_string(),
            target_block_hash: target_block_hash.to_string(),
            completed_at,
            asset_id: asset_id.to_string(),
            source_scope,
            target_scope,
        };
        let bytes = serde_json::to_vec(&receipt).map_err(|e| GatewayError::TransportFailure {
            transfer_id: transfer_id.to_string(),
            detail: format!("serialize receipt entry: {e}"),
        })?;
        let block_hash = self.append_block(&bytes, "receipt", state_proof).await?;
        // Phase I.1: index the receipt for cross-chain lookups.
        // Always-on, pure read structure — no behaviour change for
        // alpha-default deployments.
        self.receipt_validator.insert(receipt).await;
        Ok(block_hash)
    }

    /// Append a serialized transfer entry as a block on the local chain.
    /// Returns the BLAKE3 hex hash of the new block.
    pub(super) async fn append_block(
        &self,
        entry_bytes: &[u8],
        label: &str,
        state_proof: StateProof,
    ) -> Result<String, GatewayError> {
        let asset_hash = *blake3::hash(entry_bytes).as_bytes();

        let registration = crate::assets::core::AssetRegistration::from_asset_data(
            &crate::assets::core::asset_id::AssetData {
                config: Vec::new(),
                definition: entry_bytes.to_vec(),
                metadata: format!("transfer-{label}").into_bytes(),
            },
            crate::assets::core::asset_id::NetworkScope::Global,
            crate::assets::core::asset_id::AssetCategory::BaseSystem(
                crate::assets::core::asset_id::BaseSystemType::Blockchain,
            ),
        );

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        // Here the Local payload IS the content (`entry_bytes`) and
        // `asset_hash == BLAKE3(entry_bytes)`.
        let block_entry = BlockAssetEntry::new_bound(
            asset_hash,
            &state_proof,
            StoragePointer::Local {
                path: String::from_utf8_lossy(entry_bytes).to_string(),
            },
            registration,
        );

        let block = self
            .blockchain
            .add_block(vec![block_entry])
            .await
            .map_err(|e| GatewayError::TransportFailure {
                transfer_id: label.to_string(),
                detail: format!("blockchain add_block ({label}): {e}"),
            })?;

        Ok(block.hash)
    }
}
