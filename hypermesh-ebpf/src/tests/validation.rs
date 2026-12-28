// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

/// Build a valid `who` field: FALCON-1024 indicator + present identity.
fn valid_who() -> [u8; 32] {
    let mut who = [0xABu8; 32];
    who[0] = ALG_FALCON_1024; // 0x01
    who
}

/// Build a valid `what` field: a present (non-zero) work hash. Any BLAKE3
/// digest qualifies — there is no difficulty prefix to satisfy.
fn valid_what() -> [u8; 32] {
    AssetHashValidator::compute_hash(b"hypermesh work")
}

/// Build a valid `where_` field: IPv6 global unicast prefix 0x20.
fn valid_where() -> [u8; 16] {
    let mut w = [0x01u8; 16];
    w[0] = 0x20;
    w
}

fn now_micros() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

#[test]
fn test_proof_of_state_validation() {
    let validator = ProofOfStateValidator::default();
    let valid_proof = ProofOfStateHeader {
        who: valid_who(),
        what: valid_what(),
        when: now_micros(),
        where_: valid_where(),
    };
    assert!(validator.validate(&valid_proof).is_ok());
    assert!(validator.validate_fast(&valid_proof).all_ok());
}

#[test]
fn test_proof_timestamp_validation() {
    let validator = ProofOfStateValidator::default();
    let now = now_micros();
    assert!(validator.validate_timestamp(now).is_ok());
    let future = now + 10 * 60 * 1_000_000;
    assert!(validator.validate_timestamp(future).is_err());
    let old = now - 25 * 60 * 60 * 1_000_000;
    assert!(validator.validate_timestamp(old).is_err());
}

#[test]
fn test_stake_algorithms() {
    let validator = ProofOfStateValidator::default();
    assert!(validator.validate_proof_of_stake(&valid_who()).is_ok());

    let mut ed = [0xCCu8; 32];
    ed[0] = ALG_ED25519;
    assert!(validator.validate_proof_of_stake(&ed).is_ok());

    let mut ec = [0xDDu8; 32];
    ec[0] = ALG_ECDSA;
    assert!(validator.validate_proof_of_stake(&ec).is_ok());

    assert!(validator.validate_proof_of_stake(&[0u8; 32]).is_err());

    let mut bad = [0xFFu8; 32];
    bad[0] = 0x99;
    let err = validator
        .validate_proof_of_stake(&bad)
        .err()
        .map(|e| format!("{e}"))
        .unwrap_or_default();
    assert!(err.contains("invalid algorithm indicator"));
}

#[test]
fn test_stake_rejects_absent_identity() {
    // An algorithm indicator with no key behind it authorizes nothing.
    let mut who = [0u8; 32];
    who[0] = ALG_FALCON_1024;
    let validator = ProofOfStateValidator::default();
    let err = validator
        .validate_proof_of_stake(&who)
        .err()
        .map(|e| format!("{e}"))
        .unwrap_or_default();
    assert!(err.contains("identity material absent"));
}

#[test]
fn test_stake_accepts_any_present_identity_no_count_threshold() {
    // PoStake is AUTHORIZATION, not a magnitude. A single non-zero identity
    // byte is structurally present and MUST pass this layer — the real
    // authorization decision is FALCON verification in TrustChain.
    let validator = ProofOfStateValidator::default();
    let mut sparse = [0u8; 32];
    sparse[0] = ALG_FALCON_1024;
    sparse[31] = 0x01; // exactly one non-zero identity byte
    assert!(
        validator.validate_proof_of_stake(&sparse).is_ok(),
        "test: PoStake must not impose a non-zero-byte count threshold"
    );
}

#[test]
fn test_work_requires_present_hash_not_difficulty() {
    let validator = ProofOfStateValidator::default();

    // A present work hash passes — PoWork is a content hash, so ANY
    // non-zero digest is structurally valid here.
    assert!(validator.validate_proof_of_work(&valid_what()).is_ok());

    // An absent (all-zero) work hash describes no work.
    assert!(validator.validate_proof_of_work(&[0u8; 32]).is_err());

    // Regression guard: there is NO difficulty contest. A hash with zero
    // leading zero bits is just as valid as one with many.
    let no_leading_zeros = [0xFFu8; 32];
    assert!(
        validator.validate_proof_of_work(&no_leading_zeros).is_ok(),
        "test: PoWork must not impose a leading-zero difficulty threshold"
    );
    let mut many_leading_zeros = [0xFFu8; 32];
    many_leading_zeros[0] = 0x00;
    many_leading_zeros[1] = 0x00;
    assert!(validator
        .validate_proof_of_work(&many_leading_zeros)
        .is_ok());
}

#[test]
fn test_space_ipv6_and_matrix() {
    let validator = ProofOfStateValidator::default();
    assert!(validator.validate_proof_of_space(&valid_where()).is_ok());
    assert!(validator.validate_proof_of_space(&[0u8; 16]).is_err());
}

#[test]
fn test_asset_hash_validate() {
    let payload = b"hypermesh asset payload";
    let header = AssetHashHeader {
        asset_id: [1u8; 32],
        hash: AssetHashValidator::compute_hash(payload),
        shard_count: 1,
        shard_index: 0,
    };
    assert!(AssetHashValidator::validate(&header, payload).is_ok());

    let mut bad_header = header.clone();
    bad_header.hash = [0u8; 32];
    assert!(AssetHashValidator::validate(&bad_header, payload).is_err());
}

#[test]
fn test_asset_in_registry() {
    let mut registry = std::collections::HashMap::new();
    let asset_id = [7u8; 32];
    registry.insert(hex::encode(asset_id), [9u8; 32]);
    assert!(AssetHashValidator::validate_asset_in_registry(
        &asset_id, &registry
    ));
    assert!(!AssetHashValidator::validate_asset_in_registry(
        &[0u8; 32], &registry
    ));
    assert!(!AssetHashValidator::validate_asset_in_registry(
        &[8u8; 32], &registry
    ));
}
