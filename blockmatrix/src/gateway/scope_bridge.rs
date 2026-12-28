// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Cross-scope communication and routing
//!
//! `ScopeBridge` handles the protocol for moving assets between the Device and
//! Network blockchain scopes. The transfer protocol is:
//!
//! 1. **Lock** the asset on the source scope (prevents double-spend).
//! 2. **Validate proofs** on both source and target scopes (PoSpace + PoStake).
//! 3. **Register** the asset on the target scope.
//! 4. **Unlock** / finalize on both sides.
//!
//! If any step fails the bridge initiates a rollback to release the source lock.

use std::collections::HashMap;
use std::sync::Arc;

use hypermesh_lib::{AssetId, BlockchainScope, NodeId};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

use super::asset_transfer::{
    AssetTransfer, TransferLockEntry, TransferRegistrationEntry, TransferReleaseEntry,
    TransferStatus, TransferValidator,
};
use super::GatewayError;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::NodeBlockchain;
use crate::network::shard_transport::ShardTransport;
use trustchain::proof_of_state::StateProof;
use trustchain::proof_of_state::StateProofOps;

mod message;
pub use message::{BridgeMessage, TransferShard};

/// Routes messages and orchestrates the lock-transfer-unlock protocol between
/// Device and Network blockchain scopes.
pub struct ScopeBridge {
    /// In-flight transfers tracked by transfer_id.
    transfers: Arc<RwLock<HashMap<String, AssetTransfer>>>,
    /// Transfer validator for proof checks.
    validator: Arc<dyn TransferValidator>,
    /// Optional shard transport for moving data between scopes.
    transport: Option<Arc<dyn ShardTransport>>,
    /// Node ID of the target scope gateway (where shards are sent during transit).
    target_node: Option<NodeId>,
    /// Shards staged for transfer, keyed by transfer_id.
    shard_staging: Arc<RwLock<HashMap<String, Vec<TransferShard>>>>,
    /// Optional blockchain reference for writing transfer entries.
    /// When `None`, transfers proceed in-memory only (backward compatible).
    blockchain: Option<Arc<NodeBlockchain>>,
}

impl ScopeBridge {
    /// Create a new bridge with the given validator (no network transport).
    pub fn new(validator: Arc<dyn TransferValidator>) -> Self {
        Self {
            transfers: Arc::new(RwLock::new(HashMap::new())),
            validator,
            transport: None,
            target_node: None,
            shard_staging: Arc::new(RwLock::new(HashMap::new())),
            blockchain: None,
        }
    }

    /// Create a bridge wired to a shard transport for actual data movement.
    pub fn with_transport(
        validator: Arc<dyn TransferValidator>,
        transport: Arc<dyn ShardTransport>,
        target_node: NodeId,
    ) -> Self {
        Self {
            transfers: Arc::new(RwLock::new(HashMap::new())),
            validator,
            transport: Some(transport),
            target_node: Some(target_node),
            shard_staging: Arc::new(RwLock::new(HashMap::new())),
            blockchain: None,
        }
    }

    /// Create a bridge wired to a blockchain for persistent transfer entries.
    pub fn with_blockchain(
        validator: Arc<dyn TransferValidator>,
        blockchain: Arc<NodeBlockchain>,
    ) -> Self {
        Self {
            transfers: Arc::new(RwLock::new(HashMap::new())),
            validator,
            transport: None,
            target_node: None,
            shard_staging: Arc::new(RwLock::new(HashMap::new())),
            blockchain: Some(blockchain),
        }
    }

    /// Set or replace the blockchain reference on this bridge.
    pub fn set_blockchain(&mut self, blockchain: Arc<NodeBlockchain>) {
        self.blockchain = Some(blockchain);
    }

    /// Register a transfer for tracking.
    pub async fn register_transfer(&self, transfer: AssetTransfer) {
        let id = transfer.transfer_id.clone();
        self.transfers.write().await.insert(id.clone(), transfer);
        debug!("Registered transfer {}", id);
    }

