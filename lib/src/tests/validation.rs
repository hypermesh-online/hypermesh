// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::types::{MatrixPosition, NodeId};
use std::time::Duration;

fn valid_space() -> SpaceProof {
    let mut p = SpaceProof::new("node-alpha".to_string(), "/hypermesh/a".to_string(), 4096);
    p.total_size = 1024;
    p.file_hash = "abcd".to_string();
    p
}

fn valid_stake() -> StakeProof {
    StakeProof::new("holder-alpha".to_string(), "node-alpha".to_string())
}

fn valid_work() -> WorkProof {
    WorkProof::from_work("node-alpha".to_string(), "wl-1".to_string(), b"work")
}

fn valid_time() -> TimeProof {
    TimeProof::new(Duration::from_millis(150))
}

// --- NodeId ---

#[test]
fn node_id_valid() {
    let id = NodeId::from_public_key(b"test-key");
    assert!(id.validate().is_ok());
}

#[test]
fn node_id_zeroed_invalid() {
    let id = NodeId::zeroed();
    assert!(id.validate().is_err());
}

#[test]
fn node_id_nonzero_valid() {
    let id = NodeId::from_bytes([1u8; 32]);
    assert!(id.validate().is_ok());
}

// --- AssetId ---

#[test]
fn asset_id_valid() {
    assert!(AssetId::from("asset-001").validate().is_ok());
}

#[test]
fn asset_id_empty() {
    assert!(AssetId::from("").validate().is_err());
}

// --- MatrixPosition ---

#[test]
fn matrix_position_valid() {
    let pos = MatrixPosition {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };
    assert!(pos.is_finite());
    assert!(pos.validate().is_ok());
}

#[test]
fn matrix_position_nan() {
    let pos = MatrixPosition {
        x: f64::NAN,
        y: 0.0,
        z: 0.0,
    };
    assert!(!pos.is_finite());
    assert!(pos.validate().is_err());
}

#[test]
fn matrix_position_infinity() {
    let pos = MatrixPosition {
        x: 0.0,
        y: f64::INFINITY,
        z: 0.0,
    };
    assert!(pos.validate().is_err());
}

// --- NetworkId ---

#[test]
fn network_id_valid() {
    let id = NetworkId([1u8; 16]);
    assert!(!id.is_zero());
    assert!(id.validate().is_ok());
}

#[test]
fn network_id_zero() {
    let id = NetworkId([0u8; 16]);
    assert!(id.is_zero());
    assert!(id.validate().is_err());
}

// --- Validatable impls ---

#[test]
fn space_proof_valid() {
    assert!(valid_space().validate().is_ok());
}

#[test]
fn space_proof_stored_exceeds_capacity() {
    let mut sp = valid_space();
    sp.total_size = 9999;
    sp.total_storage = 100;
    assert!(sp.validate().is_err());
}

#[test]
fn space_proof_tiny_capacity_is_ok() {
    // Capacity is descriptive, never gated against a minimum.
    let mut sp = valid_space();
    sp.total_storage = 1;
    sp.total_size = 0;
    assert!(sp.validate().is_ok());
}

#[test]
fn stake_proof_valid() {
    assert!(valid_stake().validate().is_ok());
}

#[test]
fn stake_proof_empty_identity_invalid() {
    // Authorization requires a bound identity (WHO), not a magnitude.
    let mut sp = valid_stake();
    sp.stake_holder_id = String::new();
    assert!(sp.validate().is_err());
}

#[test]
fn work_proof_valid() {
    assert!(valid_work().validate().is_ok());
}

#[test]
fn work_proof_zero_hash_invalid() {
    let mut wp = valid_work();
    wp.work_hash = [0u8; 32];
    assert!(wp.validate().is_err());
}

#[test]
fn time_proof_valid() {
    assert!(valid_time().validate().is_ok());
}

#[test]
fn time_proof_empty_hash() {
    let mut tp = valid_time();
    tp.proof_hash = vec![];
    assert!(tp.validate().is_err());
}

#[test]
fn state_proof_valid() {
    let pos = StateProof::new(valid_stake(), valid_time(), valid_space(), valid_work());
    assert!(Validatable::validate(&pos).is_ok());
}

#[test]
fn state_proof_invalid_component() {
    let mut bad_stake = valid_stake();
    bad_stake.stake_holder_id = String::new();
    let pos = StateProof::new(bad_stake, valid_time(), valid_space(), valid_work());
    assert!(Validatable::validate(&pos).is_err());
}

// --- Free-standing validation helpers ---

#[test]
fn validate_node_id_accepts_nonzero() {
    let id = NodeId::from_public_key(b"test-key");
    assert!(super::validate_node_id(&id).is_ok());
}

#[test]
fn validate_node_id_rejects_zero() {
    let id = NodeId::zeroed();
    let err = super::validate_node_id(&id).unwrap_err();
    assert!(matches!(err, super::ValidationError::ZeroNodeId));
}

#[test]
fn validate_content_hash_accepts_nonzero() {
    let hash = ContentHash::from_bytes([0xAB; 32]);
    assert!(super::validate_content_hash(&hash).is_ok());
}

#[test]
fn validate_content_hash_rejects_zero() {
    let hash = ContentHash::zeroed();
    let err = super::validate_content_hash(&hash).unwrap_err();
    assert!(matches!(err, super::ValidationError::ZeroContentHash));
}

#[test]
fn validate_matrix_position_accepts_finite() {
    let pos = MatrixPosition {
        x: 1.0,
        y: -2.0,
        z: 0.0,
    };
    assert!(super::validate_matrix_position(&pos).is_ok());
}

#[test]
fn validate_matrix_position_rejects_nan() {
    let pos = MatrixPosition {
        x: f64::NAN,
        y: 0.0,
        z: 0.0,
    };
    let err = super::validate_matrix_position(&pos).unwrap_err();
    match err {
        super::ValidationError::NonFiniteCoordinate { axis, .. } => {
            assert_eq!(axis, "x");
        }
        other => unreachable!("expected NonFiniteCoordinate, got {other:?}"),
    }
}

#[test]
fn validate_matrix_position_rejects_infinity_on_z() {
    let pos = MatrixPosition {
        x: 0.0,
        y: 0.0,
        z: f64::INFINITY,
    };
    let err = super::validate_matrix_position(&pos).unwrap_err();
    match err {
        super::ValidationError::NonFiniteCoordinate { axis, .. } => {
            assert_eq!(axis, "z");
        }
        other => unreachable!("expected NonFiniteCoordinate, got {other:?}"),
    }
}

#[test]
fn validate_privacy_mode_always_true() {
    assert!(super::validate_privacy_mode(&PrivacyMode::ANONYMOUS));
    assert!(super::validate_privacy_mode(&PrivacyMode::PRIVATE));
    assert!(super::validate_privacy_mode(&PrivacyMode::PUBLIC));
}
