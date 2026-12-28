// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Phase H.1 — Reserved Domains + Foundation Grant.
//!
//! Reserved-domain enforcement, foundation grant signature verification and
//! recipient binding.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use blockmatrix::bootstrap::PrivacyMode;
use blockmatrix::dns::{
    is_reserved, reserved_count, DnsError, DnsPoolManager, DnsRegistrar, DnsValidator,
    FoundationGrant,
};
use blockmatrix::proof_of_state::proof_of_state_integration::{
    SpaceProof, StakeProof, TimeProof, WorkProof,
};
use blockmatrix::proof_of_state::StateProof;
use hypermesh_lib::NodeSigner;
use trustchain::FalconIdentity;

// ── Helpers ────────────────────────────────────────────────────────────

fn test_proof() -> StateProof {
    let stake = StakeProof::new("test-holder".to_string(), "holder-id".to_string());
    let time = TimeProof::new(Duration::from_secs(10));
    let space = SpaceProof::new(
        "test-node".to_string(),
        "/tmp/storage".to_string(),
        1024 * 1024,
    );
    let work = WorkProof::new(
        "test-owner".to_string(),
        "test-workload".to_string(),
        [7u8; 32],
    );
    StateProof::new(stake, time, space, work)
}

fn make_registrar() -> DnsRegistrar {
    let pool_manager = Arc::new(DnsPoolManager::new());
    let validator = Arc::new(DnsValidator::new(false));
    DnsRegistrar::new(pool_manager, validator)
}

/// Sign a grant: foundation issues for `domain` to `recipient`.
fn issue_grant(
    foundation: &FalconIdentity,
    recipient: &FalconIdentity,
    domain: &str,
    valid_until: SystemTime,
) -> FoundationGrant {
    let mut g = FoundationGrant::new_unsigned(
        domain.to_string(),
        recipient.public_key.clone(),
        valid_until,
        valid_until,
    );
    g.foundation_signature = foundation
        .sign(&g.signing_payload())
        .expect("test: FALCON sign");
    g
}

// ── Sanity ─────────────────────────────────────────────────────────────

#[test]
fn reserved_registry_loads() {
    assert!(reserved_count() > 100, "reserved set should be substantive");
    assert!(is_reserved("nike"));
    assert!(is_reserved("hypermesh"));
    assert!(is_reserved("foundation"));
    assert!(!is_reserved("alephpt"));
    assert!(!is_reserved("myhomeserver"));
}

// ── 1. Reserved domain rejected without grant ──────────────────────────

#[tokio::test]
async fn test_reserved_domain_rejected_without_grant() {
    let registrar = make_registrar();
    let proof = test_proof();
    let result = registrar
        .register_domain("nike", PrivacyMode::PUBLIC, "test-owner".into(), proof)
        .await;
    match result {
        Err(DnsError::ReservedDomain { name }) => {
            assert_eq!(name, "nike");
        }
        other => panic!("expected ReservedDomain, got {:?}", other),
    }
}

// ── 2. Reserved domain accepted with valid grant ───────────────────────

#[tokio::test]
async fn test_reserved_domain_accepted_with_valid_grant() {
    let foundation = FalconIdentity::generate();
    let recipient = FalconIdentity::generate();

    let registrar = make_registrar();
    registrar
        .set_foundation_pubkey(Some(foundation.public_key.clone()))
        .await;

    let valid_until = SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60);
    let grant = issue_grant(&foundation, &recipient, "nike", valid_until);

    let result = registrar
        .register_domain_with_grant(
            "nike",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
            &grant,
            &recipient.public_key,
        )
        .await;
    assert!(
        result.is_ok(),
        "registration with valid grant should succeed: {:?}",
        result
    );
    let reg = result.expect("test: registration");
    assert_eq!(reg.domain_name, "nike");
}

// ── 3. Tampered signature rejected ─────────────────────────────────────

