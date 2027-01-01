// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Phase G.1: cross-node transfer choreography.
//!
//! [`TransferCoordinator`] orchestrates the wire-level state machine:
//!
//! ```text
//! Initiated → Locked → ShardsHandedOff → Registered → Released   (happy path, cross-node)
//! Initiated → Locked → ShardsHandedOff → Failed → RolledBack     (target rejection)
//! Initiated → Locked → TimedOut → RolledBack                     (no response from target)
//! ```
//!
//! On the source side it locks the asset, broadcasts `TAG_TRANSFER_LOCK`,
//! sends `TAG_TRANSFER_REGISTER_REQ` point-to-point to the target peer,
//! awaits the ack with a deadline, and on success writes a release entry
//! and broadcasts `TAG_TRANSFER_RELEASE`. Failure paths persist a
//! [`TransferReleaseEntry`] with the [`RollbackReason`] and broadcast
//! `TAG_TRANSFER_ROLLBACK`.
//!
//! Phase G.1 lands the wire protocol, the cross-node state machine, the
//! initial coordinator, and a [`TransferTransport`] trait for testability.
//! Restart-recovery (`resume_in_flight`) and full multi-host integration
//! testing are scoped to Phase G.2.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hypermesh_lib::{AssetId, BlockchainScope};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, Mutex as TokioMutex, RwLock};
use tracing::{info, warn};
use trustchain::proof_of_state::StateProof;

use super::asset_transfer::RollbackReason;
use super::transfer_protocol::{
    CoordinatorState, PeerCertFingerprint, ShardManifestEntry, TransferLockMessage,
    TransferRegisterAck, TransferRegisterRequest, TransferRelease,
};
use super::GatewayError;
use crate::assets::cross_chain::CrossChainReceiptValidator;
use crate::blockchain::NodeBlockchain;

mod chain_entries;
mod register;
mod resume;
mod transport;
pub use transport::{AllowAllFederation, DenyAllFederation, FederationGate, TransferTransport};

/// Default deadline for awaiting `TAG_TRANSFER_REGISTER_ACK` from the
/// target peer. Configurable per coordinator via
/// [`TransferCoordinator::set_register_timeout`].
pub const DEFAULT_REGISTER_TIMEOUT: Duration = Duration::from_secs(30);

/// Tracked state for a single in-flight transfer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoordinatedTransfer {
    pub transfer_id: String,
    pub asset_id: AssetId,
    pub source_chain_id: String,
    pub target_chain_id: String,
    pub source_scope: BlockchainScope,
    pub target_scope: BlockchainScope,
    pub target_peer: PeerCertFingerprint,
    pub state: CoordinatorState,
    pub source_lock_block_hash: Option<String>,
    pub target_register_block_hash: Option<String>,
    pub source_release_block_hash: Option<String>,
    pub manifest: Vec<ShardManifestEntry>,
    pub last_error: Option<String>,
    /// State proof committed at lock time — reused for release/receipt
    /// entries so every transfer-related block carries a valid proof.
    pub state_proof: StateProof,
}

/// Returned to the caller of [`TransferCoordinator::initiate`] on success.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransferReceiptOutcome {
    pub transfer_id: String,
    pub source_block_hash: String,
    pub target_block_hash: String,
    pub completed_at: i64,
}

/// Cross-node transfer orchestrator. Wired into `DaemonState` as an
/// `Option<Arc<TransferCoordinator>>` so alpha-default inert behaviour is
/// preserved (the IPC handler returns
/// [`GatewayError::CoordinatorNotConfigured`] when None).
pub struct TransferCoordinator {
    /// Local source chain — used for writing lock/release entries.
    blockchain: Arc<NodeBlockchain>,
    /// Wire transport (real STOQ impl or mock).
    transport: Arc<dyn TransferTransport>,
    /// Federation gate consulted before any wire traffic.
    federation: Arc<dyn FederationGate>,
    /// In-flight transfers keyed by transfer_id.
    transfers: Arc<RwLock<HashMap<String, CoordinatedTransfer>>>,
    /// Local network/chain identifier.
    local_chain_id: String,
    /// Register-ack deadline.
    register_timeout: RwLock<Duration>,
    /// Pending register-ack waiters keyed by transfer_id.
    ///
    /// Production transports (STOQ-backed) register a oneshot sender
    /// here before broadcasting `TAG_TRANSFER_REGISTER_REQ`. When a
    /// matching `TAG_TRANSFER_REGISTER_ACK` arrives, the wire handler
    /// fires the sender to wake the awaiting `initiate()` future.
    /// Mock transports that respond synchronously do not use this map.
    pending_acks: Arc<TokioMutex<HashMap<String, oneshot::Sender<TransferRegisterAck>>>>,
    /// Phase I.1: cross-chain receipt index. Always-on (pure read
    /// structure). Receipts are inserted whenever the coordinator
    /// writes a receipt block on the source chain or accepts a
    /// register-request on the target chain. The IPC handler
    /// `chain.lookup_cross_receipt` queries it directly.
    receipt_validator: Arc<CrossChainReceiptValidator>,
}

