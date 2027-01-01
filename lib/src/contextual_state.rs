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
#[path = "tests/contextual_state.rs"]
mod tests;
