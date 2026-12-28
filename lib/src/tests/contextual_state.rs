// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::{authz::GrantSig, types::DEFAULT_NETWORK};
use std::time::Duration;
use GrantScope::{Read, Transfer, Use};
use OperationScope::{Asset, Channel};
fn ctx(net: NetworkId, scope: OperationScope, pre: &[u8]) -> ProofVerifyContext {
    ProofVerifyContext {
        session_id: [1; 32],
        challenge: [2; 32],
        epoch: 42,
        peer_pubkey: b"pk-a".to_vec(),
        network_id: net,
        legacy_scope: None,
        scope,
        work_preimage: pre.to_vec(),
        requirements: StateRequirements::default(),
        now: SystemTime::UNIX_EPOCH,
        direction: Direction::InitiatorToResponder,
        bilateral: None,
    }
}
#[test]
fn commitment_binds_all_fields_and_boundaries() {
    let net = NetworkId([9; 16]);
    let base = ctx(net, Asset("a".into(), Read), b"p1");
    let h0 = base.expected_work_hash();
    assert_eq!(h0, base.expected_work_hash());
    let diff = |f: fn(&mut ProofVerifyContext)| {
        let mut c = base.clone();
        f(&mut c);
        let h = c.expected_work_hash();
        assert_ne!(h0, h);
        h
    };
    diff(|c| c.peer_pubkey = b"pk-b".to_vec());
    diff(|c| c.session_id[0] ^= 1);
    diff(|c| c.challenge[0] ^= 1);
    diff(|c| c.epoch += 1);
    diff(|c| c.network_id = NetworkId([8; 16]));
    let l0 = diff(|c| c.legacy_scope = Some([0; 32]));
    let l1 = diff(|c| c.legacy_scope = Some([1; 32]));
    diff(|c| c.scope = Channel);
    diff(|c| c.scope = Asset("b".into(), Read));
    let hu = diff(|c| c.scope = Asset("a".into(), Use));
    let ht = diff(|c| c.scope = Asset("a".into(), Transfer));
    assert!(l0 != l1 && hu != ht);
    diff(|c| c.work_preimage = b"p2".to_vec());
    let h_ab = ctx(net, Asset("ab".into(), Read), b"c").expected_work_hash();
    let h_a = ctx(net, Asset("a".into(), Read), b"bc").expected_work_hash();
    assert_ne!(h_ab, h_a);
}
#[test]
fn capability_enforces_exact_scope_and_network() -> Result<()> {
    let k = VerifierKey::generate()?;
    let (n1, n2) = (NetworkId([1; 16]), NetworkId([2; 16]));
    let (a, b) = (AssetId::from("a"), AssetId::from("b"));
    let mint = |c: &ProofVerifyContext| k.mint("p1".into(), c);
    let ch_auth = |c: &ProofVerifyContext, u: &TokenUseContext| k.authorize_channel(mint(c), u);
    let as_auth = |c: &ProofVerifyContext, u: &TokenUseContext, id, act| {
        k.authorize_asset(mint(c), u, id, act)
    };
    let ch = ctx(n1, Channel, b"p1");
    let (u1, mut u2) = (ch.token_use_context(), ch.token_use_context());
    u2.network_id = n2;
    let tok = mint(&ch);
    assert!(tok.peer_id() == "p1" && tok.network_id() == n1 && tok.scope() == &Channel);
    assert_eq!(k.authorize_channel(tok, &u1).ok().as_deref(), Some("p1"));
    let rd = ctx(n1, Asset(a.clone(), Read), b"p1");
    assert_eq!(as_auth(&rd, &u1, &a, Read).ok().as_deref(), Some("p1"));
    assert!(as_auth(&ch, &u1, &a, Read).is_err() && ch_auth(&rd, &u1).is_err());
    assert!(as_auth(&rd, &u2, &a, Read).is_err() && as_auth(&rd, &u1, &b, Read).is_err());
    assert!(as_auth(&rd, &u1, &a, Use).is_err() && as_auth(&rd, &u1, &a, Transfer).is_err());
    assert!(as_auth(&ctx(n1, Asset(a.clone(), Transfer), b"p1"), &u1, &a, Read).is_err());
    let muts: [fn(&mut TokenUseContext); 3] = [
        |u| u.session_id[0] ^= 1,
        |u| u.challenge[0] ^= 1,
        |u| u.epoch += 1,
    ];
    for f in muts {
        let mut bad = u1;
        f(&mut bad);
        assert!(ch_auth(&ch, &bad).is_err() && as_auth(&rd, &bad, &a, Read).is_err());
    }
    let def = ctx(DEFAULT_NETWORK, Channel, b"p1");
    assert_eq!(
        ch_auth(&def, &def.token_use_context()).ok().as_deref(),
        Some("p1")
    );
    assert!(ch_auth(&def, &u1).is_err());
    Ok(())
}
fn bind(c: &mut ProofVerifyContext) -> &mut BilateralBinding {
    c.bilateral.as_mut().expect("test: bound context")
}
#[test]
fn bilateral_binding_pinned_and_every_substitution_rejects() -> Result<()> {
    const V1_ASSET: &str = "bc69901735195d37be691f8360b6e8bea690e699a6d4440a4a3d1818114cfae0";
    const BILATERAL: &str = "0f48628b2bbda333b5deb72c60dd74a8ebb5370a8a68f18fc447f90f04d9b051";
    const V2_BOUND: &str = "491cf9f5ef316431e1dd02e7de7dd9f9398e2c1dd266b3a082d96456f8f930c8";
    let mut base = ctx(NetworkId([9; 16]), Asset("a".into(), Read), b"p1");
    assert_eq!(hex::encode(base.expected_work_hash()), V1_ASSET);
    base.bilateral = Some(BilateralBinding {
        local_node: NodeId([5; 32]),
        peer_initiated: true,
        local_locality: AssetAddress::from_bytes([1; 16]),
        peer_locality: AssetAddress::from_bytes([2; 16]),
        network_genesis: [6; 32],
        operation: OperationCommitment::new("read", &[3; 32]),
    });
    let (c0, w0) = (base.bilateral_commitment(), base.expected_work_hash());
    assert_eq!(c0.map(hex::encode).as_deref(), Some(BILATERAL));
    assert_eq!(hex::encode(w0), V2_BOUND);
    let subs: [fn(&mut ProofVerifyContext); 10] = [
        |c| bind(c).peer_initiated = false,
        |c| c.peer_pubkey = b"pk-z".to_vec(),
        |c| bind(c).peer_locality = AssetAddress::from_bytes([0; 16]),
        |c| c.direction = c.direction.reverse(),
        |c| c.network_id.0[0] ^= 1,
        |c| bind(c).network_genesis[0] ^= 1,
        |c| c.session_id[0] ^= 1,
        |c| c.scope = Asset("b".into(), Read),
        |c| bind(c).operation.0[0] ^= 1,
        |c| c.epoch += 1,
    ];
    let k = VerifierKey::generate()?;
    for substitute in subs {
        let mut c = base.clone();
        substitute(&mut c);
        assert!(c.bilateral_commitment() != c0 && c.expected_work_hash() != w0);
        let token = k.mint("p".into(), &base);
        assert!(k.auth(token, &c.token_use_context(), &c.scope).is_err());
    }
    let token = k.mint("p".into(), &base);
    assert_eq!(k.auth(token, &base.token_use_context(), &base.scope)?, "p");
    Ok(())
}
#[test]
fn verifier_key_rejects_wrong_issuer_and_redacts_debug() -> Result<()> {
    let (k1, k2) = (VerifierKey::generate()?, VerifierKey::generate()?);
    let (net, a) = (NetworkId([3; 16]), AssetId::from("a"));
    let ac = ctx(net, Asset(a.clone(), Read), b"p");
    let u = ac.token_use_context();
    let at = k2.mint("px".into(), &ac);
    let ct = k2.mint("px".into(), &ctx(net, Channel, b"p"));
    assert!(k1.authorize_asset(at, &u, &a, Read).is_err());
    assert!(k1.authorize_channel(ct, &u).is_err());
    assert_eq!(format!("{k1:?}"), "VerifierKey([REDACTED])");
    Ok(())
}
#[test]
fn verifier_key_csprng_fail_closed_and_zeroizes() -> Result<()> {
    fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
    assert_zeroize_on_drop::<VerifierKey>();
    let (k1, k2) = (VerifierKey::generate()?, VerifierKey::generate()?);
    assert_ne!(k1.secret, [0u8; 32]);
    assert_ne!(k2.secret, [0u8; 32]);
    assert_ne!(k1.secret, k2.secret);
    let fail = VerifierKey::generate_with(|buf| {
        buf.fill(0xAA);
        Err("os rng unavailable")
    });
    assert!(fail.is_err());
    let mut seeded = VerifierKey::generate_with(|b| -> std::result::Result<(), &str> {
        b.fill(0x5A);
        Ok(())
    })?;
    assert_eq!(seeded.secret, [0x5A; 32]);
    seeded.zeroize_secret();
    assert_eq!(seeded.secret, [0u8; 32]);
    Ok(())
}
#[test]
fn scoped_grant_digest_binds_network_asset_and_grant() {
    let grant = Grant {
        grantor: "o".into(),
        grantee: "g".into(),
        scope: Read,
        not_after: None,
        signature: GrantSig {
            proof_bytes: Grant::canonical_bytes("o", "g", Read, None),
            signature: vec![1],
            signer_pubkey: vec![2],
            nonce: [7; 32],
        },
    };
    let mut g2 = grant.clone();
    g2.signature.nonce[0] ^= 1;
    let (n1, n2) = (NetworkId([1; 16]), NetworkId([2; 16]));
    let (a, b) = (AssetId::from("a"), AssetId::from("b"));
    let d = |n, id, g| ScopedGrant::scope_digest(n, id, g);
    let d0 = d(n1, &a, &grant);
    let tagged = |tag: &[u8]| {
        let mut h = blake3::Hasher::new();
        h.update(tag).update(&n1.0).update(&1u64.to_le_bytes());
        h.update(b"a").update(&grant.signing_digest_bytes());
        *h.update(&[0u8]).finalize().as_bytes()
    };
    assert_eq!(d0, tagged(b"hm:grant:scope:v2"));
    assert_ne!(d0, tagged(b"hm:grant:scope:v1"));
    assert_eq!(d0, d(n1, &a, &grant));
    assert!(d0 != d(n2, &a, &grant) && d0 != d(n1, &b, &grant) && d0 != d(n1, &a, &g2));
    let ep = SystemTime::UNIX_EPOCH;
    let exps = [
        None,
        Some(ep),
        Some(ep + Duration::from_nanos(1)),
        Some(ep - Duration::from_secs(1)),
    ];
    let mut ds = Vec::new();
    for na in exps {
        let mut g = grant.clone();
        g.not_after = na;
        assert!(g.proof_bytes_match());
        ds.push(ScopedGrant::scope_digest(n1, &a, &g));
    }
    for i in 0..ds.len() {
        assert!(!ds[i + 1..].contains(&ds[i]));
    }
}
