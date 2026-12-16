// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Scoped Proof-of-State authorization authority with owner-signed grant provenance.
use anyhow::{anyhow, ensure, Result};
use hypermesh_lib::{
    AssetId, GrantScope, NetworkId, NodeId, OperationScope, ProofVerifyContext, ScopedGrant,
};
use pqcrypto_falcon::falcon1024::{self, DetachedSignature as FalconSig, PublicKey as FalconPk};
use pqcrypto_traits::sign::{DetachedSignature, PublicKey};
use std::collections::{HashMap, HashSet};

/// Explicit owners (distribution right) and scoped grants for a `(NetworkId, AssetId)`.
#[derive(Clone, Debug, Default)]
pub struct AssetPolicy {
    pub owners: HashSet<String>,
    pub grants: Vec<ScopedGrant>,
}

/// Fail-closed authority resolving legacy scopes, revocations, and contextual peer access.
pub trait ScopedAuthority: Send + Sync {
    fn resolve_legacy_scope(&self, legacy_scope: &[u8; 32]) -> Option<NetworkId>;
    fn is_revoked(&self, identity_id: &str) -> bool;
    fn authorize(&self, ctx: &ProofVerifyContext, peer_id: &str) -> Result<()>;
}

/// Static trusted authority with explicit scope mappings, membership, revocation, and policy.
#[derive(Clone, Debug, Default)]
pub struct TrustedStaticAuthority {
    scope_map: HashMap<[u8; 32], NetworkId>,
    network_members: HashSet<(NetworkId, String)>,
    revoked: HashSet<String>,
    assets: HashMap<(NetworkId, AssetId), AssetPolicy>,
}
impl TrustedStaticAuthority {
    /// Construct an empty fail-closed authority.
    pub fn new() -> Self {
        Self::default()
    }
    /// Explicitly map a legacy 32-byte scope to a canonical 16-byte `NetworkId`.
    pub fn add_legacy_mapping(&mut self, legacy: [u8; 32], net: NetworkId) -> &mut Self {
        self.scope_map.insert(legacy, net);
        self
    }
    /// Explicitly enroll a known identity in a network.
    pub fn add_member(&mut self, net: NetworkId, id: impl Into<String>) -> &mut Self {
        self.network_members.insert((net, id.into()));
        self
    }
    /// Explicitly revoke an identity across networks, ownerships, and grants.
    pub fn revoke(&mut self, id: impl Into<String>) -> &mut Self {
        self.revoked.insert(id.into());
        self
    }
    /// Register an asset owner (distribution right) within a specific network.
    pub fn register_asset_owner(
        &mut self,
        net: NetworkId,
        id: AssetId,
        owner: impl Into<String>,
    ) -> &mut Self {
        self.asset_policy_mut(net, id).owners.insert(owner.into());
        self
    }
    /// Attach a `ScopedGrant` under its declared `(network_id, asset_id)` policy.
    pub fn add_scoped_grant(&mut self, sg: ScopedGrant) -> &mut Self {
        let key = (sg.network_id, sg.asset_id.clone());
        self.assets.entry(key).or_default().grants.push(sg);
        self
    }
    /// Mutable access to an asset's policy entry for `(net, id)`.
    pub fn asset_policy_mut(&mut self, net: NetworkId, id: AssetId) -> &mut AssetPolicy {
        self.assets.entry((net, id)).or_default()
    }
    /// Dynamically verify a `ScopedGrant` against policy, revocation, expiry, scope, and FALCON-1024 signatures.
    pub fn verify_scoped_grant(
        &self,
        ctx: &ProofVerifyContext,
        pol: &AssetPolicy,
        sg: &ScopedGrant,
        peer_id: &str,
    ) -> bool {
        let OperationScope::Asset(asset, req) = &ctx.scope else {
            return false;
        };
        let g = &sg.grant;
        let ok = sg.network_id == ctx.network_id
            && &sg.asset_id == asset
            && g.grantee == peer_id
            && pol.owners.contains(&g.grantor)
            && !self.revoked.contains(&g.grantor)
            && !g.is_expired(ctx.now)
            && scope_covers(g.scope, *req)
            && g.proof_bytes_match()
            && NodeId::from_public_key(&g.signature.signer_pubkey).to_hex() == g.grantor;
        ok && FalconPk::from_bytes(&g.signature.signer_pubkey).is_ok_and(|pk| {
            let scope_digest = ScopedGrant::scope_digest(ctx.network_id, asset, g);
            verify_falcon(&pk, &g.signing_digest_bytes(), &g.signature.signature)
                && verify_falcon(&pk, &scope_digest, &sg.provenance_sig)
        })
    }
}
impl ScopedAuthority for TrustedStaticAuthority {
    fn resolve_legacy_scope(&self, legacy_scope: &[u8; 32]) -> Option<NetworkId> {
        self.scope_map.get(legacy_scope).copied()
    }
    fn is_revoked(&self, identity_id: &str) -> bool {
        self.revoked.contains(identity_id)
    }
    fn authorize(&self, ctx: &ProofVerifyContext, peer_id: &str) -> Result<()> {
        ensure!(!ctx.peer_pubkey.is_empty(), "empty peer pubkey");
        let derived = NodeId::from_public_key(&ctx.peer_pubkey).to_hex();
        ensure!(derived == peer_id, "peer_id mismatch");
        if let Some(s32) = ctx.legacy_scope {
            let mapped = self.resolve_legacy_scope(&s32);
            ensure!(mapped == Some(ctx.network_id), "bad legacy scope");
        }
        ensure!(!self.is_revoked(peer_id), "peer revoked");
        let member = (ctx.network_id, peer_id.to_string());
        ensure!(self.network_members.contains(&member), "peer not member");
        let OperationScope::Asset(id, _) = &ctx.scope else {
            return Ok(());
        };
        let key = (ctx.network_id, id.clone());
        let pol = self.assets.get(&key).ok_or_else(|| anyhow!("no asset"))?;
        if pol.owners.contains(peer_id) {
            return Ok(());
        }
        let ok = pol
            .grants
            .iter()
            .any(|sg| self.verify_scoped_grant(ctx, pol, sg, peer_id));
        ensure!(ok, "missing valid owner-signed scoped grant");
        Ok(())
    }
}