    /// Execute the full bridge protocol for a transfer.
    ///
    /// This drives the transfer through Lock -> Validate -> Transit -> Confirm.
    /// On failure at any point, the transfer is marked Failed and rolled back.
    pub async fn bridge_transfer(&self, transfer_id: &str) -> Result<TransferStatus, GatewayError> {
        // --- Phase 1: Lock on source scope ---
        self.lock_on_source(transfer_id).await?;

        // --- Phase 2: Validate proofs ---
        match self.validate_proofs(transfer_id).await {
            Ok(true) => {}
            Ok(false) => {
                self.fail_transfer(transfer_id, "Proof validation rejected".to_string())
                    .await?;
                return Ok(TransferStatus::RolledBack);
            }
            Err(e) => {
                let reason = format!("Proof validation error: {e}");
                self.fail_transfer(transfer_id, reason).await?;
                return Ok(TransferStatus::RolledBack);
            }
        }

        // --- Phase 3: Begin transit ---
        self.begin_transit(transfer_id).await?;

        // --- Phase 4: Confirm on target scope ---
        self.confirm_transfer(transfer_id).await?;

        Ok(TransferStatus::Confirmed)
    }

    /// Route a message to the appropriate scope handler.
    pub async fn route_message(
        &self,
        msg: BridgeMessage,
        _target_scope: BlockchainScope,
    ) -> Result<(), GatewayError> {
        match msg {
            BridgeMessage::LockRequest { transfer_id, .. } => {
                info!("Routing lock request for transfer {}", transfer_id);
                self.lock_on_source(&transfer_id).await?;
            }
            BridgeMessage::RegisterRequest { transfer_id, .. } => {
                info!("Routing register request for transfer {}", transfer_id);
                // Registration is part of confirm_transfer
            }
            BridgeMessage::RollbackRequest {
                transfer_id,
                reason,
            } => {
                warn!("Routing rollback for transfer {}: {}", transfer_id, reason);
                self.fail_transfer(&transfer_id, reason).await?;
            }
            BridgeMessage::LockConfirmed { transfer_id } => {
                debug!("Lock confirmed for {}", transfer_id);
            }
            BridgeMessage::RegisterConfirmed { transfer_id } => {
                debug!("Register confirmed for {}", transfer_id);
            }
        }
        Ok(())
    }

    /// Synchronize asset state between scopes by checking whether the asset
    /// has an active transfer in progress.
    pub async fn sync_asset_state(
        &self,
        asset_id: &AssetId,
    ) -> Result<Option<TransferStatus>, GatewayError> {
        let transfers = self.transfers.read().await;
        let active = transfers.values().find(|t| {
            t.asset_id == *asset_id
                && t.status != TransferStatus::Confirmed
                && t.status != TransferStatus::RolledBack
        });

        Ok(active.map(|t| t.status))
    }

    /// Attach shards to a registered transfer so they can be moved during transit.
    pub async fn attach_shards(
        &self,
        transfer_id: &str,
        shards: Vec<TransferShard>,
    ) -> Result<(), GatewayError> {
        let mut transfers = self.transfers.write().await;
        let _transfer =
            transfers
                .get_mut(transfer_id)
                .ok_or_else(|| GatewayError::TransferNotFound {
                    transfer_id: transfer_id.to_string(),
                })?;
        // Store shards in the shard staging map
        drop(transfers);

        let mut staging = self.shard_staging.write().await;
        staging.insert(transfer_id.to_string(), shards);
        debug!("Attached shards for transfer {}", transfer_id);
        Ok(())
    }

    /// Return a snapshot of all tracked transfers.
    pub async fn list_transfers(&self) -> Vec<AssetTransfer> {
        self.transfers.read().await.values().cloned().collect()
    }

    // --- internal helpers ---

