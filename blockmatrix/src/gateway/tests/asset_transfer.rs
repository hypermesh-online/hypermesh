// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn sample_transfer() -> AssetTransfer {
    AssetTransfer::new(
        "tx-001".to_string(),
        AssetId::from("asset-abc"),
        BlockchainScope::Device,
        BlockchainScope::Network,
    )
}

#[test]
fn test_new_transfer_defaults() {
    let t = sample_transfer();
    assert_eq!(t.status, TransferStatus::Pending);
    assert!(!t.source_proofs_verified);
    assert!(!t.target_proofs_verified);
    assert!(t.source_proofs_required.contains(&ProofType::Space));
    assert!(t.source_proofs_required.contains(&ProofType::Stake));
    assert!(t.target_proofs_required.contains(&ProofType::Space));
    assert!(t.target_proofs_required.contains(&ProofType::Stake));
}

#[test]
fn test_happy_path_lifecycle() {
    let mut t = sample_transfer();

    t.lock().expect("test: lock should succeed");
    assert_eq!(t.status, TransferStatus::Locked);

    t.source_proofs_verified = true;
    t.target_proofs_verified = true;

    t.begin_transit()
        .expect("test: begin_transit should succeed");
    assert_eq!(t.status, TransferStatus::InTransit);

    t.confirm().expect("test: confirm should succeed");
    assert_eq!(t.status, TransferStatus::Confirmed);
}

#[test]
fn test_transit_requires_proofs() {
    let mut t = sample_transfer();
    t.lock().expect("test: lock");

    // Proofs not yet verified
    let err = t.begin_transit().unwrap_err();
    assert!(matches!(err, GatewayError::ProofValidationFailed { .. }));
}

#[test]
fn test_invalid_lock_from_confirmed() {
    let mut t = sample_transfer();
    t.lock().expect("test: lock");
    t.source_proofs_verified = true;
    t.target_proofs_verified = true;
    t.begin_transit().expect("test: transit");
    t.confirm().expect("test: confirm");

    let err = t.lock().unwrap_err();
    assert!(matches!(err, GatewayError::InvalidStatusTransition { .. }));
}

#[test]
fn test_fail_and_rollback() {
    let mut t = sample_transfer();
    t.lock().expect("test: lock");

    t.fail("network timeout".to_string()).expect("test: fail");
    assert_eq!(t.status, TransferStatus::Failed);
    assert_eq!(t.failure_reason.as_deref(), Some("network timeout"));

    t.rollback().expect("test: rollback");
    assert_eq!(t.status, TransferStatus::RolledBack);
}

#[test]
fn test_cannot_fail_after_confirmed() {
    let mut t = sample_transfer();
    t.lock().expect("test: lock");
    t.source_proofs_verified = true;
    t.target_proofs_verified = true;
    t.begin_transit().expect("test: transit");
    t.confirm().expect("test: confirm");

    let err = t.fail("oops".to_string()).unwrap_err();
    assert!(matches!(err, GatewayError::InvalidStatusTransition { .. }));
}

#[test]
fn test_cannot_rollback_without_failure() {
    let mut t = sample_transfer();
    let err = t.rollback().unwrap_err();
    assert!(matches!(err, GatewayError::InvalidStatusTransition { .. }));
}

#[test]
fn test_display_transfer_status() {
    assert_eq!(TransferStatus::Pending.to_string(), "Pending");
    assert_eq!(TransferStatus::Locked.to_string(), "Locked");
    assert_eq!(TransferStatus::InTransit.to_string(), "InTransit");
    assert_eq!(TransferStatus::Confirmed.to_string(), "Confirmed");
    assert_eq!(TransferStatus::Failed.to_string(), "Failed");
    assert_eq!(TransferStatus::RolledBack.to_string(), "RolledBack");
}

#[tokio::test]
async fn test_default_validator_accepts_valid() {
    let t = sample_transfer();
    let v = DefaultTransferValidator;
    let result = v.validate_transfer(&t).await.expect("test: validate");
    assert!(result);
}

#[tokio::test]
async fn test_default_validator_rejects_missing_proofs() {
    let mut t = sample_transfer();
    t.source_proofs_required.clear();

    let v = DefaultTransferValidator;
    let result = v.validate_transfer(&t).await.expect("test: validate");
    assert!(!result);
}

// --- PosTransferValidator tests ---

#[tokio::test]
async fn test_pos_transfer_validator_accepts_valid_proofs() {
    let validator = PosTransferValidator;
    let mut transfer = sample_transfer();
    transfer.source_proof_bytes = vec![0xAA; 1024];
    transfer.target_proof_bytes = vec![0xBB; 1024];

    let result = validator
        .validate_transfer(&transfer)
        .await
        .expect("test: validate");
    assert!(result);
}