impl TransferCoordinator {
    /// Construct a coordinator. `federation` defaults to
    /// [`AllowAllFederation`] when callers want alpha-default inert
    /// behaviour; pass a real adapter wrapping `FederationManager` once
    /// federation is opted-in.
    pub fn new(
        blockchain: Arc<NodeBlockchain>,
        transport: Arc<dyn TransferTransport>,
        federation: Arc<dyn FederationGate>,
        local_chain_id: String,
    ) -> Self {
        Self::with_validator(
            blockchain,
            transport,
            federation,
            local_chain_id,
            Arc::new(CrossChainReceiptValidator::new()),
        )
    }

    /// Construct a coordinator with a caller-provided receipt
    /// validator. Used by [`crate::ipc::state::DaemonState`] so the
    /// validator instance is shared with IPC handlers.
    pub fn with_validator(
        blockchain: Arc<NodeBlockchain>,
        transport: Arc<dyn TransferTransport>,
        federation: Arc<dyn FederationGate>,
        local_chain_id: String,
        receipt_validator: Arc<CrossChainReceiptValidator>,
    ) -> Self {
        Self {
            blockchain,
            transport,
            federation,
            transfers: Arc::new(RwLock::new(HashMap::new())),
            local_chain_id,
            register_timeout: RwLock::new(DEFAULT_REGISTER_TIMEOUT),
            pending_acks: Arc::new(TokioMutex::new(HashMap::new())),
            receipt_validator,
        }
    }

    /// Borrow the cross-chain receipt validator. Used by IPC
    /// handlers and tests that need to query the receipt index.
    pub fn receipt_validator(&self) -> Arc<CrossChainReceiptValidator> {
        self.receipt_validator.clone()
    }

    /// Register a oneshot sender that will be fired when an ack with a
    /// matching `transfer_id` arrives via
    /// [`Self::deliver_register_ack`].
    ///
    /// Production STOQ transports call this before broadcasting
    /// `TAG_TRANSFER_REGISTER_REQ` so the in-flight `initiate` future
    /// can be woken when the wire-side handler receives the ack.
    pub async fn register_ack_waiter(
        &self,
        transfer_id: String,
        tx: oneshot::Sender<TransferRegisterAck>,
    ) {
        self.pending_acks.lock().await.insert(transfer_id, tx);
    }

    /// Deliver a received `TAG_TRANSFER_REGISTER_ACK` to the awaiting
    /// `initiate` future. Called by the wire handler when the ack
    /// arrives over a different stream than the one that sent the
    /// request.
    ///
    /// Returns `true` when a waiter was present and the ack was
    /// delivered, `false` otherwise (unknown transfer_id, late ack).
    pub async fn deliver_register_ack(&self, ack: TransferRegisterAck) -> bool {
        let waiter = {
            let mut guard = self.pending_acks.lock().await;
            guard.remove(&ack.transfer_id)
        };
        match waiter {
            Some(tx) => tx.send(ack).is_ok(),
            None => false,
        }
    }

    /// Override the default register-ack deadline.
    pub async fn set_register_timeout(&self, dur: Duration) {
        *self.register_timeout.write().await = dur;
    }

    /// Snapshot the in-memory transfer for an ID.
    pub async fn get_transfer(&self, transfer_id: &str) -> Option<CoordinatedTransfer> {
        self.transfers.read().await.get(transfer_id).cloned()
    }

    /// List all tracked transfers (any state).
    pub async fn list_transfers(&self) -> Vec<CoordinatedTransfer> {
        self.transfers.read().await.values().cloned().collect()
    }