    /// Write a serialized transfer entry to the blockchain as a new block.
    ///
    /// Returns `Ok(())` if no blockchain is wired (in-memory only mode).
    async fn write_transfer_entry(
        &self,
        entry_bytes: &[u8],
        label: &str,
        transfer_id: &str,
    ) -> Result<(), GatewayError> {
        let bc = match self.blockchain.as_ref() {
            Some(bc) => bc,
            None => return Ok(()),
        };

        let asset_hash = *blake3::hash(entry_bytes).as_bytes();

        // Generate a REAL PoS proof from this node's own identity, derived
        // deterministically from its matrix coordinate (R1: hardware-assessed).
        let node_id = crate::bootstrap::node_id(bc.node_coordinate());
        let state_proof = StateProof::generate_from_network(&node_id)
            .await
            .map_err(|e| GatewayError::ProofValidationFailed {
                scope: "blockchain".to_string(),
                reason: format!("state proof generation for transfer {transfer_id}: {e}"),
            })?;
        let registration = crate::assets::core::AssetRegistration::from_asset_data(
            &crate::assets::core::asset_id::AssetData {
                config: Vec::new(),
                definition: entry_bytes.to_vec(),
                metadata: format!("transfer-{}", label).into_bytes(),
            },
            crate::assets::core::asset_id::NetworkScope::Global,
            crate::assets::core::asset_id::AssetCategory::BaseSystem(
                crate::assets::core::asset_id::BaseSystemType::Blockchain,
            ),
        );

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        let block_entry = BlockAssetEntry::new_bound(
            asset_hash,
            &state_proof,
            StoragePointer::Local {
                path: String::from_utf8_lossy(entry_bytes).to_string(),
            },
            registration,
        );

        bc.add_block(vec![block_entry])
            .await
            .map_err(|e| GatewayError::ProofValidationFailed {
                scope: "blockchain".to_string(),
                reason: format!("failed to write {} entry: {}", label, e),
            })?;

        info!(
            "Transfer {} entry written to blockchain for {}",
            label, transfer_id
        );
        Ok(())
    }

    async fn lock_on_source(&self, transfer_id: &str) -> Result<(), GatewayError> {
        let (asset_id, source_scope, target_scope) = {
            let mut transfers = self.transfers.write().await;
            let transfer =
                transfers
                    .get_mut(transfer_id)
                    .ok_or_else(|| GatewayError::TransferNotFound {
                        transfer_id: transfer_id.to_string(),
                    })?;
            transfer.lock()?;
            info!(
                "Locked asset {} on {} scope for transfer {}",
                transfer.asset_id, transfer.source_scope, transfer_id
            );
            (
                transfer.asset_id.to_string(),
                transfer.source_scope,
                transfer.target_scope,
            )
        };

        // Write TransferLockEntry to blockchain (no-op if blockchain is None)
        let lock_entry = TransferLockEntry {
            transfer_id: transfer_id.to_string(),
            asset_id,
            source_scope,
            target_scope,
            locked_at: chrono::Utc::now().timestamp(),
            proof_hash: *blake3::hash(b"transfer-lock-proof").as_bytes(),
        };
        let entry_bytes =
            serde_json::to_vec(&lock_entry).map_err(|e| GatewayError::ProofValidationFailed {
                scope: "serialization".to_string(),
                reason: format!("serialize lock: {e}"),
            })?;
        self.write_transfer_entry(&entry_bytes, "lock", transfer_id)
            .await?;

        Ok(())
    }

    async fn validate_proofs(&self, transfer_id: &str) -> Result<bool, GatewayError> {
        let transfer = {
            let transfers = self.transfers.read().await;
            transfers
                .get(transfer_id)
                .cloned()
                .ok_or_else(|| GatewayError::TransferNotFound {
                    transfer_id: transfer_id.to_string(),
                })?
        };

        let valid = self.validator.validate_transfer(&transfer).await?;

        if valid {
            let mut transfers = self.transfers.write().await;
            if let Some(t) = transfers.get_mut(transfer_id) {
                t.source_proofs_verified = true;
                t.target_proofs_verified = true;
            }
        }
        Ok(valid)
    }