fn scope_covers(held: GrantScope, req: GrantScope) -> bool {
    use GrantScope::{Read, Transfer, Use};
    matches!(
        (held, req),
        (Transfer, _) | (Use, Read | Use) | (Read, Read)
    )
}
fn verify_falcon(pk: &FalconPk, msg: &[u8], sig: &[u8]) -> bool {
    let ok = |s| falcon1024::verify_detached_signature(&s, msg, pk).is_ok();
    FalconSig::from_bytes(sig).is_ok_and(ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hypermesh_lib::{Grant, GrantSig, StateRequirements};
    use std::time::{Duration, SystemTime};
    use GrantScope::{Read, Transfer, Use};
    use OperationScope::{Asset, Channel};
    const N1: NetworkId = NetworkId([1; 16]);
    const N2: NetworkId = NetworkId([2; 16]);
    struct Id(FalconPk, falcon1024::SecretKey, String);
    impl Id {
        fn new() -> Self {
            let (pk, sk) = falcon1024::keypair();
            Self(pk, sk, NodeId::from_public_key(pk.as_bytes()).to_hex())
        }
        fn ctx(&self, net: NetworkId, scope: OperationScope, secs: u64) -> ProofVerifyContext {
            ProofVerifyContext {
                session_id: [1; 32],
                challenge: [2; 32],
                epoch: 1,
                peer_pubkey: self.0.as_bytes().to_vec(),
                network_id: net,
                legacy_scope: None,
                scope,
                work_preimage: b"w".to_vec(),
                requirements: StateRequirements::default(),
                now: SystemTime::UNIX_EPOCH + Duration::from_secs(secs),
                direction: hypermesh_lib::authz::Direction::InitiatorToResponder,
                bilateral: None,
            }
        }
        fn ok(&self, a: &TrustedStaticAuthority, n: NetworkId, s: OperationScope, t: u64) -> bool {
            a.authorize(&self.ctx(n, s, t), &self.2).is_ok()
        }
        fn grant(&self, to: &str, prov: &Id, not_after: Option<SystemTime>) -> ScopedGrant {
            let mut grant = Grant {
                grantor: self.2.clone(),
                grantee: to.into(),
                scope: Use,
                not_after,
                signature: GrantSig {
                    proof_bytes: Grant::canonical_bytes(&self.2, to, Use, not_after),
                    signature: Vec::new(),
                    signer_pubkey: self.0.as_bytes().to_vec(),
                    nonce: [7; 32],
                },
            };
            let s = |m: &[u8], k| falcon1024::detached_sign(m, k).as_bytes().to_vec();
            grant.signature.signature = s(&grant.signing_digest_bytes(), &self.1);
            let asset_id = AssetId::from("a1");
            let provenance_sig = s(&ScopedGrant::scope_digest(N1, &asset_id, &grant), &prov.1);
            ScopedGrant {
                grant,
                network_id: N1,
                asset_id,
                provenance_sig,
            }
        }
    }
    fn pair() -> (AssetId, Id, Id, TrustedStaticAuthority) {
        let (a1, o, g) = (AssetId::from("a1"), Id::new(), Id::new());
        let mut a = TrustedStaticAuthority::new();
        a.add_member(N1, &o.2).add_member(N1, &g.2);
        a.register_asset_owner(N1, a1.clone(), &o.2);
        (a1, o, g, a)
    }
    #[test]
    fn membership_identity_revocation_and_legacy_scope() {
        let (a1, o, m1, mut a) = pair();
        let (l1, l2, lb, m2, u) = ([10; 32], [20; 32], [99; 32], Id::new(), Id::new());
        a.add_legacy_mapping(l1, N1).add_legacy_mapping(l2, N2);
        a.add_member(N2, &m2.2);
        let leg = |s| ProofVerifyContext {
            legacy_scope: Some(s),
            ..m1.ctx(N1, Channel, 100)
        };
        let mut empty = m1.ctx(N1, Channel, 100);
        empty.peer_pubkey.clear();
        let err = |c| a.authorize(&c, &m1.2).is_err();
        assert!(a.resolve_legacy_scope(&l1) == Some(N1) && a.resolve_legacy_scope(&lb).is_none());
        assert!(m1.ok(&a, N1, Channel, 100) && a.authorize(&leg(l1), &m1.2).is_ok());
        assert!(err(empty) && err(m2.ctx(N1, Channel, 100)) && err(leg(lb)) && err(leg(l2)));
        assert!(!u.ok(&a, N1, Channel, 100) && !u.ok(&a, N1, Asset(a1.clone(), Read), 100));
        assert!(!m2.ok(&a, N1, Channel, 100) && !m2.ok(&a, N1, Asset(a1.clone(), Read), 100));
        a.revoke(&m1.2).revoke(&o.2);
        assert!(a.is_revoked(&m1.2) && !m1.ok(&a, N1, Channel, 100));
        assert!(!o.ok(&a, N1, Asset(a1, Read), 100));
    }
    #[test]
    fn scoped_grant_negative_provenance_tamper_and_cross_scope() {
        let (a1, o, g, mut auth) = pair();
        let (a2, out, no, other) = (AssetId::from("a2"), Id::new(), Id::new(), Id::new());
        auth.add_member(N1, &no.2).add_member(N2, &o.2);
        auth.add_member(N2, &g.2);
        auth.register_asset_owner(N1, a2.clone(), &o.2);
        auth.register_asset_owner(N2, a1.clone(), &o.2);
        assert!(!o.ok(&auth, N1, Asset(AssetId::from("none"), Read), 100));
        let e = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(110));
        let valid = o.grant(&g.2, &o, e);
        let (mut bare, mut esc, mut bsig) = (valid.clone(), valid.clone(), valid.clone());
        (bare.provenance_sig, esc.grant.scope) = (Vec::new(), Transfer);
        bsig.grant.signature.signature[0] ^= 1;
        let mut bads = vec![bare, esc, bsig, o.grant(&g.2, &other, e)];
        bads.extend([no.grant(&g.2, &no, e), o.grant(&out.2, &o, e)]);
        let r1 = Asset(a1.clone(), Read);
        for bad in bads {
            let (mut a, r) = (auth.clone(), r1.clone());
            assert!(!g.ok(a.add_scoped_grant(bad), N1, r.clone(), 100) && !out.ok(&a, N1, r, 100));
        }
        let (mut cross, mut cn, mut ca) = (auth, valid.clone(), valid.clone());
        (cn.network_id, ca.asset_id) = (N2, a2.clone());
        let p2 = cross.asset_policy_mut(N2, a1);
        p2.grants.extend([valid.clone(), cn]);
        let pa = cross.asset_policy_mut(N1, a2.clone());
        pa.grants.extend([valid, ca]);
        assert!(!g.ok(&cross, N2, r1, 100) && !g.ok(&cross, N1, Asset(a2, Read), 100));
    }
    #[test]
    fn owner_and_scoped_grant_positive_boundaries_expiry_and_revocation() {
        let (a1, o, g, mut auth) = pair();
        let s = |act| Asset(a1.clone(), act);
        assert!(o.ok(&auth, N1, s(Transfer), 100));
        let e = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(110));
        auth.add_scoped_grant(o.grant(&g.2, &o, e));
        assert!(g.ok(&auth, N1, s(Read), 100) && g.ok(&auth, N1, s(Use), 110));
        assert!(!g.ok(&auth, N1, s(Transfer), 100) && !g.ok(&auth, N1, s(Read), 111));
        assert!(!g.ok(auth.revoke(&o.2), N1, s(Read), 100));
    }
    #[test]
    fn scoped_grant_expiry_integrity() {
        let (a1, o, g, base) = pair();
        let ep = SystemTime::UNIX_EPOCH;
        let (ns, ms) = (Duration::from_nanos, Duration::from_millis);
        let ok = |sg: &ScopedGrant, now| {
            let mut c = g.ctx(N1, Asset(a1.clone(), Read), 0);
            c.now = now;
            let mut a = base.clone();
            a.add_scoped_grant(sg.clone()).authorize(&c, &g.2).is_ok()
        };
        let sg = o.grant(&g.2, &o, Some(ep));
        assert!(ok(&sg, ep) && !ok(&sg, ep + ns(1)));
        for na in [None, Some(ep + ms(500))] {
            let mut t = sg.clone();
            t.grant.not_after = na;
            assert!(t.grant.proof_bytes_match() && !ok(&t, ep) && !ok(&t, ep + ms(250)));
        }
        let sub = ep + ms(100_500);
        let sg2 = o.grant(&g.2, &o, Some(sub));
        assert!(ok(&sg2, sub) && !ok(&sg2, sub + ns(1)));
    }
}
