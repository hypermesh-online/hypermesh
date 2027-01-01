// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::sign::{is_signed, SigningKey};

/// Sign a grant's canonical bytes with a node's key, producing
/// a well-formed `GrantSig`. Mirrors the `WireSignedProof` recipe.
fn sign_grant(
    grantor: &str,
    grantee: &str,
    scope: GrantScope,
    not_after: Option<SystemTime>,
    public: &SigningKey,
    key: &SigningKey,
) -> Grant {
    let proof_bytes = Grant::canonical_bytes(grantor, grantee, scope, not_after);
    let mut nonce = [0u8; 32];
    nonce[0] = 7;
    let digest = Grant::signing_digest(&proof_bytes, &nonce);
    Grant {
        grantor: grantor.to_string(),
        grantee: grantee.to_string(),
        scope,
        not_after,
        signature: GrantSig {
            proof_bytes,
            signature: key.sign(&digest).expect("test: sign"),
            signer_pubkey: public.public_key().to_vec(),
            nonce,
        },
    }
}

/// Verify a grant's FALCON signature (the TrustChain-side check, exercised
/// here in-test to prove the recipe round-trips).
fn verify_grant(grant: &Grant) -> bool {
    if !grant.proof_bytes_match() {
        return false;
    }
    let (signed, digest) = (&grant.signature, grant.signing_digest_bytes());
    is_signed(&signed.signer_pubkey, &digest, &signed.signature)
}

#[test]
fn grant_sign_verify_roundtrip() {
    let key = SigningKey::generate();
    let grant = sign_grant("owner-1", "grantee-1", GrantScope::Read, None, &key, &key);
    assert!(verify_grant(&grant), "well-formed grant must verify");
    assert!(
        grant.proof_bytes_match(),
        "proof_bytes must equal canonical bytes"
    );
}

#[test]
fn grant_wrong_key_rejected() {
    // Signer key != grantor's claimed key: sign with key1 but present key2.
    let (key1, key2) = (SigningKey::generate(), SigningKey::generate());
    let grant = sign_grant("owner-1", "grantee-1", GrantScope::Use, None, &key2, &key1);
    assert!(
        !verify_grant(&grant),
        "grant signed by a different key than it presents must be rejected"
    );
}

#[test]
fn grant_tampered_scope_rejected() {
    let key = SigningKey::generate();
    let mut grant = sign_grant("owner-1", "grantee-1", GrantScope::Read, None, &key, &key);
    // Escalate the scope after signing — proof_bytes no longer match.
    grant.scope = GrantScope::Transfer;
    assert!(!grant.proof_bytes_match(), "tampered scope breaks binding");
    assert!(!verify_grant(&grant), "tampered grant must be rejected");
}

#[test]
fn owner_allowed_non_grantee_denied() {
    let now = SystemTime::now();
    let set = AuthorizationSet::with_owner("owner-1");
    assert!(set
        .decide("owner-1", GrantScope::Transfer, now)
        .is_allowed());
    assert!(
        matches!(
            set.decide("stranger", GrantScope::Read, now),
            AuthDecision::Denied(_)
        ),
        "test: stranger must be denied"
    );
}

#[test]
fn grantee_allowed_within_scope() {
    let now = SystemTime::now();
    let key = SigningKey::generate();
    let grant = sign_grant("owner-1", "reader-1", GrantScope::Use, None, &key, &key);
    let set = AuthorizationSet {
        owners: vec![Owner::new("owner-1")],
        grants: vec![grant],
    };
    // Use grant covers Read and Use, not Transfer.
    assert!(set.decide("reader-1", GrantScope::Read, now).is_allowed());
    assert!(set.decide("reader-1", GrantScope::Use, now).is_allowed());
    assert!(!set
        .decide("reader-1", GrantScope::Transfer, now)
        .is_allowed());
}

#[test]
fn expired_grant_denied() {
    let past = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
    let now = SystemTime::now();
    let key = SigningKey::generate();
    let grant = sign_grant(
        "owner-1",
        "reader-1",
        GrantScope::Read,
        Some(past),
        &key,
        &key,
    );
    let set = AuthorizationSet {
        owners: vec![Owner::new("owner-1")],
        grants: vec![grant],
    };
    assert!(!set.decide("reader-1", GrantScope::Read, now).is_allowed());
}

#[test]
fn capacity_profile_is_descriptive() {
    let profile = CapacityProfile {
        dimensions: vec![
            CapacityDimension {
                name: "cpu_cores".into(),
                total_units: 8,
            },
            CapacityDimension {
                name: "storage_bytes".into(),
                total_units: 1_000_000,
            },
        ],
    };
    assert_eq!(profile.units("cpu_cores"), Some(8));
    assert_eq!(profile.units("missing"), None);
}

#[test]
fn exact_authorization_never_widens_or_reverses() {
    const GOLDEN: &str = "54a54542d60f144a62db26f8160cf4d0ad72975a71854dfb2319d4102e233741";
    use Direction::{InitiatorToResponder as Fwd, ResponderToInitiator as Back};
    use GrantScope::{Read, Transfer, Use};
    assert!((Fwd.reverse(), Back.reverse(), Fwd.code(), Back.code()) == (Back, Fwd, 1, 2));
    let auth = |net: u8, asset: &str, scope| ExactAuthorization {
        network_id: NetworkId([net; 16]),
        asset_id: asset.into(),
        scope,
    };
    let held = auth(1, "a", Transfer);
    assert!(held.permits(Fwd, &held, Fwd) && held.permits(Back, &held, Back));
    assert!(!held.permits(Fwd, &held, Back) && !held.permits(Back, &held, Fwd));
    let narrower = [auth(1, "a", Read), auth(1, "a", Use)];
    let others = [auth(2, "a", Transfer), auth(1, "b", Transfer)];
    for other in narrower.iter().chain(&others) {
        assert!(!held.permits(Fwd, other, Fwd) && held.digest() != other.digest());
    }
    assert_eq!(hex::encode(held.digest()), GOLDEN);
}
