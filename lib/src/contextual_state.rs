// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Shared contextual Proof-of-State seam: canonical commitment, scoped grant digest, and capability tokens.
use crate::authz::{Direction, Grant, GrantScope};
use crate::proof::{OperationCommitment, StateRequirements};
use crate::types::{AssetAddress, AssetId, NetworkId, NodeId};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::{fmt, time::SystemTime};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Hard upper bound on serialized proof envelopes accepted by contextual verifiers.
pub const MAX_ENVELOPE_BYTES: usize = 64 * 1024;
fn hash_bytes(h: &mut blake3::Hasher, data: &[u8]) {
    h.update(&(data.len() as u64).to_le_bytes()).update(data);
}
fn hash_scope(h: &mut blake3::Hasher, scope: &OperationScope) {
    let OperationScope::Asset(id, act) = scope else {
        h.update(&[0u8]);
        return;
    };
    h.update(&[1u8]);
    hash_bytes(h, id.0.as_bytes());
    h.update(&[match act {
        GrantScope::Read => 0u8,
        GrantScope::Use => 1u8,
        GrantScope::Transfer => 2u8,
    }]);
}
fn hash_expiry(h: &mut blake3::Hasher, not_after: Option<SystemTime>) {
    let Some(t) = not_after else {
        h.update(&[0u8]);
        return;
    };
    let (tag, d) = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => (1u8, d),
        Err(e) => (2u8, e.duration()),
    };
    h.update(&[tag])
        .update(&d.as_secs().to_le_bytes())
        .update(&d.subsec_nanos().to_le_bytes());
}

/// Operation class bound into a contextual state proof and capability token.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OperationScope {
    Channel,
    Asset(AssetId, GrantScope),
}

/// Live trusted context supplied by a caller when consuming a [`VerifiedStateToken`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TokenUseContext {
    pub network_id: NetworkId,
    pub session_id: [u8; 32],
    pub challenge: [u8; 32],
    pub epoch: u64,
    pub direction: Direction,
    pub bilateral: Option<[u8; 32]>,
}

/// Bilateral dimensions a [`ProofVerifyContext`] lacks; the peer is derived from `peer_pubkey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BilateralBinding {
    pub local_node: NodeId,
    pub peer_initiated: bool,
    pub local_locality: AssetAddress,
    pub peer_locality: AssetAddress,
    pub network_genesis: [u8; 32],
    pub operation: OperationCommitment,
}

/// Caller-supplied verification context for a contextual state proof.
///
/// Committed into `WorkProof::work_hash` (`expected_work_hash`): `peer_pubkey`,
/// `session_id`, `challenge`, `epoch`, `network_id`, `legacy_scope`, `scope`, and
/// `work_preimage`. Local verifier-side inputs (not hashed into `expected_work_hash`):
/// `requirements` and `now`. Bound contexts add [`Self::bilateral_commitment`] under a v2 tag.
#[derive(Clone, Debug)]
pub struct ProofVerifyContext {
    pub session_id: [u8; 32],
    pub challenge: [u8; 32],
    pub epoch: u64,
    pub peer_pubkey: Vec<u8>,
    pub network_id: NetworkId,
    pub legacy_scope: Option<[u8; 32]>,
    pub scope: OperationScope,
    pub work_preimage: Vec<u8>,
    pub requirements: StateRequirements,
    pub now: SystemTime,
    pub direction: Direction,
    pub bilateral: Option<BilateralBinding>,
}
impl ProofVerifyContext {
    /// Extract the live token context: network, session, challenge, epoch, direction, binding.
    pub fn token_use_context(&self) -> TokenUseContext {
        TokenUseContext {
            network_id: self.network_id,
            session_id: self.session_id,
            challenge: self.challenge,
            epoch: self.epoch,
            direction: self.direction,
            bilateral: self.bilateral_commitment(),
        }
    }
    /// Bilateral commitment (`hm:pos:bilateral:v1`): initiator then responder identity and
    /// locality, network, genesis, session, direction, challenge, epoch, operation and scope.
    pub fn bilateral_commitment(&self) -> Option<[u8; 32]> {
        let b = self.bilateral.as_ref()?;
        let peer = NodeId::from_public_key(&self.peer_pubkey);
        let (ids, places) = ([b.local_node, peer], [b.local_locality, b.peer_locality]);
        let (i, r) = if b.peer_initiated { (1, 0) } else { (0, 1) };
        let mut h = blake3::Hasher::new();
        h.update(b"hm:pos:bilateral:v1").update(&ids[i].0);
        h.update(&ids[r].0).update(places[i].as_bytes());
        h.update(places[r].as_bytes()).update(&self.network_id.0);
        h.update(&b.network_genesis).update(&self.session_id);
        h.update(&[self.direction.code()]).update(&self.challenge);
        h.update(&self.epoch.to_le_bytes()).update(&b.operation.0);
        hash_scope(&mut h, &self.scope);
        Some(*h.finalize().as_bytes())
    }
    /// Canonical length-prefixed BLAKE3 commitment over the committed context fields.
    pub fn expected_work_hash(&self) -> [u8; 32] {
        let bilateral = self.bilateral_commitment();
        let tag = bilateral.map_or(&b"hm:pos:commit:v1"[..], |_| b"hm:pos:commit:v2");
        let mut h = blake3::Hasher::new();
        h.update(tag)
            .update(&NodeId::from_public_key(&self.peer_pubkey).0);
        h.update(&self.session_id).update(&self.challenge);
        h.update(&self.epoch.to_le_bytes())
            .update(&self.network_id.0);
        match &self.legacy_scope {
            Some(s) => h.update(&[1u8]).update(s),
            None => h.update(&[0u8]),
        };
        hash_scope(&mut h, &self.scope);
        hash_bytes(&mut h, &self.work_preimage);
        h.update(bilateral.as_slice().as_flattened()); // empty when unbound
        *h.finalize().as_bytes()
    }
}