#[tokio::test]
async fn test_reserved_domain_rejected_with_invalid_grant_signature() {
    let foundation = FalconIdentity::generate();
    let recipient = FalconIdentity::generate();

    let registrar = make_registrar();
    registrar
        .set_foundation_pubkey(Some(foundation.public_key.clone()))
        .await;

    let valid_until = SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60);
    let mut grant = issue_grant(&foundation, &recipient, "nike", valid_until);

    // Tamper with the signature.
    if !grant.foundation_signature.is_empty() {
        let mid = grant.foundation_signature.len() / 2;
        grant.foundation_signature[mid] ^= 0xff;
    }

    let result = registrar
        .register_domain_with_grant(
            "nike",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
            &grant,
            &recipient.public_key,
        )
        .await;
    assert!(
        matches!(result, Err(DnsError::InvalidGrant)),
        "expected InvalidGrant, got {:?}",
        result
    );
}

// ── 4. Recipient mismatch rejected ─────────────────────────────────────

#[tokio::test]
async fn test_reserved_domain_rejected_when_grant_recipient_mismatch() {
    let foundation = FalconIdentity::generate();
    let intended_recipient = FalconIdentity::generate();
    let other_identity = FalconIdentity::generate();

    let registrar = make_registrar();
    registrar
        .set_foundation_pubkey(Some(foundation.public_key.clone()))
        .await;

    let valid_until = SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60);
    let grant = issue_grant(&foundation, &intended_recipient, "nike", valid_until);

    // Try to register with a DIFFERENT identity.
    let result = registrar
        .register_domain_with_grant(
            "nike",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
            &grant,
            &other_identity.public_key,
        )
        .await;
    assert!(
        matches!(result, Err(DnsError::GrantRecipientMismatch)),
        "expected GrantRecipientMismatch, got {:?}",
        result
    );
}

// ── 5. Non-reserved domain works without grant ─────────────────────────

#[tokio::test]
async fn test_non_reserved_domain_works_without_grant() {
    let registrar = make_registrar();
    // "alephpt" is not on the reserved list.
    let result = registrar
        .register_domain(
            "alephpt",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
        )
        .await;
    assert!(
        result.is_ok(),
        "non-reserved domain should register without grant: {:?}",
        result
    );
    let reg = result.expect("test: registration");
    assert_eq!(reg.domain_name, "alephpt");
}

// ── Bonus: grant expiry path ───────────────────────────────────────────

#[tokio::test]
async fn test_expired_grant_rejected() {
    let foundation = FalconIdentity::generate();
    let recipient = FalconIdentity::generate();

    let registrar = make_registrar();
    registrar
        .set_foundation_pubkey(Some(foundation.public_key.clone()))
        .await;

    // Issue a grant that expired one minute ago.
    let valid_until = SystemTime::now() - Duration::from_secs(60);
    let grant = issue_grant(&foundation, &recipient, "nike", valid_until);

    let result = registrar
        .register_domain_with_grant(
            "nike",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
            &grant,
            &recipient.public_key,
        )
        .await;
    assert!(
        matches!(result, Err(DnsError::ExpiredGrant)),
        "expected ExpiredGrant, got {:?}",
        result
    );
}

// ── Bonus: foundation pubkey not configured ────────────────────────────

#[tokio::test]
async fn test_grant_path_without_configured_foundation_pubkey_rejects() {
    // Don't call set_foundation_pubkey — the registrar has no key.
    let foundation = FalconIdentity::generate();
    let recipient = FalconIdentity::generate();

    let registrar = make_registrar();

    let valid_until = SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60);
    let grant = issue_grant(&foundation, &recipient, "nike", valid_until);

    let result = registrar
        .register_domain_with_grant(
            "nike",
            PrivacyMode::PUBLIC,
            "test-owner".into(),
            test_proof(),
            &grant,
            &recipient.public_key,
        )
        .await;
    assert!(
        matches!(result, Err(DnsError::InvalidGrant)),
        "alpha-default inert: no foundation pubkey configured → InvalidGrant, got {:?}",
        result
    );
}
