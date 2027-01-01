// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

use crate::protocol::pos_validator::test_support::{canonical_test_proof, signed_test_token};

/// Helper: create a valid test token that passes all fast checks.
fn create_valid_token() -> PosToken {
    PosToken::for_identity(
        vec![1, 2, 3, 4],
        vec![25, 26, 27, 28],
        canonical_test_proof(),
        (1, 2, 3),
        1,
        vec![17, 18, 19, 20],
        Duration::from_secs(3600),
    )
}

/// Create a properly FALCON-1024-signed token for tests that reach full validation.
fn create_falcon_signed_token() -> PosToken {
    signed_test_token(vec![1, 2, 3, 4], (1, 2, 3), 1, vec![17, 18, 19, 20])
}

fn make_validator() -> PosFastValidator {
    let full = Arc::new(PosTokenValidator::new(Duration::from_secs(300)));
    PosFastValidator::new(FastValidationConfig::default(), full)
}

#[test]
fn test_fast_check_authorized_pass() {
    let v = make_validator();
    let token = create_valid_token();
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::PassToFull),
        "Token with a bound authorized identity should pass to full validation"
    );
}

#[test]
fn test_fast_check_missing_authorization_fail() {
    let v = make_validator();
    let mut token = create_valid_token();
    // Remove the authorized identity binding (PoStake = WHO). Admission is
    // authorized-or-not — never a magnitude threshold.
    token.proof.stake_proof.stake_holder_id.clear();
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("identity")),
        "Token missing its authorized identity binding should be rejected"
    );
}

#[test]
fn test_fast_check_timestamp_future() {
    let v = make_validator();
    let mut token = create_valid_token();
    // 5 minutes in the future, beyond 60s max skew
    token.proof.time_proof.time_verification_timestamp =
        SystemTime::now() + Duration::from_secs(300);
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("future")),
        "Future timestamp should be rejected"
    );
}

#[test]
fn test_fast_check_timestamp_too_old() {
    let v = make_validator();
    let mut token = create_valid_token();
    // 2 days old, beyond 24h max age
    token.proof.time_proof.time_verification_timestamp =
        SystemTime::now() - Duration::from_secs(172_800);
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("old")),
        "Old timestamp should be rejected"
    );
}

#[test]
fn test_fast_check_size_limit() {
    let config = FastValidationConfig {
        max_token_size_bytes: 50, // Unrealistically small
        ..Default::default()
    };
    let full = Arc::new(PosTokenValidator::new(Duration::from_secs(300)));
    let v = PosFastValidator::new(config, full);

    let token = create_valid_token();
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("size")),
        "Oversized token should be rejected"
    );
}

#[test]
fn test_fast_check_missing_authorization() {
    let v = make_validator();
    let mut token = create_valid_token();
    token.proof.stake_proof.stake_holder_id = String::new();
    let result = v.fast_validate(&token);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("authorized")),
        "Missing authorization binding should be rejected"
    );
}

#[test]
fn test_rate_limiting() {
    let config = FastValidationConfig {
        rate_limit_per_sec: 5,
        ..Default::default()
    };
    let full = Arc::new(PosTokenValidator::new(Duration::from_secs(300)));
    let v = PosFastValidator::new(config, full);

    let token = create_valid_token();
    // First 5 should pass (or use different tokens to avoid cache)
    for i in 0..5 {
        let mut t = token.clone();
        t.id = vec![i as u8];
        let result = v.fast_validate(&t);
        assert!(
            !matches!(result, FastValidationResult::Rejected(ref r) if r.contains("Rate")),
            "Validation {i} should not be rate-limited"
        );
    }
    // 6th should be rate-limited
    let mut t6 = token.clone();
    t6.id = vec![99];
    let result = v.fast_validate(&t6);
    assert!(
        matches!(result, FastValidationResult::Rejected(ref r) if r.contains("Rate")),
        "Should be rate-limited after exceeding limit"
    );
}

#[test]
fn test_cache_hit() {
    let v = make_validator();
    let token = create_valid_token();

    // First call: should pass to full
    let r1 = v.fast_validate(&token);
    assert!(matches!(r1, FastValidationResult::PassToFull));

    // Manually cache the result
    let hash = PosFastValidator::hash_token(&token);
    v.cache_result(hash, true);

    // Second call: should hit cache
    let r2 = v.fast_validate(&token);
    assert!(
        matches!(r2, FastValidationResult::CachedValid),
        "Second validation should be a cache hit"
    );
    assert_eq!(v.stats().cache_hits, 1);
}

#[test]
fn test_cache_expiry() {
    let config = FastValidationConfig {
        fast_cache_ttl_secs: 0, // Immediate expiry
        ..Default::default()
    };
    let full = Arc::new(PosTokenValidator::new(Duration::from_secs(300)));
    let v = PosFastValidator::new(config, full);

    let token = create_valid_token();
    let hash = PosFastValidator::hash_token(&token);

    // Insert with TTL=0 so it expires immediately
    v.cache_result(hash, true);

    // Sleep briefly to ensure expiry
    std::thread::sleep(Duration::from_millis(10));

    // Should NOT be a cache hit because TTL is 0
    let result = v.fast_validate(&token);
    assert!(
        !matches!(result, FastValidationResult::CachedValid),
        "Expired cache entry should not produce a hit"
    );
}

#[test]
fn test_tier_anonymous_skip() {
    let v = make_validator();
    let token = create_valid_token();

    let result = v
        .validate(&token, &PrivacyMode::ANONYMOUS)
        .expect("test: anonymous validation should succeed");

    assert!(result.is_valid, "Anonymous mode should skip validation");
    assert!(result.errors.is_empty());
}

#[test]
fn test_tier_private_subset() {
    let v = make_validator();
    let token = create_valid_token();

    let result = v
        .validate(&token, &PrivacyMode::PRIVATE)
        .expect("test: private validation should succeed");

    // Valid token should pass private subset checks
    assert!(result.is_valid, "Valid token should pass private checks");

    // Now test with a missing authorization binding (should fail).
    let mut bad_token = create_valid_token();
    bad_token.proof.stake_proof.stake_holder_id = String::new();
    // A missing identity binding is caught at the fast stage before the tier
    // check, so exercise validate_for_tier directly for the subset check.
    let result2 = v
        .validate_for_tier(&bad_token, &PrivacyMode::PRIVATE)
        .expect("test: private subset should return result");
    assert!(
        !result2.is_valid,
        "Missing authorization should fail private checks"
    );
    assert!(result2.errors.iter().any(|e| e.contains("authorized")));
}

#[test]
fn test_tier_public_full() {
    let v = make_validator();
    let token = create_falcon_signed_token();

    let result = v
        .validate(&token, &PrivacyMode::PUBLIC)
        .expect("test: public validation should succeed");

    // Valid token with real FALCON signature should pass full validation
    assert!(
        result.is_valid,
        "Valid token should pass full public validation, errors: {:?}",
        result.errors
    );

    // Test with expired token (should fail full validation)
    // Use a different ID so the full validator's cache doesn't mask the failure.
    let mut expired = create_falcon_signed_token();
    expired.id = vec![99, 98, 97, 96];
    expired.expires_at = SystemTime::now() - Duration::from_secs(60);
    let result2 = v
        .validate_for_tier(&expired, &PrivacyMode::PUBLIC)
        .expect("test: public expired should return result");
    assert!(
        !result2.is_valid,
        "Expired token should fail public validation"
    );
}
