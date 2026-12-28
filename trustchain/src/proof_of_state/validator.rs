// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Production State Proof Validator
//!
//! Real four-proof state authentication with misbehavior detection.
//! Each proof is binary pass/fail. ALL four must pass.
//! No voting, no quorum, no confidence scores.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use tracing::{error, info, warn};

mod single_proofs;
pub use single_proofs::{
    ProofOfSpaceValidator, ProofOfStakeValidator, ProofOfTimeValidator, ProofOfWorkValidator,
    StorageNodeInfo,
};

/// Production state proof authenticator with misbehavior detection
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StateAuthenticator {
    /// Misbehavior detector (identifies nodes whose proofs consistently fail)
    misbehavior_detector: MisbehaviorDetector,
    /// Validation metrics
    metrics: ValidationMetrics,
    /// Security configuration
    security_config: SecurityConfig,
}

/// Misbehavior detector - identifies nodes whose proofs consistently fail
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MisbehaviorDetector {
    /// Known malicious nodes
    malicious_nodes: HashMap<String, MaliciousNodeInfo>,
    /// Suspicious activity tracking
    suspicious_activity: HashMap<String, SuspiciousActivity>,
    /// Detection thresholds
    thresholds: MisbehaviorThresholds,
}

/// Malicious node information
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaliciousNodeInfo {
    pub node_id: String,
    pub detected_at: SystemTime,
    pub violation_type: SecurityViolationType,
    pub evidence: Vec<String>,
}

/// Suspicious activity tracking
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuspiciousActivity {
    pub failed_validations: u64,
    pub invalid_signatures: u64,
    pub timestamp_anomalies: u64,
    pub last_activity: SystemTime,
}

/// Security violation types
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SecurityViolationType {
    InvalidSignature,
    TimestampManipulation,
    FalseStakeProof,
    StorageCommitmentFraud,
    ComputationalFraud,
    DoubleSpending,
    NetworkPartitioning,
}

/// Misbehavior detection thresholds
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MisbehaviorThresholds {
    pub max_failed_validations: u64,
    pub max_timestamp_offset: Duration,
    pub detection_window: Duration,
}

/// Validation metrics
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ValidationMetrics {
    pub total_validations: u64,
    pub successful_validations: u64,
    pub failed_validations: u64,
    pub misbehavior_detections: u64,
    pub rejected_proofs: u64,
}

/// Security configuration.
///
/// CANONICAL MODEL: PoStake is authorization (WHO), never a magnitude. There is
/// no minimum-stake threshold — admission keys on a bound identity and fresh
/// proofs, not on a coin quantity that does not exist.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SecurityConfig {
    pub strict_mode: bool,
    pub require_all_proofs: bool,
    pub enable_misbehavior_detection: bool,
    pub maximum_time_variance: Duration,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            strict_mode: true,
            require_all_proofs: true,
            enable_misbehavior_detection: true,
            maximum_time_variance: Duration::from_secs(30),
        }
    }
}

impl Default for MisbehaviorThresholds {
    fn default() -> Self {
        Self {
            max_failed_validations: 3,
            max_timestamp_offset: Duration::from_secs(300),
            detection_window: Duration::from_secs(3600),
        }
    }
}

impl StateAuthenticator {
    pub fn new() -> Self {
        Self {
            misbehavior_detector: MisbehaviorDetector::new(),
            metrics: ValidationMetrics::default(),
            security_config: SecurityConfig::default(),
        }
    }

    /// Create production-grade authenticator with strict security
    pub fn production() -> Self {
        let mut authenticator = Self::new();
        authenticator.security_config.strict_mode = true;
        authenticator.security_config.require_all_proofs = true;
        authenticator
    }
}

impl Default for StateAuthenticator {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for MisbehaviorDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl MisbehaviorDetector {
    pub fn new() -> Self {
        Self {
            malicious_nodes: HashMap::new(),
            suspicious_activity: HashMap::new(),
            thresholds: MisbehaviorThresholds::default(),
        }
    }

    /// Detect potential misbehavior from a node whose proofs fail
    pub fn detect_misbehavior(&mut self, node_id: &str, violation: SecurityViolationType) -> bool {
        let activity = self
            .suspicious_activity
            .entry(node_id.to_string())
            .or_insert(SuspiciousActivity {
                failed_validations: 0,
                invalid_signatures: 0,
                timestamp_anomalies: 0,
                last_activity: SystemTime::now(),
            });

        // Update suspicious activity based on violation type
        match violation {
            SecurityViolationType::InvalidSignature => activity.invalid_signatures += 1,
            SecurityViolationType::TimestampManipulation => activity.timestamp_anomalies += 1,
            _ => activity.failed_validations += 1,
        }

        activity.last_activity = SystemTime::now();

        // Check if node exceeds misbehavior thresholds
        let is_malicious = activity.failed_validations >= self.thresholds.max_failed_validations
            || activity.invalid_signatures >= 5
            || activity.timestamp_anomalies >= 3;

        if is_malicious {
            warn!(
                "Misbehaving node detected: {} - Violation: {:?}",
                node_id, violation
            );
            self.mark_as_malicious(node_id, violation);
        }

        is_malicious
    }

    /// Mark node as malicious
    fn mark_as_malicious(&mut self, node_id: &str, violation: SecurityViolationType) {
        let malicious_info = MaliciousNodeInfo {
            node_id: node_id.to_string(),
            detected_at: SystemTime::now(),
            violation_type: violation.clone(),
            evidence: vec![format!("Automated detection: {:?}", violation)],
        };

        self.malicious_nodes
            .insert(node_id.to_string(), malicious_info);
        error!("Node {} marked as malicious and blocked", node_id);
    }