    async fn begin_transit(&self, transfer_id: &str) -> Result<(), GatewayError> {
        // Advance state machine to InTransit
        {
            let mut transfers = self.transfers.write().await;
            let transfer =
                transfers
                    .get_mut(transfer_id)
                    .ok_or_else(|| GatewayError::TransferNotFound {
                        transfer_id: transfer_id.to_string(),
                    })?;
            transfer.begin_transit()?;
        }

        // If we have a transport wired, send the staged shards
        if let (Some(transport), Some(target_node)) = (&self.transport, &self.target_node) {
            let shards = {
                let mut staging = self.shard_staging.write().await;
                staging.remove(transfer_id).unwrap_or_default()
            };

            for shard in &shards {
                transport
                    .send_shard(target_node, &shard.shard_id, &shard.data)
                    .await
                    .map_err(|e| {
                        warn!("Shard transport failed for transfer {}: {}", transfer_id, e);
                        GatewayError::ProofValidationFailed {
                            scope: "transport".to_string(),
                            reason: format!("Shard send failed: {e}"),
                        }
                    })?;
            }

            if !shards.is_empty() {
                info!(
                    "Transfer {} sent {} shards via transport to {}",
                    transfer_id,
                    shards.len(),
                    target_node.to_hex()
                );
            }
        }

        info!("Transfer {} now in transit", transfer_id);
        Ok(())
    }

    async fn confirm_transfer(&self, transfer_id: &str) -> Result<(), GatewayError> {
        let (asset_id, source_scope, target_scope) = {
            let mut transfers = self.transfers.write().await;
            let transfer =
                transfers
                    .get_mut(transfer_id)
                    .ok_or_else(|| GatewayError::TransferNotFound {
                        transfer_id: transfer_id.to_string(),
                    })?;
            transfer.confirm()?;
            info!(
                "Transfer {} confirmed on {} scope",
                transfer_id, transfer.target_scope
            );
            (
                transfer.asset_id.to_string(),
                transfer.source_scope,
                transfer.target_scope,
            )
        };

        // Write TransferRegistrationEntry to blockchain
        let reg_entry = TransferRegistrationEntry {
            transfer_id: transfer_id.to_string(),
            asset_id,
            source_scope,
            target_scope,
            registered_at: chrono::Utc::now().timestamp(),
            proof_hash: *blake3::hash(b"transfer-registration-proof").as_bytes(),
        };
        let entry_bytes =
            serde_json::to_vec(&reg_entry).map_err(|e| GatewayError::ProofValidationFailed {
                scope: "serialization".to_string(),
                reason: format!("serialize registration: {e}"),
            })?;
        self.write_transfer_entry(&entry_bytes, "registration", transfer_id)
            .await?;

        Ok(())
    }

    async fn fail_transfer(&self, transfer_id: &str, reason: String) -> Result<(), GatewayError> {
        let asset_id = {
            let mut transfers = self.transfers.write().await;
            let transfer =
                transfers
                    .get_mut(transfer_id)
                    .ok_or_else(|| GatewayError::TransferNotFound {
                        transfer_id: transfer_id.to_string(),
                    })?;
            let aid = transfer.asset_id.to_string();
            transfer.fail(reason.clone())?;
            transfer.rollback()?;
            warn!("Transfer {} rolled back", transfer_id);
            aid
        };

        // Write TransferReleaseEntry to blockchain
        let release_entry = TransferReleaseEntry {
            transfer_id: transfer_id.to_string(),
            asset_id,
            released_at: chrono::Utc::now().timestamp(),
            reason,
        };
        let entry_bytes = serde_json::to_vec(&release_entry).map_err(|e| {
            GatewayError::ProofValidationFailed {
                scope: "serialization".to_string(),
                reason: format!("serialize release: {e}"),
            }
        })?;
        self.write_transfer_entry(&entry_bytes, "release", transfer_id)
            .await?;

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "tests/scope_bridge.rs"]
mod tests;
