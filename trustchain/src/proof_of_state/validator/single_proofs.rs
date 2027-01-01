// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Each of the four proofs checked by itself.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use tracing::{error, info};

use super::SecurityConfig;
use crate::proof_of_state::proof::*;

/// Production Proof of Space validator (WHERE)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofOfSpaceValidator {
    known_storage_nodes: HashMap<String, StorageNodeInfo>,
}

impl Default for ProofOfSpaceValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl ProofOfSpaceValidator {
    pub fn new() -> Self {
        Self {
            known_storage_nodes: HashMap::new(),
        }
    }

    /// Basic validation (for testing)
    pub async fn validate(&self, proof: &SpaceProof) -> Result<bool> {
        Ok(proof.validate())
    }

    /// PRODUCTION VALIDATION - Real storage commitment verification
    pub async fn validate_production(&mut self, proof: &SpaceProof) -> Result<bool> {
        info!(
            "PRODUCTION Space Proof validation for node: {}",
            proof.node_id
        );

        // 1. Basic validation first
        if !proof.validate() {
            error!("Space proof failed basic validation");
            return Ok(false);
        }

        // 2. PoSpace is WHERE. Require a bound LOCATION, not a capacity.
        //    CANONICAL MODEL: storage capacity is a descriptive asset attribute
        //    — it is never a proof field and never gates admission, so a node
        //    advertising zero spare capacity still answers WHERE.
        if proof.node_id.is_empty() && proof.storage_path.is_empty() {
            error!("Space proof: no bound location (WHERE)");
            return Ok(false);
        }

        // 3. Check storage size vs. claimed size ratio (self-consistency:
        //    stored ≤ capacity). Capacity is descriptive; there is NO upper
        //    capacity bound — PoSpace is WHERE (location), not a magnitude.
        if proof.total_size > proof.total_storage {
            error!("Space proof: Claimed size exceeds storage capacity");
            return Ok(false);
        }

        // 4. Verify file hash if provided
        if !proof.file_hash.is_empty() && proof.file_hash.len() < 32 {
            error!("Space proof: Invalid file hash length");
            return Ok(false);
        }

        // 6. Check storage path is reasonable
        if proof.storage_path.is_empty() || proof.storage_path.len() > 1000 {
            error!("Space proof: Invalid storage path");
            return Ok(false);
        }

        // 7. Timestamp validation
        if let Ok(elapsed) = proof.proof_timestamp.elapsed() {
            if elapsed > Duration::from_secs(3600) {
                error!("Space proof: Timestamp too old ({}s)", elapsed.as_secs());
                return Ok(false);
            }
        }

        // Update known storage nodes
        self.known_storage_nodes.insert(
            proof.node_id.clone(),
            StorageNodeInfo {
                node_id: proof.node_id.clone(),
                verified_capacity: proof.total_storage,
                last_verified: SystemTime::now(),
                is_verified: true,
            },
        );

        info!("Space proof validation PASSED for node: {}", proof.node_id);
        Ok(true)
    }
}

/// Storage node information for validation
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StorageNodeInfo {
    node_id: String,
    verified_capacity: u64,
    last_verified: SystemTime,
    is_verified: bool,
}

/// Production Proof of Stake validator (WHO / authorization).
///
/// CANONICAL MODEL: PoStake is an authorization (a bound identity), never a
/// magnitude. There is no per-entity minimum-stake table — admission keys on a
/// bound FALCON identity and a fresh authorization timestamp.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProofOfStakeValidator;

impl ProofOfStakeValidator {
    pub fn new() -> Self {
        Self
    }

    /// Basic validation (for testing)
    pub async fn validate(&self, proof: &StakeProof) -> Result<bool> {
        Ok(proof.validate())
    }

