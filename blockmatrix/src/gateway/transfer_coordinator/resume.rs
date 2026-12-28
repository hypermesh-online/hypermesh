// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Transfers that a restart or a failure interrupted.

use hypermesh_lib::AssetId;
use std::collections::HashMap;
use tracing::{debug, info, warn};
use trustchain::proof_of_state::StateProof;

use super::{CoordinatedTransfer, TransferCoordinator};
use crate::blockchain::block::StoragePointer;
use crate::gateway::asset_transfer::{
    RollbackReason, TransferLockEntry, TransferReceipt, TransferRegistrationEntry,
    TransferReleaseEntry,
};
use crate::gateway::transfer_protocol::{CoordinatorState, PeerCertFingerprint, TransferRollback};
use crate::gateway::GatewayError;

impl TransferCoordinator {
    /// Phase G.2 — scan the local blockchain for in-flight transfers
    /// (lock entries with no matching release) and rebuild in-memory
    /// state.
    ///
    /// Implementation: walks `NodeBlockchain::get_chain()` once,
    /// extracting every transfer-related entry from each block's
    /// [`StoragePointer::Local`] payload (the lock/register/release/
    /// receipt entries are JSON-serialized into the storage path during
    /// `append_block`). For each transfer ID:
    ///
    /// * a `lock` without a `release` → in-flight, restored as
    ///   [`CoordinatorState::Locked`]
    /// * a `lock` with a `release` (rollback or completion) → terminal,
    ///   skipped
    ///
    /// The restored transfers are inserted into the in-memory map and
    /// returned. Callers (typically daemon boot) can then decide whether
    /// to re-drive the state machine (re-send register-request) or
    /// surface them to operators.
    ///
    /// Safe to call when no transfers are in flight (returns empty).
    pub async fn resume_in_flight(&self) -> Result<Vec<CoordinatedTransfer>, GatewayError> {
        let chain = self.blockchain.get_chain().await;

        // Collect everything keyed by transfer_id. Locks need to land
        // first because a single block may carry multiple entries.
        let mut locks: HashMap<String, (TransferLockEntry, String, StateProof)> = HashMap::new();
        let mut releases: std::collections::HashSet<String> = std::collections::HashSet::new();
        // Optional registration / receipt hashes — recorded so resumed
        // transfers carry the same target_register_block_hash and
        // source_release_block_hash they had pre-restart.
        let mut registrations: HashMap<String, (TransferRegistrationEntry, String)> =
            HashMap::new();
        let mut receipts: HashMap<String, TransferReceipt> = HashMap::new();

        for block in chain.into_iter() {
            let block_hash = block.hash.clone();
            for entry in block.entries.iter() {
                let payload_str = match &entry.storage_pointer {
                    StoragePointer::Local { path } => path,
                    _ => continue,
                };
                let payload_bytes = payload_str.as_bytes();

                // Each transfer-related block carries exactly one entry
                // type. Try lock first, then register, then release,
                // then receipt — first match wins.
                if let Ok(lock) = serde_json::from_slice::<TransferLockEntry>(payload_bytes) {
                    // TransferLockEntry has a `proof_hash` field unique
                    // to it; without that field a deserialize-from-arbitrary
                    // JSON could collide. Distinguish from
                    // TransferRegistrationEntry by the presence of
                    // `locked_at` vs `registered_at`. serde silently
                    // accepts missing fields when types overlap, so we
                    // disambiguate by trying the more specific shapes
                    // first below and re-checking on the parsed value.
                    if !lock.transfer_id.is_empty()
                        && lock.locked_at != 0
                        && payload_str.contains("\"locked_at\"")
                    {
                        locks.insert(
                            lock.transfer_id.clone(),
                            (lock, block_hash.clone(), entry.state_proof.clone()),
                        );
                        continue;
                    }
                }
                if let Ok(reg) = serde_json::from_slice::<TransferRegistrationEntry>(payload_bytes)
                {
                    if !reg.transfer_id.is_empty()
                        && reg.registered_at != 0
                        && payload_str.contains("\"registered_at\"")
                    {
                        registrations.insert(reg.transfer_id.clone(), (reg, block_hash.clone()));
                        continue;
                    }
                }
                if let Ok(rel) = serde_json::from_slice::<TransferReleaseEntry>(payload_bytes) {
                    if !rel.transfer_id.is_empty()
                        && rel.released_at != 0
                        && payload_str.contains("\"released_at\"")
                    {
                        releases.insert(rel.transfer_id);
                        continue;
                    }
                }
                if let Ok(rcpt) = serde_json::from_slice::<TransferReceipt>(payload_bytes) {
                    if !rcpt.transfer_id.is_empty()
                        && rcpt.completed_at != 0
                        && payload_str.contains("\"completed_at\"")
                    {
                        receipts.insert(rcpt.transfer_id.clone(), rcpt);
                        continue;
                    }
                }
            }
        }

        // For every lock without a release, reconstruct CoordinatedTransfer.
        let mut resumed: Vec<CoordinatedTransfer> = Vec::new();
        for (transfer_id, (lock, lock_block_hash, state_proof)) in locks.into_iter() {
            if releases.contains(&transfer_id) {
                // Terminal (either completed-with-release or rollback) — skip.
                continue;
            }
            let (target_register_block_hash, state) = match registrations.get(&transfer_id) {
                Some((_, hash)) => {
                    // Registration present but no release → ack was
                    // received, release write was interrupted.
                    (Some(hash.clone()), CoordinatorState::Registered)
                }
                None => (None, CoordinatorState::Locked),
            };

            // Target chain id is best-effort: receipt has it explicitly,
            // otherwise we fall back to local_chain_id (single-chain
            // alpha) so the caller can repopulate from peer state.
            let target_chain_id = receipts
                .get(&transfer_id)
                .map(|r| r.target_chain_id.clone())
                .unwrap_or_else(|| self.local_chain_id.clone());

            let coord = CoordinatedTransfer {
                transfer_id: transfer_id.clone(),
                asset_id: AssetId::from(lock.asset_id.as_str()),
                source_chain_id: self.local_chain_id.clone(),
                target_chain_id,
                source_scope: lock.source_scope,
                target_scope: lock.target_scope,
                target_peer: PeerCertFingerprint::new(),
                state,
                source_lock_block_hash: Some(lock_block_hash),
                target_register_block_hash,
                source_release_block_hash: None,
                manifest: Vec::new(), // not preserved on chain (carried by req)
                last_error: None,
                state_proof,
            };

            self.transfers
                .write()
                .await
                .insert(transfer_id.clone(), coord.clone());
            resumed.push(coord);
        }

        if !resumed.is_empty() {
            info!(
                "TransferCoordinator::resume_in_flight restored {} in-flight transfer(s)",
                resumed.len()
            );
        } else {
            debug!("TransferCoordinator::resume_in_flight found no in-flight transfers");
        }

        Ok(resumed)
    }

