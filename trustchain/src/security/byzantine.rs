// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Byzantine Fault Detection with State Proof Integration
//!
//! Detects Byzantine behavior in state proofs and certificate operations

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

use crate::errors::Result as TrustChainResult;
use crate::proof_of_state::StateProof;

mod analysis;

/// Byzantine fault detector with state proof integration
pub struct ByzantineDetector {
    /// Detection threshold (0.0 - 1.0)
    threshold: f64,
    /// Node behavior history
    node_history: Arc<RwLock<HashMap<String, NodeBehaviorHistory>>>,
    /// Detection patterns
    patterns: Arc<RwLock<DetectionPatterns>>,
    /// Detection statistics
    stats: Arc<RwLock<ByzantineDetectionStats>>,
}

/// Node behavior history for Byzantine detection
#[derive(Clone, Debug)]
pub struct NodeBehaviorHistory {
    /// Node ID
    pub node_id: String,
    /// Total state proofs submitted
    pub proofs_submitted: u64,
    /// Invalid proofs detected
    pub invalid_proofs: u64,
    /// Stake proof violations
    pub stake_violations: u64,
    /// Time proof violations
    pub time_violations: u64,
    /// Space proof violations
    pub space_violations: u64,
    /// Work proof violations
    pub work_violations: u64,
    /// Suspicious patterns detected
    pub suspicious_patterns: u64,
    /// Last activity timestamp
    pub last_activity: SystemTime,
    /// Byzantine confidence score (0.0 - 1.0)
    pub byzantine_confidence: f64,
}

impl Default for NodeBehaviorHistory {
    fn default() -> Self {
        Self {
            node_id: String::new(),
            proofs_submitted: 0,
            invalid_proofs: 0,
            stake_violations: 0,
            time_violations: 0,
            space_violations: 0,
            work_violations: 0,
            suspicious_patterns: 0,
            last_activity: SystemTime::now(),
            byzantine_confidence: 0.0,
        }
    }
}

/// Detection patterns for Byzantine behavior
#[derive(Clone, Debug, Default)]
pub struct DetectionPatterns {
    /// Repeated invalid stake signatures
    pub invalid_stake_signatures: HashMap<String, u64>,
    /// Time manipulation attempts
    pub time_manipulation: HashMap<String, u64>,
    /// Storage proof falsification
    pub storage_falsification: HashMap<String, u64>,
    /// Work proof cheating
    pub work_cheating: HashMap<String, u64>,
    /// State proof replay attacks
    pub replay_attacks: HashMap<String, u64>,
}

/// Byzantine detection statistics
#[derive(Clone, Debug, Default)]
pub struct ByzantineDetectionStats {
    /// Total detections performed
    pub total_detections: u64,
    /// Byzantine behavior detected
    pub byzantine_detected: u64,
    /// False positive rate
    pub false_positive_rate: f64,
    /// Detection accuracy
    pub detection_accuracy: f64,
    /// Average detection time (ms)
    pub avg_detection_time_ms: u64,
}

/// Byzantine detection result
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ByzantineDetectionResult {
    NotDetected,
    Detected {
        /// Node ID of Byzantine actor
        node_id: String,
        /// Confidence level (0.0 - 1.0)
        confidence: f64,
        /// Detection reasons
        reasons: Vec<ByzantineViolation>,
        /// Detection timestamp
        detected_at: SystemTime,
    },
}

/// Byzantine violation types
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ByzantineViolation {
    /// Invalid stake proof signature
    InvalidStakeSignature { stake_holder_id: String },
    /// Time manipulation detected
    TimeManipulation {
        time_offset: Duration,
        suspicious_nonce: u64,
    },
    /// Storage proof falsification
    StorageFalsification {
        claimed_storage: u64,
        actual_storage: u64,
    },
    /// Work proof cheating
    WorkCheating {
        claimed_power: u64,
        actual_power: u64,
    },
    /// State proof replay attack
    ReplayAttack { original_timestamp: SystemTime },
    /// Inconsistent proof data
    InconsistentProofData { proof_type: String, details: String },
}

/// Byzantine detection summary for dashboard
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ByzantineDetectionSummary {
    /// Total nodes monitored
    pub nodes_monitored: u64,
    /// Nodes with Byzantine behavior
    pub byzantine_nodes: u64,
    /// Active Byzantine detections
    pub active_detections: u64,
    /// Detection accuracy rate
    pub accuracy_rate: f64,
    /// Top suspicious nodes
    pub top_suspicious_nodes: Vec<SuspiciousNode>,
}

/// Suspicious node information
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuspiciousNode {
    /// Node ID
    pub node_id: String,
    /// Number of failed verifications
    pub failed_verifications: u32,
    /// Recent violations
    pub recent_violations: u64,
    /// Last violation timestamp
    pub last_violation: SystemTime,
}

impl ByzantineDetector {
    /// Create new Byzantine detector
    pub async fn new(threshold: f64) -> TrustChainResult<Self> {
        info!(
            "Initializing Byzantine fault detector with threshold: {:.2}",
            threshold
        );

        Ok(Self {
            threshold,
            node_history: Arc::new(RwLock::new(HashMap::new())),
            patterns: Arc::new(RwLock::new(DetectionPatterns::default())),
            stats: Arc::new(RwLock::new(ByzantineDetectionStats::default())),
        })
    }

