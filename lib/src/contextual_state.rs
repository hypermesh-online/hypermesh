// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Shared contextual Proof-of-State seam: canonical commitment, scoped grant digest, and capability tokens.
use crate::authz::{Grant, GrantScope};
use crate::proof::StateRequirements;
use crate::types::{AssetId, NetworkId, NodeId};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::{fmt, time::SystemTime};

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

/// Operation class bound into a contextual state proof and capability token.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OperationScope {
    Channel,
    Asset(AssetId, GrantScope),
}

/// Caller-supplied verification context bound into `WorkProof::work_hash`.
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
}
impl ProofVerifyContext {
    /// Canonical length-prefixed BLAKE3 commitment over all context fields.
    pub fn expected_work_hash(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:pos:commit:v1")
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
    /// Canonical BLAKE3 binding digest covering `(network_id, asset_id, grant)`.
    pub fn scope_digest(network_id: NetworkId, asset_id: &AssetId, grant: &Grant) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:grant:scope:v1").update(&network_id.0);
        hash_bytes(&mut h, asset_id.0.as_bytes());
        h.update(&grant.signing_digest_bytes());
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
impl VerifierKey {
    pub fn generate() -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:verifier:key:v1");
        h.update(uuid::Uuid::new_v4().as_bytes());
        h.update(uuid::Uuid::new_v4().as_bytes());
        let secret = *h.finalize().as_bytes();
        Self { secret }
    }
    pub fn mint(&self, peer_id: String, ctx: &ProofVerifyContext) -> VerifiedStateToken {
        let mut tok = VerifiedStateToken {
            peer_id,
            network_id: ctx.network_id,
            scope: ctx.scope.clone(),
            session_id: ctx.session_id,
            challenge: ctx.challenge,
            epoch: ctx.epoch,
            tag: [0u8; 32],
        };
        tok.tag = *self.tag(&tok, tok.network_id, &tok.scope).as_bytes();
        tok
    }
    pub fn authorize_asset(
        &self,
        token: VerifiedStateToken,
        net: NetworkId,
        id: &AssetId,
        act: GrantScope,
    ) -> Result<String> {
        self.auth(token, net, &OperationScope::Asset(id.clone(), act))
    }
    pub fn authorize_channel(&self, token: VerifiedStateToken, net: NetworkId) -> Result<String> {
        self.auth(token, net, &OperationScope::Channel)
    }
    fn auth(&self, t: VerifiedStateToken, net: NetworkId, s: &OperationScope) -> Result<String> {
        let ok = blake3::Hash::from(t.tag) == self.tag(&t, net, s);
        if !ok || t.network_id != net || &t.scope != s {
            bail!("verified state token rejected for requested network/scope");
        }
        Ok(t.peer_id)
    }
    fn tag(&self, t: &VerifiedStateToken, net: NetworkId, s: &OperationScope) -> blake3::Hash {
        let mut h = blake3::Hasher::new_keyed(&self.secret);
        h.update(b"hm:token:v1");
        hash_bytes(&mut h, t.peer_id.as_bytes());
        h.update(&net.0);
        hash_scope(&mut h, s);
        h.update(&t.session_id).update(&t.challenge);
        h.update(&t.epoch.to_le_bytes()).finalize()
    }
}

/// Shared trait for contextual Proof-of-State verification and token authorization.
#[async_trait::async_trait]
pub trait ContextualProofVerifier: Send + Sync {
    async fn verify(&self, wire: &[u8], ctx: &ProofVerifyContext) -> Result<VerifiedStateToken>;
    fn authorize_asset(
        &self,
        token: VerifiedStateToken,
        net: NetworkId,
        id: &AssetId,
        act: GrantScope,
    ) -> Result<String>;
    fn authorize_channel(&self, token: VerifiedStateToken, net: NetworkId) -> Result<String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{authz::GrantSig, types::DEFAULT_NETWORK};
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
    fn capability_enforces_exact_scope_and_network() {
        let k = VerifierKey::generate();
        let (n1, n2) = (NetworkId([1; 16]), NetworkId([2; 16]));
        let (a, b) = (AssetId::from("a"), AssetId::from("b"));
        let mint = |c: &ProofVerifyContext| k.mint("p1".into(), c);
        let ch_auth = |c, n| k.authorize_channel(mint(c), n);
        let as_auth = |c, n, id, act| k.authorize_asset(mint(c), n, id, act);
        let ch = ctx(n1, Channel, b"p1");
        let tok = mint(&ch);
        assert!(tok.peer_id() == "p1" && tok.network_id() == n1 && tok.scope() == &Channel);
        assert_eq!(k.authorize_channel(tok, n1).expect("ch"), "p1");
        let rd = ctx(n1, Asset(a.clone(), Read), b"p1");
        assert_eq!(as_auth(&rd, n1, &a, Read).expect("rd"), "p1");
        assert!(as_auth(&ch, n1, &a, Read).is_err() && ch_auth(&rd, n1).is_err());
        assert!(as_auth(&rd, n2, &a, Read).is_err() && as_auth(&rd, n1, &b, Read).is_err());
        assert!(as_auth(&rd, n1, &a, Use).is_err() && as_auth(&rd, n1, &a, Transfer).is_err());
        assert!(as_auth(&ctx(n1, Asset(a.clone(), Transfer), b"p1"), n1, &a, Read).is_err());
        let def = ctx(DEFAULT_NETWORK, Channel, b"p1");
        assert_eq!(ch_auth(&def, DEFAULT_NETWORK).expect("def"), "p1");
        assert!(ch_auth(&def, n1).is_err());
    }
    #[test]
    fn verifier_key_rejects_wrong_issuer_and_redacts_debug() {
        let (k1, k2) = (VerifierKey::generate(), VerifierKey::generate());
        let (net, a) = (NetworkId([3; 16]), AssetId::from("a"));
        let at = k2.mint("px".into(), &ctx(net, Asset(a.clone(), Read), b"p"));
        let ct = k2.mint("px".into(), &ctx(net, Channel, b"p"));
        assert!(k1.authorize_asset(at, net, &a, Read).is_err());
        assert!(k1.authorize_channel(ct, net).is_err());
        assert_eq!(format!("{k1:?}"), "VerifierKey([REDACTED])");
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
        assert_eq!(d0, d(n1, &a, &grant));
        assert!(d0 != d(n2, &a, &grant) && d0 != d(n1, &b, &grant) && d0 != d(n1, &a, &g2));
    }
}