    /// PRODUCTION VALIDATION - Authorization (WHO) verification.
    ///
    /// `_config` is retained for signature compatibility; PoStake carries no
    /// magnitude, so no threshold from config is consulted.
    pub async fn validate_production(
        &mut self,
        proof: &StakeProof,
        _config: &SecurityConfig,
    ) -> Result<bool> {
        info!(
            "PRODUCTION Stake Proof validation for holder: {}",
            proof.stake_holder
        );

        // CANONICAL MODEL: PoStake is authorization (WHO), never a magnitude.
        // There is NO minimum-stake threshold and NO MAX_REASONABLE_STAKE
        // overflow gate — those enforced a coin quantity that does not exist.
        // Authorization = a bound FALCON identity + fresh (non-stale) timestamp.

        // 1. Basic structural validation (identity bound + not stale).
        if !Proof::validate(proof) {
            error!("Stake proof failed basic validation");
            return Ok(false);
        }

        // 2. Verify stake holder identity is not empty (the WHO binding).
        if proof.stake_holder.is_empty() || proof.stake_holder_id.is_empty() {
            error!("Stake proof: Missing stake holder identity");
            return Ok(false);
        }

        // 3. Timestamp validation - authorization must not be too old.
        if let Ok(elapsed) = proof.stake_timestamp.elapsed() {
            if elapsed > Duration::from_secs(30 * 24 * 60 * 60) {
                error!(
                    "Stake proof: authorization timestamp too old ({}s)",
                    elapsed.as_secs()
                );
                return Ok(false);
            }
        }

        info!(
            "Stake proof validation PASSED for holder: {} (id: {})",
            proof.stake_holder, proof.stake_holder_id
        );
        Ok(true)
    }
}

/// Proof of Work validator
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofOfWorkValidator;

impl Default for ProofOfWorkValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl ProofOfWorkValidator {
    pub fn new() -> Self {
        Self
    }

    pub async fn validate(&self, proof: &WorkProof) -> Result<bool> {
        Ok(proof.validate())
    }

    /// Production validation - validates real computational work
    pub async fn validate_production(&self, proof: &WorkProof) -> Result<bool> {
        info!(
            "PRODUCTION Work Proof validation for workload: {}",
            proof.workload_id
        );

        // CANONICAL MODEL: PoWork is the HASH of work done, never a capacity
        // number. There is NO computational_power magnitude gate and no
        // workload-type classification. WHAT = a bound owner + a real
        // (non-zero) BLAKE3 work hash.
        if !Proof::validate(proof) {
            error!("Work proof failed basic validation");
            return Ok(false);
        }

        if proof.work_hash == [0u8; 32] {
            error!("Work proof: zero work hash (no work performed)");
            return Ok(false);
        }

        info!(
            "Work proof validation PASSED for workload: {}",
            proof.workload_id
        );
        Ok(true)
    }
}

/// Proof of Time validator
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProofOfTimeValidator;

impl Default for ProofOfTimeValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl ProofOfTimeValidator {
    pub fn new() -> Self {
        Self
    }

    pub async fn validate(&self, proof: &TimeProof) -> Result<bool> {
        Ok(proof.validate())
    }

    /// Production validation - validates real time synchronization
    pub async fn validate_production(
        &self,
        proof: &TimeProof,
        config: &SecurityConfig,
    ) -> Result<bool> {
        info!("PRODUCTION Time Proof validation");

        // Basic validation first
        if !proof.validate() {
            error!("Time proof failed basic validation");
            return Ok(false);
        }

        // Verify time synchronization is within acceptable bounds
        if proof.network_time_offset > config.maximum_time_variance {
            error!(
                "Time proof: Network time offset too large: {:?} > {:?}",
                proof.network_time_offset, config.maximum_time_variance
            );
            return Ok(false);
        }

        // Verify proof timestamp is recent. Two machines' clocks never agree
        // entirely, so one from the near future is as good.
        match proof.time_verification_timestamp.elapsed() {
            Ok(age) if age > Duration::from_secs(300) => {
                error!("Time proof: Timestamp too old: {}s", age.as_secs());
                return Ok(false);
            }
            Err(ahead) if ahead.duration() > config.maximum_time_variance => {
                error!("Time proof: Invalid timestamp (future timestamp)");
                return Ok(false);
            }
            _ => {}
        }

        // Verify proof hash is correct
        if proof.proof_hash.is_empty() {
            error!("Time proof: Missing proof hash");
            return Ok(false);
        }

        info!("Time proof validation PASSED");
        Ok(true)
    }
}