    // -----------------------------------------------------------------
    // Internal helpers
    // -----------------------------------------------------------------

    pub(super) async fn mark_state(&self, transfer_id: &str, state: CoordinatorState) {
        let mut guard = self.transfers.write().await;
        if let Some(t) = guard.get_mut(transfer_id) {
            t.state = state;
        }
    }

    pub(super) async fn rollback(
        &self,
        transfer_id: &str,
        reason: RollbackReason,
    ) -> Result<(), GatewayError> {
        let (asset_id, state_proof) = {
            let guard = self.transfers.read().await;
            match guard.get(transfer_id) {
                Some(t) => (t.asset_id.to_string(), t.state_proof.clone()),
                None => (String::new(), StateProof::default()),
            }
        };
        let release_hash = self
            .write_release_entry(
                transfer_id,
                &AssetId::from(asset_id.as_str()),
                &reason.to_string(),
                state_proof,
            )
            .await?;

        {
            let mut guard = self.transfers.write().await;
            if let Some(t) = guard.get_mut(transfer_id) {
                t.state = CoordinatorState::RolledBack;
                t.source_release_block_hash = Some(release_hash);
                t.last_error = Some(reason.to_string());
            }
        }

        let rb = TransferRollback {
            transfer_id: transfer_id.to_string(),
            reason,
            rolled_back_at: chrono::Utc::now().timestamp(),
        };
        if let Err(e) = self.transport.broadcast_rollback(rb).await {
            warn!(
                "Transfer {} rollback broadcast failed: {} — local rollback recorded on chain",
                transfer_id, e
            );
        }
        Ok(())
    }
}
