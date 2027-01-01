// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What gives a dishonest proof away.

use std::time::Duration;
use tracing::warn;

use super::{ByzantineDetector, ByzantineViolation};
use crate::errors::Result as TrustChainResult;
use crate::proof_of_state::{SpaceProof, StakeProof, StateProof, TimeProof, WorkProof};

impl ByzantineDetector {
    /// Analyze stake proof for Byzantine behavior
    pub(super) async fn analyze_stake_proof(
        &self,
        stake_proof: &StakeProof,
    ) -> TrustChainResult<Option<ByzantineViolation>> {
        // CANONICAL MODEL: PoStake is authorization (WHO), never a magnitude.
        // Byzantine check = a MISSING identity binding (the authorization is
        // malformed). There is NO stake-amount falsification heuristic because
        // there is no amount.
        if !stake_proof.is_structurally_valid() {
            warn!(
                "Malformed stake authorization detected for: {}",
                stake_proof.stake_holder_id
            );

            // Update pattern tracking
            {
                let mut patterns = self.patterns.write().await;
                *patterns
                    .invalid_stake_signatures
                    .entry(stake_proof.stake_holder_id.clone())
                    .or_insert(0) += 1;
            }

            return Ok(Some(ByzantineViolation::InvalidStakeSignature {
                stake_holder_id: stake_proof.stake_holder_id.clone(),
            }));
        }

        Ok(None)
    }

    /// Analyze time proof for Byzantine behavior
    pub(super) async fn analyze_time_proof(
        &self,
        time_proof: &TimeProof,
    ) -> TrustChainResult<Option<ByzantineViolation>> {
        // Check for time manipulation
        let max_acceptable_offset = Duration::from_secs(300); // 5 minutes
        if time_proof.network_time_offset > max_acceptable_offset {
            warn!(
                "Suspicious time offset detected: {:?}",
                time_proof.network_time_offset
            );

            // Update pattern tracking
            {
                let mut patterns = self.patterns.write().await;
                *patterns
                    .time_manipulation
                    .entry("time_offset_violation".to_string())
                    .or_insert(0) += 1;
            }

            return Ok(Some(ByzantineViolation::TimeManipulation {
                time_offset: time_proof.network_time_offset,
                suspicious_nonce: time_proof.nonce,
            }));
        }

        // Check for nonce reuse (potential replay)
        // In production, this would check against a nonce database
        if time_proof.nonce == 0 {
            warn!("Suspicious nonce value detected: {}", time_proof.nonce);
        }

        Ok(None)
    }

    /// Analyze space proof for Byzantine behavior
    pub(super) async fn analyze_space_proof(
        &self,
        space_proof: &SpaceProof,
    ) -> TrustChainResult<Option<ByzantineViolation>> {
        // Check for storage falsification
        if space_proof.total_size > space_proof.total_storage {
            warn!(
                "Storage falsification detected: claimed {} > capacity {}",
                space_proof.total_size, space_proof.total_storage
            );

            // Update pattern tracking
            {
                let mut patterns = self.patterns.write().await;
                *patterns
                    .storage_falsification
                    .entry(space_proof.node_id.clone())
                    .or_insert(0) += 1;
            }

            return Ok(Some(ByzantineViolation::StorageFalsification {
                claimed_storage: space_proof.total_size,
                actual_storage: space_proof.total_storage,
            }));
        }

        // CANONICAL MODEL: there is NO upper capacity bound. Capacity is a
        // descriptive asset attribute, never a proof field — a large claim is
        // not by itself Byzantine. The falsification check above (stored bytes
        // exceeding advertised capacity) is a self-consistency check on the
        // proof, which is the only thing PoSpace can be wrong about.

        Ok(None)
    }

    /// Analyze work proof for Byzantine behavior
    pub(super) async fn analyze_work_proof(
        &self,
        work_proof: &WorkProof,
    ) -> TrustChainResult<Option<ByzantineViolation>> {
        // CANONICAL MODEL: PoWork is the HASH of work done, never a capacity
        // claim. Work cheating = presenting a proof with NO real work hashed
        // (a zero work_hash), i.e. claiming work that was never performed.
        if work_proof.work_hash == [0u8; 32] {
            warn!(
                "Work proof with zero work hash (no work performed) for node {}",
                work_proof.owner_id
            );

            // Update pattern tracking
            {
                let mut patterns = self.patterns.write().await;
                *patterns
                    .work_cheating
                    .entry(work_proof.owner_id.clone())
                    .or_insert(0) += 1;
            }

            return Ok(Some(ByzantineViolation::WorkCheating {
                claimed_power: 0,
                actual_power: 0,
            }));
        }

        Ok(None)
    }

    /// Check for replay attacks
    pub(super) async fn check_replay_attack(
        &self,
        state_proof: &StateProof,
        node_id: &str,
    ) -> TrustChainResult<Option<ByzantineViolation>> {
        // In production, this would check against a database of used proofs
        // For now, we'll do a simple timestamp check

        let proof_age = state_proof
            .time_proof
            .time_verification_timestamp
            .elapsed()
            .unwrap_or(Duration::from_secs(0));

        // Proofs older than 1 hour are suspicious
        if proof_age > Duration::from_secs(3600) {
            warn!(
                "Potentially replayed proof detected for node {}: age={:?}",
                node_id, proof_age
            );

            // Update pattern tracking
            {
                let mut patterns = self.patterns.write().await;
                *patterns
                    .replay_attacks
                    .entry(node_id.to_string())
                    .or_insert(0) += 1;
            }

            return Ok(Some(ByzantineViolation::ReplayAttack {
                original_timestamp: state_proof.time_proof.time_verification_timestamp,
            }));
        }

        Ok(None)
    }

    /// Calculate Byzantine confidence score
    pub(super) async fn calculate_byzantine_confidence(
        &self,
        node_id: &str,
        current_violations: &[ByzantineViolation],
    ) -> TrustChainResult<f64> {
        let history = self.node_history.read().await;

        if let Some(node_history) = history.get(node_id) {
            // Calculate confidence based on violation rate and patterns
            let violation_rate = if node_history.proofs_submitted > 0 {
                node_history.invalid_proofs as f64 / node_history.proofs_submitted as f64
            } else {
                0.0
            };

            // Weight current violations more heavily
            let current_violation_weight = current_violations.len() as f64 * 0.3;

            // Calculate confidence score
            let mut confidence = violation_rate + current_violation_weight;

            // Add penalties for specific violation types
            if node_history.stake_violations > 3 {
                confidence += 0.2; // Stake violations are serious
            }
            if node_history.suspicious_patterns > 5 {
                confidence += 0.3; // Multiple patterns indicate Byzantine behavior
            }

            // Cap confidence at 1.0
            confidence = confidence.min(1.0);

            // Update node history with new confidence
            drop(history);
            let mut history_mut = self.node_history.write().await;
            if let Some(node_history_mut) = history_mut.get_mut(node_id) {
                node_history_mut.byzantine_confidence = confidence;
            }

            Ok(confidence)
        } else {
            // New node with current violations
            Ok(current_violations.len() as f64 * 0.2)
        }
    }
}
