// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn test_identity() -> Arc<FalconIdentity> {
    Arc::new(FalconIdentity::generate())
}

fn fake_device_pubkey() -> Vec<u8> {
    FalconIdentity::generate().public_key.clone()
}

#[test]
fn admin_implies_all() {
    let now = SystemTime::now();
    let tok = CapabilityToken::new_unsigned(
        vec![1u8; 8],
        vec![Capability::Admin],
        now,
        now + Duration::from_secs(60),
        vec![2u8; 8],
    );
    assert!(tok.allows(&Capability::ViewOnly));
    assert!(tok.allows(&Capability::Wallet));
    assert!(tok.allows(&Capability::AssetWrite));
    assert!(tok.allows(&Capability::Admin));
}

#[test]
fn view_only_denies_write() {
    let now = SystemTime::now();
    let tok = CapabilityToken::new_unsigned(
        vec![1u8; 8],
        vec![Capability::ViewOnly],
        now,
        now + Duration::from_secs(60),
        vec![2u8; 8],
    );
    assert!(tok.allows(&Capability::ViewOnly));
    assert!(!tok.allows(&Capability::AssetWrite));
    assert!(!tok.allows(&Capability::Admin));
}

#[test]
fn issue_round_trip_verifies() {
    let identity = test_identity();
    let issuer = CapabilityTokenIssuer::new(identity.clone());
    let device_pubkey = fake_device_pubkey();
    let token = issuer
        .issue(
            device_pubkey,
            vec![Capability::Wallet, Capability::ViewOnly],
            Duration::from_secs(60),
        )
        .expect("test: issue");

    // Verify against issuer pubkey.
    assert!(token.verify(&identity.public_key));

    // Round-trip through serialization.
    let json = serde_json::to_vec(&token).expect("test: serialize");
    let back: CapabilityToken = serde_json::from_slice(&json).expect("test: deserialize");
    assert!(back.verify(&identity.public_key));
    assert_eq!(back.session_id, token.session_id);
}

#[test]
fn signature_tampering_detected() {
    let identity = test_identity();
    let issuer = CapabilityTokenIssuer::new(identity.clone());
    let mut token = issuer
        .issue(
            fake_device_pubkey(),
            vec![Capability::ViewOnly],
            Duration::from_secs(60),
        )
        .expect("test: issue");
    // Flip a byte.
    token.signature[0] ^= 0xFF;
    assert!(!token.verify(&identity.public_key));
}

#[test]
fn expiry_check() {
    let now = SystemTime::now();
    let past = now - Duration::from_secs(60);
    let tok = CapabilityToken::new_unsigned(
        vec![1u8; 8],
        vec![Capability::ViewOnly],
        past,
        past, // valid_until = past → expired
        vec![2u8; 8],
    );
    assert!(tok.is_expired());

    let future = now + Duration::from_secs(60);
    let tok2 = CapabilityToken::new_unsigned(
        vec![1u8; 8],
        vec![Capability::ViewOnly],
        now,
        future,
        vec![2u8; 8],
    );
    assert!(!tok2.is_expired());
}

#[tokio::test]
async fn revocation_registry_round_trip() {
    let reg = RevocationRegistry::new();
    let sid = Uuid::new_v4();
    assert!(!reg.is_revoked(&sid).await);
    reg.revoke(sid).await;
    assert!(reg.is_revoked(&sid).await);
    // Idempotent.
    reg.revoke(sid).await;
    assert_eq!(reg.len().await, 1);
}

#[test]
fn capability_dedup_in_issuer() {
    let identity = test_identity();
    let issuer = CapabilityTokenIssuer::new(identity.clone());
    let token = issuer
        .issue(
            fake_device_pubkey(),
            vec![
                Capability::ViewOnly,
                Capability::Wallet,
                Capability::ViewOnly, // duplicate
            ],
            Duration::from_secs(60),
        )
        .expect("test: issue");
    assert_eq!(token.capabilities.len(), 2);
}

#[test]
fn signing_payload_capabilities_canonical_order() {
    let now = SystemTime::now();
    let valid_until = now + Duration::from_secs(60);

    let t1 = CapabilityToken {
        session_id: Uuid::nil(),
        device_pubkey: vec![1u8; 4],
        capabilities: vec![Capability::Wallet, Capability::ViewOnly],
        issued_at: now,
        valid_until,
        issued_by: vec![2u8; 4],
        signature: Vec::new(),
    };
    let t2 = CapabilityToken {
        session_id: Uuid::nil(),
        device_pubkey: vec![1u8; 4],
        capabilities: vec![Capability::ViewOnly, Capability::Wallet],
        issued_at: now,
        valid_until,
        issued_by: vec![2u8; 4],
        signature: Vec::new(),
    };
    assert_eq!(t1.signing_payload(), t2.signing_payload());
}
