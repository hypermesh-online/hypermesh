// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The receiving side: registering an asset that arrives.

use trustchain::proof_of_state::StateProof;

use super::{CoordinatedTransfer, TransferCoordinator};
use crate::gateway::transfer_protocol::{
    CoordinatorState, PeerCertFingerprint, TransferRegisterAck, TransferRegisterRequest,
};
use crate::gateway::GatewayError;

impl TransferCoordinator {
    /// Target-side responder. Validates the lock, writes a registration
    /// entry and a cross-chain receipt to the local chain, returns the
    /// ack the source is awaiting.
    pub async fn handle_register_request(
        &self,
        req: TransferRegisterRequest,
        target_state_proof: StateProof,
    ) -> Result<TransferRegisterAck, GatewayError> {
        // Validate the lock state proof attached to the request.
        if !req.lock_state_proof.validate() {
            return Ok(TransferRegisterAck {
                transfer_id: req.transfer_id,
                target_block_hash: String::new(),
                state_proof: target_state_proof,
                accepted: false,
                reason: Some("source lock state proof failed validation".into()),
                acked_at: chrono::Utc::now().timestamp(),
            });
        }

        // Write registration entry to the target chain.
        let reg_hash = match self
            .write_register_entry(
                &req.transfer_id,
                &req.asset_id,
                req.source_scope,
                req.target_scope,
                &target_state_proof,
            )
            .await
        {
            Ok(h) => h,
            Err(e) => {
                return Ok(TransferRegisterAck {
                    transfer_id: req.transfer_id,
                    target_block_hash: String::new(),
                    state_proof: target_state_proof,
                    accepted: false,
                    reason: Some(format!("write registration failed: {e}")),
                    acked_at: chrono::Utc::now().timestamp(),
                });
            }
        };

        // Track on the target as well so audits can find the receipt
        // from either side.
        let coord = CoordinatedTransfer {
            transfer_id: req.transfer_id.clone(),
            asset_id: req.asset_id.clone(),
            source_chain_id: req.source_chain_id.clone(),
            target_chain_id: req.target_chain_id.clone(),
            source_scope: req.source_scope,
            target_scope: req.target_scope,
            target_peer: PeerCertFingerprint::new(),
            state: CoordinatorState::Registered,
            source_lock_block_hash: Some(req.lock_block_hash.clone()),
            target_register_block_hash: Some(reg_hash.clone()),
            source_release_block_hash: None,
            manifest: req.shard_manifest,
            last_error: None,
            state_proof: target_state_proof.clone(),
        };
        self.transfers
            .write()
            .await
            .insert(req.transfer_id.clone(), coord);

        // Write cross-chain receipt to target chain (mirror of source side).
        let completed_at = chrono::Utc::now().timestamp();
        self.write_receipt_entry(
            &req.transfer_id,
            &req.asset_id,
            &req.lock_block_hash,
            &reg_hash,
            req.source_scope,
            req.target_scope,
            completed_at,
            target_state_proof.clone(),
        )
        .await?;

        Ok(TransferRegisterAck {
            transfer_id: req.transfer_id,
            target_block_hash: reg_hash,
            state_proof: target_state_proof,
            accepted: true,
            reason: None,
            acked_at: completed_at,
        })
    }

    /// Reject a register request explicitly. Used by tests and by future
    /// admission policies; produces a non-accepted ack so the source
    /// rolls back.
    pub fn reject_register_request(
        req: &TransferRegisterRequest,
        reason: impl Into<String>,
    ) -> TransferRegisterAck {
        // Structurally-INVALID sentinel proof: CANONICAL MODEL — PoStake is
        // authorization (WHO), so an EMPTY `stake_holder_id` (no bound
        // identity) fails StakeProof::is_structurally_valid and can never be
        // mistaken for an authentic proof, independent of the `accepted` flag.
        let mut rejected_proof = StateProof::default();
        rejected_proof.stake_proof.stake_holder_id = String::new();
        TransferRegisterAck {
            transfer_id: req.transfer_id.clone(),
            target_block_hash: String::new(),
            state_proof: rejected_proof,
            accepted: false,
            reason: Some(reason.into()),
            acked_at: chrono::Utc::now().timestamp(),
        }
    }
}