/// Detached authorization grant cryptographically bound to a network and asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedGrant {
    pub grant: Grant,
    pub network_id: NetworkId,
    pub asset_id: AssetId,
    pub provenance_sig: Vec<u8>,
}
impl ScopedGrant {
    /// Canonical BLAKE3 binding digest covering `(network_id, asset_id, grant, exact not_after)`.
    pub fn scope_digest(network_id: NetworkId, asset_id: &AssetId, grant: &Grant) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:grant:scope:v2").update(&network_id.0);
        hash_bytes(&mut h, asset_id.0.as_bytes());
        h.update(&grant.signing_digest_bytes());
        hash_expiry(&mut h, grant.not_after);
        *h.finalize().as_bytes()
    }
}

/// Opaque single-use capability token minted by a trusted [`VerifierKey`].
pub struct VerifiedStateToken {
    peer_id: String,
    network_id: NetworkId,
    scope: OperationScope,
    session_id: [u8; 32],
    challenge: [u8; 32],
    epoch: u64,
    direction: Direction,
    bilateral: Option<[u8; 32]>,
    tag: [u8; 32],
}
impl VerifiedStateToken {
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }
    pub fn network_id(&self) -> NetworkId {
        self.network_id
    }
    pub fn scope(&self) -> &OperationScope {
        &self.scope
    }
}

/// Non-cloneable verifier capability key derived strictly from OS CSPRNG.
pub struct VerifierKey {
    secret: [u8; 32],
}
impl fmt::Debug for VerifierKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VerifierKey([REDACTED])")
    }
}
impl Drop for VerifierKey {
    fn drop(&mut self) {
        self.zeroize_secret();
    }
}
impl ZeroizeOnDrop for VerifierKey {}
impl VerifierKey {
    pub fn generate() -> Result<Self> {
        Self::generate_with(getrandom::getrandom)
    }
    fn generate_with<E: fmt::Display>(
        fill: impl FnOnce(&mut [u8]) -> std::result::Result<(), E>,
    ) -> Result<Self> {
        let mut key = Self { secret: [0u8; 32] };
        if let Err(err) = fill(&mut key.secret) {
            key.zeroize_secret();
            bail!("OS CSPRNG failure generating VerifierKey: {err}");
        }
        Ok(key)
    }
    fn zeroize_secret(&mut self) {
        self.secret.zeroize();
    }
    pub fn mint(&self, peer_id: String, ctx: &ProofVerifyContext) -> VerifiedStateToken {
        let use_ctx = ctx.token_use_context();
        let tag = *self.tag(&peer_id, &use_ctx, &ctx.scope).as_bytes();
        VerifiedStateToken {
            peer_id,
            network_id: ctx.network_id,
            scope: ctx.scope.clone(),
            session_id: ctx.session_id,
            challenge: ctx.challenge,
            epoch: ctx.epoch,
            direction: use_ctx.direction,
            bilateral: use_ctx.bilateral,
            tag,
        }
    }
    pub fn authorize_asset(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
        id: &AssetId,
        act: GrantScope,
    ) -> Result<String> {
        self.auth(token, use_ctx, &OperationScope::Asset(id.clone(), act))
    }
    pub fn authorize_channel(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
    ) -> Result<String> {
        self.auth(token, use_ctx, &OperationScope::Channel)
    }
    fn auth(
        &self,
        t: VerifiedStateToken,
        use_ctx: &TokenUseContext,
        s: &OperationScope,
    ) -> Result<String> {
        let ok = blake3::Hash::from(t.tag) == self.tag(&t.peer_id, use_ctx, s);
        if !ok
            || t.network_id != use_ctx.network_id
            || t.session_id != use_ctx.session_id
            || t.challenge != use_ctx.challenge
            || t.epoch != use_ctx.epoch
            || t.direction != use_ctx.direction
            || t.bilateral != use_ctx.bilateral
            || &t.scope != s
        {
            bail!("verified state token rejected for requested context/scope");
        }
        Ok(t.peer_id)
    }
    fn tag(&self, peer_id: &str, use_ctx: &TokenUseContext, s: &OperationScope) -> blake3::Hash {
        let mut h = blake3::Hasher::new_keyed(&self.secret);
        h.update(b"hm:token:v2");
        hash_bytes(&mut h, peer_id.as_bytes());
        h.update(&use_ctx.network_id.0);
        hash_scope(&mut h, s);
        h.update(&use_ctx.session_id).update(&use_ctx.challenge);
        h.update(&[use_ctx.direction.code(), use_ctx.bilateral.is_some() as u8]);
        h.update(&use_ctx.bilateral.unwrap_or_default());
        h.update(&use_ctx.epoch.to_le_bytes()).finalize()
    }
}

/// Shared trait for contextual Proof-of-State verification and token authorization.
#[async_trait::async_trait]
pub trait ContextualProofVerifier: Send + Sync {
    async fn verify(&self, wire: &[u8], ctx: &ProofVerifyContext) -> Result<VerifiedStateToken>;
    fn authorize_asset(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
        id: &AssetId,
        act: GrantScope,
    ) -> Result<String>;
    fn authorize_channel(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
    ) -> Result<String>;
}

#[cfg(test)]
mod tests {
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
}