    /// Check if node is known malicious
    pub fn is_malicious(&self, node_id: &str) -> bool {
        self.malicious_nodes.contains_key(node_id)
    }
}

/// Production four-proof authenticator with real state proof validation
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FourProofValidator {
    pub space_validator: ProofOfSpaceValidator,
    pub stake_validator: ProofOfStakeValidator,
    pub work_validator: ProofOfWorkValidator,
    pub time_validator: ProofOfTimeValidator,
    /// Misbehavior detector
    pub misbehavior_detector: MisbehaviorDetector,
    /// Validation metrics
    pub metrics: ValidationMetrics,
    /// Security configuration
    pub security_config: SecurityConfig,
}

impl Default for FourProofValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl FourProofValidator {
    pub fn new() -> Self {
        Self {
            space_validator: ProofOfSpaceValidator::new(),
            stake_validator: ProofOfStakeValidator::new(),
            work_validator: ProofOfWorkValidator::new(),
            time_validator: ProofOfTimeValidator::new(),
            misbehavior_detector: MisbehaviorDetector::new(),
            metrics: ValidationMetrics::default(),
            security_config: SecurityConfig::default(),
        }
    }

    /// Create production authenticator with strict security requirements
    pub fn production() -> Self {
        let mut validator = Self::new();
        validator.security_config = SecurityConfig {
            strict_mode: true,
            require_all_proofs: true,
            enable_misbehavior_detection: true,
            maximum_time_variance: Duration::from_secs(15), // Strict timing
        };
        validator
    }

    /// PRODUCTION STATE PROOF VALIDATION - binary pass/fail
    pub async fn validate_state_proof(
        &mut self,
        proof: &crate::proof_of_state::StateProof,
    ) -> Result<crate::proof_of_state::StateProofResult> {
        use crate::proof_of_state::StateProofResult;
        use std::time::SystemTime;

        info!("Starting production state proof validation (strict mode)");
        let start_time = std::time::Instant::now();

        self.metrics.total_validations += 1;
        let mut failed_proofs = Vec::new();

        // Check for known malicious nodes FIRST
        let node_id = &proof.stake_proof.stake_holder_id;
        if self.misbehavior_detector.is_malicious(node_id) {
            error!(
                "SECURITY VIOLATION: Rejecting proof from known malicious node: {}",
                node_id
            );
            self.metrics.rejected_proofs += 1;
            return Ok(StateProofResult::Invalid {
                reason: format!("Malicious node detected: {node_id}"),
                failed_proofs: vec!["MALICIOUS_NODE".to_string()],
                validation_timestamp: SystemTime::now(),
            });
        }

        // 1. PROOF OF SPACE VALIDATION (WHERE)
        info!("Validating Proof of Space (WHERE)");
        let space_valid = self
            .space_validator
            .validate_production(&proof.space_proof)
            .await?;
        if !space_valid {
            failed_proofs.push("SPACE_PROOF_FAILED".to_string());
            self.misbehavior_detector
                .detect_misbehavior(node_id, SecurityViolationType::StorageCommitmentFraud);
        }

        // 2. PROOF OF STAKE VALIDATION (WHO)
        info!("Validating Proof of Stake (WHO)");
        let stake_valid = self
            .stake_validator
            .validate_production(&proof.stake_proof, &self.security_config)
            .await?;
        if !stake_valid {
            failed_proofs.push("STAKE_PROOF_FAILED".to_string());
            self.misbehavior_detector
                .detect_misbehavior(node_id, SecurityViolationType::FalseStakeProof);
        }

        // 3. PROOF OF WORK VALIDATION (WHAT)
        info!("Validating Proof of Work (WHAT)");
        let work_valid = self
            .work_validator
            .validate_production(&proof.work_proof)
            .await?;
        if !work_valid {
            failed_proofs.push("WORK_PROOF_FAILED".to_string());
            self.misbehavior_detector
                .detect_misbehavior(node_id, SecurityViolationType::ComputationalFraud);
        }

        // 4. PROOF OF TIME VALIDATION (WHEN)
        info!("Validating Proof of Time (WHEN)");
        let time_valid = self
            .time_validator
            .validate_production(&proof.time_proof, &self.security_config)
            .await?;
        if !time_valid {
            failed_proofs.push("TIME_PROOF_FAILED".to_string());
            self.misbehavior_detector
                .detect_misbehavior(node_id, SecurityViolationType::TimestampManipulation);
        }

        // ALL FOUR PROOFS MUST PASS - binary result
        let all_proofs_valid = space_valid && stake_valid && work_valid && time_valid;

        let validation_time = start_time.elapsed().as_millis();

        if all_proofs_valid {
            let _proof_hash = proof.hash()?;
            self.metrics.successful_validations += 1;

            info!("State proof validation PASSED ({}ms)", validation_time);
            Ok(StateProofResult::Valid {
                valid: true,
                validation_timestamp: SystemTime::now(),
                validation_duration: std::time::Duration::from_millis(validation_time as u64),
            })
        } else {
            self.metrics.failed_validations += 1;
            self.metrics.rejected_proofs += 1;

            error!(
                "State proof validation FAILED - Rejected proofs: {:?} ({}ms)",
                failed_proofs, validation_time
            );
            Ok(StateProofResult::Invalid {
                reason: format!(
                    "Production validation failed: {} out of 4 proofs invalid",
                    failed_proofs.len()
                ),
                failed_proofs,
                validation_timestamp: SystemTime::now(),
            })
        }
    }

    /// Get validation metrics for monitoring
    pub fn get_metrics(&self) -> &ValidationMetrics {
        &self.metrics
    }

    /// Get misbehavior detection report
    pub fn get_misbehavior_report(&self) -> HashMap<String, MaliciousNodeInfo> {
        self.misbehavior_detector.malicious_nodes.clone()
    }
}
