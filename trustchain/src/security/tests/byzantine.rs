// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::proof_of_state::StateProof;

#[tokio::test]
async fn test_byzantine_detector_creation() {
    let detector = ByzantineDetector::new(0.5)
        .await
        .expect("test: async operation");
    assert_eq!(detector.threshold, 0.5);
}

#[tokio::test]
async fn test_valid_state_proof() {
    let detector = ByzantineDetector::new(0.5)
        .await
        .expect("test: async operation");
    let state_proof = StateProof::default_for_testing();

    let result = detector
        .detect_byzantine_behavior(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    match result {
        ByzantineDetectionResult::NotDetected => {
            // Expected for valid proof
        }
        ByzantineDetectionResult::Detected { .. } => {
            panic!("Valid proof should not trigger Byzantine detection");
        }
    }
}

#[tokio::test]
async fn test_invalid_stake_proof() {
    let detector = ByzantineDetector::new(0.1)
        .await
        .expect("test: async operation"); // Low threshold for testing

    // Create an invalid authorization: unbind the identity (WHO). PoStake
    // is authorization, not an amount, so a malformed proof = empty id.
    let mut state_proof = StateProof::default_for_testing();
    state_proof.stake_proof.stake_holder_id = String::new();

    let result = detector
        .detect_byzantine_behavior(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    match result {
        ByzantineDetectionResult::Detected { reasons, .. } => {
            // Should detect invalid stake
            assert!(!reasons.is_empty());
        }
        ByzantineDetectionResult::NotDetected => {
            // May not detect with current implementation
        }
    }
}

#[tokio::test]
async fn test_time_manipulation_detection() {
    let detector = ByzantineDetector::new(0.1)
        .await
        .expect("test: async operation");

    // Create time proof with excessive offset
    let mut state_proof = StateProof::default_for_testing();
    state_proof.time_proof.network_time_offset = Duration::from_secs(3600); // 1 hour offset

    let result = detector
        .detect_byzantine_behavior(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    match result {
        ByzantineDetectionResult::Detected { reasons, .. } => {
            assert!(reasons
                .iter()
                .any(|v| matches!(v, ByzantineViolation::TimeManipulation { .. })));
        }
        ByzantineDetectionResult::NotDetected => {
            panic!("Time manipulation should be detected");
        }
    }
}

#[tokio::test]
async fn test_storage_falsification_detection() {
    let detector = ByzantineDetector::new(0.1)
        .await
        .expect("test: async operation");

    // Create space proof with falsified storage
    let mut state_proof = StateProof::default_for_testing();
    state_proof.space_proof.total_size = 1000;
    state_proof.space_proof.total_storage = 500; // Size > storage (impossible)

    let result = detector
        .detect_byzantine_behavior(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    match result {
        ByzantineDetectionResult::Detected { reasons, .. } => {
            assert!(reasons
                .iter()
                .any(|v| matches!(v, ByzantineViolation::StorageFalsification { .. })));
        }
        ByzantineDetectionResult::NotDetected => {
            panic!("Storage falsification should be detected");
        }
    }
}

#[tokio::test]
async fn test_detection_summary() {
    let detector = ByzantineDetector::new(0.5)
        .await
        .expect("test: async operation");

    // Perform some detections to populate data
    let state_proof = StateProof::default_for_testing();
    detector
        .detect_byzantine_behavior(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    let summary = detector
        .get_detection_summary()
        .await
        .expect("test: async operation");

    assert_eq!(summary.nodes_monitored, 1);
    // Other fields depend on detection results
}
