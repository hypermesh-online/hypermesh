// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

use super::test_support::{canonical_test_proof, signed_test_token};

/// Create an unsigned test token with valid structural fields but a bogus signature.
fn create_unsigned_test_token() -> PosToken {
    let mut token = PosToken::for_identity(
        vec![1, 2, 3, 4],
        vec![20, 21, 22, 23],
        canonical_test_proof(),
        (1, 2, 3),
        1,
        vec![17, 18, 19, 20],
        Duration::from_secs(300),
    );
    token.signature = vec![21, 22, 23, 24];
    token
}

/// Create a properly FALCON-1024-signed test token.
fn create_signed_test_token() -> PosToken {
    signed_test_token(vec![1, 2, 3, 4], (1, 2, 3), 1, vec![17, 18, 19, 20])
}

#[test]
fn test_postake_is_authorization_not_amount() {
    // CANONICAL MODEL: PoStake carries NO magnitude. The whole of WHO is
    // the identity binding between the proof and the signing FALCON key.
    let token = create_signed_test_token();
    assert!(token.identity_is_bound());
    assert_eq!(
        token.proof.stake_proof.stake_holder_id,
        token.issuer_identity()
    );
}

#[test]
fn test_zero_capacity_token_is_admitted() {
    // Capacity is a descriptive attribute, never an admission gate.
    use pqcrypto_falcon::falcon1024;
    use pqcrypto_traits::sign::{DetachedSignature, PublicKey, SecretKey};
    use sha2::{Digest, Sha256};

    let validator = PosTokenValidator::new(Duration::from_secs(300));

    let (pk, sk) = falcon1024::keypair();
    let mut proof = canonical_test_proof();
    proof.space_proof.total_storage = 0;
    proof.space_proof.total_size = 0;

    let mut token = PosToken::for_identity(
        vec![9, 9, 9, 9],
        pk.as_bytes().to_vec(),
        proof,
        (1, 2, 3),
        1,
        vec![17, 18, 19, 20],
        Duration::from_secs(3600),
    );
    let data = validator.serialize_token_for_signing(&token);
    let digest: [u8; 32] = Sha256::digest(&data).into();
    let sk =
        falcon1024::SecretKey::from_bytes(sk.as_bytes()).expect("test: reconstruct secret key");
    token.signature = falcon1024::detached_sign(&digest, &sk).as_bytes().to_vec();

    let result = validator.validate_token(&token).expect("test: validation");
    assert!(
        result.is_valid,
        "zero capacity must not gate admission; errors: {:?}",
        result.errors
    );
}

#[test]
fn test_token_with_valid_falcon_signature() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let token = create_signed_test_token();

    let result = validator.validate_token(&token).expect("test: validation");
    assert!(result.is_valid, "Errors: {:?}", result.errors);
    assert!(result.errors.is_empty());
}

#[test]
fn test_token_with_bogus_signature_rejected() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let token = create_unsigned_test_token();

    let result = validator.validate_token(&token).expect("test: validation");
    assert!(!result.is_valid);
    assert!(
        result.errors.iter().any(|e| e.contains("signature")),
        "Expected signature error, got: {:?}",
        result.errors
    );
}

#[test]
fn test_expired_token() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let mut token = create_signed_test_token();
    token.expires_at = SystemTime::now() - Duration::from_secs(60);

    let result = validator.validate_token(&token).expect("test: validation");
    assert!(!result.is_valid);
    assert!(result.errors.iter().any(|e| e.contains("expired")));
}

#[test]
fn test_cache_functionality() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let token = create_signed_test_token();

    // First validation should miss cache
    let result1 = validator.validate_token(&token).expect("test: validation");
    assert!(result1.is_valid, "Errors: {:?}", result1.errors);

    let stats = validator.get_metrics();
    assert_eq!(stats.cache_misses, 1);
    assert_eq!(stats.cache_hits, 0);

    // Second validation should hit cache
    let result2 = validator.validate_token(&token).expect("test: validation");
    assert!(result2.is_valid);

    let stats = validator.get_metrics();
    assert_eq!(stats.cache_misses, 1);
    assert_eq!(stats.cache_hits, 1);
}

#[test]
fn test_validation_metrics() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let token = create_signed_test_token();

    // Perform multiple validations
    for _ in 0..5 {
        let _ = validator.validate_token(&token);
    }

    let stats = validator.get_metrics();
    assert_eq!(stats.total_validations, 5);
    let _ = stats.avg_validation_time_us;
}

#[test]
fn test_tampered_token_rejected() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let mut token = create_signed_test_token();
    // Tamper with the token data after signing
    token.id = vec![99, 99, 99, 99];

    let result = validator.validate_token(&token).expect("test: validation");
    assert!(!result.is_valid);
    assert!(
        result.errors.iter().any(|e| e.contains("signature")),
        "Expected signature error after tampering, got: {:?}",
        result.errors
    );
}

#[test]
fn test_verify_falcon_signature_wrong_key_size() {
    // Wrong key size returns Ok(false), not an error
    let result = verify_falcon_signature(&[1, 2, 3], b"data", &[4, 5, 6]).expect("test: verify");
    assert!(!result);
}