#[tokio::test]
async fn test_pos_transfer_validator_rejects_empty_proofs() {
    let validator = PosTransferValidator;
    let transfer = sample_transfer();
    // source_proof_bytes and target_proof_bytes default to empty

    let result = validator.validate_transfer(&transfer).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_pos_transfer_validator_rejects_identical_proofs() {
    let validator = PosTransferValidator;
    let mut transfer = sample_transfer();
    transfer.source_proof_bytes = vec![0xCC; 1024];
    transfer.target_proof_bytes = vec![0xCC; 1024]; // Same as source

    let result = validator.validate_transfer(&transfer).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_pos_transfer_validator_rejects_small_proofs() {
    let validator = PosTransferValidator;
    let mut transfer = sample_transfer();
    transfer.source_proof_bytes = vec![0xDD; 10]; // Too small
    transfer.target_proof_bytes = vec![0xEE; 10];

    let result = validator.validate_transfer(&transfer).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_pos_transfer_validator_rejects_missing_space_proof() {
    let validator = PosTransferValidator;
    let mut transfer = sample_transfer();
    transfer.source_proof_bytes = vec![0xAA; 512];
    transfer.target_proof_bytes = vec![0xBB; 512];
    // Remove Space from source requirements
    transfer.source_proofs_required = vec![ProofType::Stake];

    let result = validator
        .validate_transfer(&transfer)
        .await
        .expect("test: validate");
    assert!(!result);
}

#[tokio::test]
async fn test_pos_transfer_validator_rejects_missing_stake_proof() {
    let validator = PosTransferValidator;
    let mut transfer = sample_transfer();
    transfer.source_proof_bytes = vec![0xAA; 512];
    transfer.target_proof_bytes = vec![0xBB; 512];
    // Remove Stake from target requirements
    transfer.target_proofs_required = vec![ProofType::Space];

    let result = validator
        .validate_transfer(&transfer)
        .await
        .expect("test: validate");
    assert!(!result);
}

// --- Blockchain entry serialization tests ---

#[test]
fn test_transfer_lock_entry_serialization() {
    let entry = TransferLockEntry {
        transfer_id: "gw-tx-1".into(),
        asset_id: "asset-123".into(),
        source_scope: BlockchainScope::Device,
        target_scope: BlockchainScope::Network,
        locked_at: 1_234_567_890,
        proof_hash: [0xFF; 32],
    };
    let json = serde_json::to_string(&entry).expect("test: serialize");
    let parsed: TransferLockEntry = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(parsed.transfer_id, "gw-tx-1");
    assert_eq!(parsed.asset_id, "asset-123");
    assert_eq!(parsed.source_scope, BlockchainScope::Device);
    assert_eq!(parsed.target_scope, BlockchainScope::Network);
    assert_eq!(parsed.locked_at, 1_234_567_890);
    assert_eq!(parsed.proof_hash, [0xFF; 32]);
}

#[test]
fn test_transfer_registration_entry_serialization() {
    let entry = TransferRegistrationEntry {
        transfer_id: "gw-tx-2".into(),
        asset_id: "asset-456".into(),
        source_scope: BlockchainScope::Network,
        target_scope: BlockchainScope::Device,
        registered_at: 1_234_567_900,
        proof_hash: [0xAB; 32],
    };
    let json = serde_json::to_string(&entry).expect("test: serialize");
    let parsed: TransferRegistrationEntry = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(parsed.transfer_id, "gw-tx-2");
    assert_eq!(parsed.registered_at, 1_234_567_900);
}

#[test]
fn test_transfer_release_entry_serialization() {
    let entry = TransferReleaseEntry {
        transfer_id: "gw-tx-3".into(),
        asset_id: "asset-789".into(),
        released_at: 1_234_568_000,
        reason: "timeout".into(),
    };
    let json = serde_json::to_string(&entry).expect("test: serialize");
    let parsed: TransferReleaseEntry = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(parsed.transfer_id, "gw-tx-3");
    assert_eq!(parsed.reason, "timeout");
}

#[test]
fn test_asset_transfer_proof_bytes_default() {
    let t = sample_transfer();
    assert!(t.source_proof_bytes.is_empty());
    assert!(t.target_proof_bytes.is_empty());
}

#[test]
fn test_asset_transfer_serde_backward_compat() {
    // Simulate old serialized data without proof_bytes fields
    let json = r#"{
            "transfer_id": "old-tx",
            "asset_id": "old-asset",
            "source_scope": "Device",
            "target_scope": "Network",
            "status": "Pending",
            "source_proofs_required": ["Space", "Stake"],
            "target_proofs_required": ["Space", "Stake"],
            "source_proofs_verified": false,
            "target_proofs_verified": false,
            "created_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
            "updated_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
            "failure_reason": null
        }"#;
    let parsed: AssetTransfer = serde_json::from_str(json).expect("test: deserialize old format");
    assert_eq!(parsed.transfer_id, "old-tx");
    assert!(parsed.source_proof_bytes.is_empty());
    assert!(parsed.target_proof_bytes.is_empty());
}