    /// Detect Byzantine behavior in state proof
    pub async fn detect_byzantine_behavior(
        &self,
        state_proof: &StateProof,
        operation: &str,
    ) -> TrustChainResult<ByzantineDetectionResult> {
        let start_time = std::time::Instant::now();

        debug!(
            "Performing Byzantine detection for operation: {}",
            operation
        );

        // Update detection statistics
        {
            let mut stats = self.stats.write().await;
            stats.total_detections += 1;
        }

        // Extract node ID from stake proof
        let node_id = state_proof.stake_proof.stake_holder_id.clone();

        // Analyze each proof component for Byzantine behavior
        let mut violations = Vec::new();

        // Check stake proof
        if let Some(violation) = self.analyze_stake_proof(&state_proof.stake_proof).await? {
            violations.push(violation);
        }

        // Check time proof
        if let Some(violation) = self.analyze_time_proof(&state_proof.time_proof).await? {
            violations.push(violation);
        }

        // Check space proof
        if let Some(violation) = self.analyze_space_proof(&state_proof.space_proof).await? {
            violations.push(violation);
        }

        // Check work proof
        if let Some(violation) = self.analyze_work_proof(&state_proof.work_proof).await? {
            violations.push(violation);
        }

        // Check for replay attacks
        if let Some(violation) = self.check_replay_attack(state_proof, &node_id).await? {
            violations.push(violation);
        }

        // Update node behavior history
        self.update_node_history(&node_id, &violations).await?;

        // Calculate Byzantine confidence
        let confidence = self
            .calculate_byzantine_confidence(&node_id, &violations)
            .await?;

        // Update detection timing
        let detection_time = start_time.elapsed().as_millis() as u64;
        {
            let mut stats = self.stats.write().await;
            stats.avg_detection_time_ms = (stats.avg_detection_time_ms + detection_time) / 2;
        }

        let result = if confidence >= self.threshold {
            warn!(
                "Byzantine behavior detected for node {}: confidence={:.2}, violations={}",
                node_id,
                confidence,
                violations.len()
            );

            // Update detection statistics
            {
                let mut stats = self.stats.write().await;
                stats.byzantine_detected += 1;
            }

            ByzantineDetectionResult::Detected {
                node_id: node_id.clone(),
                confidence,
                reasons: violations,
                detected_at: SystemTime::now(),
            }
        } else {
            debug!(
                "No Byzantine behavior detected for node {}: confidence={:.2}",
                node_id, confidence
            );
            ByzantineDetectionResult::NotDetected
        };

        debug!(
            "Byzantine detection completed for {} in {}ms",
            operation, detection_time
        );
        Ok(result)
    }

    /// Update node behavior history
    async fn update_node_history(
        &self,
        node_id: &str,
        violations: &[ByzantineViolation],
    ) -> TrustChainResult<()> {
        let mut history = self.node_history.write().await;
        let node_history =
            history
                .entry(node_id.to_string())
                .or_insert_with(|| NodeBehaviorHistory {
                    node_id: node_id.to_string(),
                    ..Default::default()
                });

        // Update counters
        node_history.proofs_submitted += 1;
        node_history.last_activity = SystemTime::now();

        // Process violations
        for violation in violations {
            node_history.invalid_proofs += 1;

            match violation {
                ByzantineViolation::InvalidStakeSignature { .. } => {
                    node_history.stake_violations += 1;
                }
                ByzantineViolation::TimeManipulation { .. } => {
                    node_history.time_violations += 1;
                }
                ByzantineViolation::StorageFalsification { .. } => {
                    node_history.space_violations += 1;
                }
                ByzantineViolation::WorkCheating { .. } => {
                    node_history.work_violations += 1;
                }
                ByzantineViolation::ReplayAttack { .. } => {
                    node_history.suspicious_patterns += 1;
                }
                ByzantineViolation::InconsistentProofData { .. } => {
                    node_history.suspicious_patterns += 1;
                }
            }
        }

        debug!(
            "Updated behavior history for node {}: {} violations",
            node_id,
            violations.len()
        );
        Ok(())
    }

    /// Get detection summary for dashboard
    pub async fn get_detection_summary(&self) -> TrustChainResult<ByzantineDetectionSummary> {
        let history = self.node_history.read().await;
        let stats = self.stats.read().await;

        let nodes_monitored = history.len() as u64;
        let byzantine_nodes = history
            .values()
            .filter(|h| h.byzantine_confidence >= self.threshold)
            .count() as u64;

        let active_detections = byzantine_nodes; // For now, all Byzantine nodes are "active"

        let accuracy_rate = stats.detection_accuracy;

        // Get top 5 suspicious nodes
        let mut suspicious_nodes: Vec<_> = history
            .values()
            .filter(|h| h.byzantine_confidence > 0.1) // Only nodes with some suspicion
            .map(|h| SuspiciousNode {
                node_id: h.node_id.clone(),
                failed_verifications: h.invalid_proofs as u32,
                recent_violations: h.invalid_proofs,
                last_violation: h.last_activity,
            })
            .collect();

        suspicious_nodes.sort_by_key(|node| std::cmp::Reverse(node.failed_verifications));
        suspicious_nodes.truncate(5);

        Ok(ByzantineDetectionSummary {
            nodes_monitored,
            byzantine_nodes,
            active_detections,
            accuracy_rate,
            top_suspicious_nodes: suspicious_nodes,
        })
    }

    /// Get Byzantine detection statistics
    pub async fn get_stats(&self) -> ByzantineDetectionStats {
        self.stats.read().await.clone()
    }
}

#[cfg(test)]
#[path = "tests/byzantine.rs"]
mod tests;