    /// Source-side initiator. See module docs for the full state machine.
    pub async fn initiate(
        &self,
        asset_id: AssetId,
        target_chain_id: String,
        target_peer: PeerCertFingerprint,
        target_scope: BlockchainScope,
        manifest: Vec<ShardManifestEntry>,
        state_proof: StateProof,
    ) -> Result<TransferReceiptOutcome, GatewayError> {
        // 1. Federation gate — short-circuit before any blockchain or
        //    wire activity. Phase F.2 substrate provides the real impl;
        //    alpha-default inert uses AllowAllFederation.
        if !self.federation.allow_peer(&target_peer).await {
            return Err(GatewayError::FederationRejected {
                peer: target_peer.clone(),
                detail: "peer is not federation-signed or marked Untrusted".into(),
            });
        }

        let transfer_id = format!(
            "tx-{}-{}",
            chrono::Utc::now().timestamp_millis(),
            hypermesh_lib::shorten(&asset_id.to_string(), 8)
        );

        // 2. Lock locally — write TransferLockEntry to the source chain.
        let lock_hash = self
            .write_lock_entry(
                &transfer_id,
                &asset_id,
                BlockchainScope::Device,
                target_scope,
                &state_proof,
            )
            .await?;

        // 3. Track in-flight state.
        let coord = CoordinatedTransfer {
            transfer_id: transfer_id.clone(),
            asset_id: asset_id.clone(),
            source_chain_id: self.local_chain_id.clone(),
            target_chain_id: target_chain_id.clone(),
            source_scope: BlockchainScope::Device,
            target_scope,
            target_peer: target_peer.clone(),
            state: CoordinatorState::Locked,
            source_lock_block_hash: Some(lock_hash.clone()),
            target_register_block_hash: None,
            source_release_block_hash: None,
            manifest: manifest.clone(),
            last_error: None,
            state_proof: state_proof.clone(),
        };
        self.transfers
            .write()
            .await
            .insert(transfer_id.clone(), coord);

        // 4. Broadcast TAG_TRANSFER_LOCK.
        let lock_msg = TransferLockMessage {
            transfer_id: transfer_id.clone(),
            asset_id: asset_id.clone(),
            source_chain_id: self.local_chain_id.clone(),
            target_chain_id: target_chain_id.clone(),
            locked_at: chrono::Utc::now().timestamp(),
            state_proof: state_proof.clone(),
            source_scope: BlockchainScope::Device,
            target_scope,
        };
        if let Err(e) = self.transport.broadcast_lock(lock_msg).await {
            warn!(
                "Transfer {} lock broadcast failed: {} — proceeding to register",
                transfer_id, e
            );
            // Broadcast failure is recoverable (peers gossip the lock
            // entry from the chain); we record the warning and continue.
        }

        // 5. Send register request and await ack.
        let timeout = *self.register_timeout.read().await;
        let req = TransferRegisterRequest {
            transfer_id: transfer_id.clone(),
            asset_id: asset_id.clone(),
            source_chain_id: self.local_chain_id.clone(),
            target_chain_id,
            shard_manifest: manifest,
            lock_block_hash: lock_hash.clone(),
            lock_state_proof: state_proof.clone(),
            source_scope: BlockchainScope::Device,
            target_scope,
            sent_at: chrono::Utc::now().timestamp(),
        };

        self.mark_state(&transfer_id, CoordinatorState::ShardsHandedOff)
            .await;

        let send_started_at = std::time::Instant::now();
        let send_result = tokio::time::timeout(
            timeout,
            self.transport
                .send_register_request(&target_peer, req, timeout),
        )
        .await;

        let ack = match send_result {
            Ok(Ok(ack)) => ack,
            Ok(Err(e)) => {
                self.rollback(
                    &transfer_id,
                    RollbackReason::Internal {
                        detail: format!("send_register_request failed: {e}"),
                    },
                )
                .await?;
                return Err(e);
            }
            Err(_elapsed) => {
                let elapsed_ms = send_started_at.elapsed().as_millis() as u64;
                self.mark_state(&transfer_id, CoordinatorState::TimedOut)
                    .await;
                self.rollback(&transfer_id, RollbackReason::RegisterTimeout { elapsed_ms })
                    .await?;
                return Err(GatewayError::RegisterTimeout {
                    transfer_id,
                    elapsed_ms,
                });
            }
        };

        if !ack.accepted {
            let detail = ack.reason.unwrap_or_else(|| "unspecified".into());
            self.mark_state(&transfer_id, CoordinatorState::Failed)
                .await;
            self.rollback(
                &transfer_id,
                RollbackReason::TargetRejected {
                    detail: detail.clone(),
                },
            )
            .await?;
            return Err(GatewayError::TargetRejected {
                transfer_id,
                reason: detail,
            });
        }

        // 6. Ack accepted — record target block hash and write release.
        {
            let mut guard = self.transfers.write().await;
            if let Some(t) = guard.get_mut(&transfer_id) {
                t.state = CoordinatorState::Registered;
                t.target_register_block_hash = Some(ack.target_block_hash.clone());
            }
        }

        let release_hash = self
            .write_release_entry(
                &transfer_id,
                &asset_id,
                "completed cross-network transfer",
                state_proof.clone(),
            )
            .await?;

        // 7. Write cross-chain receipt to source chain.
        let completed_at = chrono::Utc::now().timestamp();
        self.write_receipt_entry(
            &transfer_id,
            &asset_id,
            &release_hash,
            &ack.target_block_hash,
            BlockchainScope::Device,
            target_scope,
            completed_at,
            state_proof,
        )
        .await?;

        // 8. Broadcast TAG_TRANSFER_RELEASE.
        let rel = TransferRelease {
            transfer_id: transfer_id.clone(),
            target_block_hash: ack.target_block_hash.clone(),
            source_block_hash: release_hash.clone(),
            signature: Vec::new(),
            released_at: completed_at,
        };
        if let Err(e) = self.transport.broadcast_release(rel).await {
            warn!(
                "Transfer {} release broadcast failed: {} — receipts already on chain",
                transfer_id, e
            );
        }

        {
            let mut guard = self.transfers.write().await;
            if let Some(t) = guard.get_mut(&transfer_id) {
                t.state = CoordinatorState::Released;
                t.source_release_block_hash = Some(release_hash.clone());
            }
        }

        info!(
            "Transfer {} completed: src_hash={} tgt_hash={}",
            transfer_id, release_hash, ack.target_block_hash
        );

        Ok(TransferReceiptOutcome {
            transfer_id,
            source_block_hash: release_hash,
            target_block_hash: ack.target_block_hash,
            completed_at,
        })
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "tests/transfer_coordinator.rs"]
mod tests;
