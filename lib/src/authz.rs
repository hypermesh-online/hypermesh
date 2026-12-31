// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Authorization model — owner / grant / capacity.
//!
//! CANONICAL MODEL (asset-pos-model-canonical):
//! - OWNER holds the **distribution right** over an asset.
//! - A GRANTEE holds **access** — a grant of `Read`/`Use`/`Transfer` is the
//!   right to hold, PoS-validate, and serve (i.e. the grantee becomes a
//!   MIRROR). Access is authorization, never a magnitude.
//! - PoStake is AUTHORIZATION: a FALCON identity binding, never a stake
//!   amount / coin quantity. There is NO quota and NO coin logic here.
//! - CAPACITY is a descriptive asset attribute (an adapter's
//!   `CapacityProfile`), never a proof and never a gate.
//!
//! A [`Grant`] is signed with a [`GrantSig`] — the same recipe as the
//! `WireSignedProof` envelope used for state proofs: a FALCON-1024 detached
//! signature over `BLAKE3(proof_bytes || nonce)`, carrying the signer's
//! public key so the grant is cryptographically bound to the grantor.

use crate::types::{AssetId, NetworkId};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

// ---------------------------------------------------------------------------
// Owner
// ---------------------------------------------------------------------------

/// An owner of an asset — holds the distribution right.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Owner {
    /// Identity of the owner (BLAKE3 hex of the FALCON-1024 public key).
    pub identity_id: String,
}

impl Owner {
    /// Create a new owner from an identity id.
    pub fn new(identity_id: impl Into<String>) -> Self {
        Self {
            identity_id: identity_id.into(),
        }
    }
}

// ---------------------------------------------------------------------------
// GrantScope
// ---------------------------------------------------------------------------

/// What a grant authorizes. NO `Quota` — load balancing is emergent, never a
/// quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GrantScope {
    /// Right to read the asset (hold + PoS-validate + serve as a mirror).
    Read,
    /// Right to use the asset (invoke / execute).
    Use,
    /// Right to transfer the asset (re-grant / hand off distribution).
    Transfer,
}

// ---------------------------------------------------------------------------
// GrantSig — WireSignedProof recipe applied to a grant
// ---------------------------------------------------------------------------

/// FALCON-1024 signature envelope over the canonical bytes of a [`Grant`].
///
/// Same recipe as the state-proof `WireSignedProof`: the signature is a
/// detached FALCON-1024 signature over `BLAKE3(proof_bytes || nonce)`, and the
/// signer's public key is carried so the grant is bound to the grantor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantSig {
    /// Canonical serialized grant bytes that were signed.
    #[serde(with = "crate::bytes_in_text")]
    pub proof_bytes: Vec<u8>,
    /// FALCON-1024 detached signature over `BLAKE3(proof_bytes || nonce)`.
    #[serde(with = "crate::bytes_in_text")]
    pub signature: Vec<u8>,
    /// Signer's full FALCON-1024 public key.
    #[serde(with = "crate::bytes_in_text")]
    pub signer_pubkey: Vec<u8>,
    /// Random nonce to prevent replay.
    pub nonce: [u8; 32],
}

impl GrantSig {
    /// Returns true iff this signature was produced by `pubkey` (raw FALCON
    /// bytes). Used to enforce that the grant signer is the grantor.
    pub fn signer_matches(&self, pubkey: &[u8]) -> bool {
        self.signer_pubkey == pubkey
    }
}

// ---------------------------------------------------------------------------
// Grant
// ---------------------------------------------------------------------------

/// A grant of access from an owner (`grantor`) to a `grantee`.
///
/// A grant of `Read`/`Use` makes the grantee a MIRROR — the right to hold,
/// PoS-validate, and serve the asset. It is authorization, never a magnitude.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// Identity of the granting owner.
    pub grantor: String,
    /// Identity being granted access.
    pub grantee: String,
    /// What is authorized.
    pub scope: GrantScope,
    /// Optional expiry — `None` means the grant does not expire.
    pub not_after: Option<SystemTime>,
    /// FALCON-1024 signature binding this grant to the grantor.
    pub signature: GrantSig,
}

impl Grant {
    /// Canonical bytes of the grant's authorizing fields (everything except
    /// the signature). This is what `signature.proof_bytes` must equal for a
    /// grant to be well-formed, and what gets signed.
    pub fn canonical_bytes(
        grantor: &str,
        grantee: &str,
        scope: GrantScope,
        not_after: Option<SystemTime>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(grantor.as_bytes());
        out.push(0);
        out.extend_from_slice(grantee.as_bytes());
        out.push(0);
        out.push(match scope {
            GrantScope::Read => 0,
            GrantScope::Use => 1,
            GrantScope::Transfer => 2,
        });
        let secs = not_after
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.extend_from_slice(&secs.to_le_bytes());
        out
    }

    /// Canonical bytes for *this* grant (from its own fields).
    pub fn my_canonical_bytes(&self) -> Vec<u8> {
        Self::canonical_bytes(&self.grantor, &self.grantee, self.scope, self.not_after)
    }

    /// The BLAKE3 digest that the FALCON signature covers, given the grant's
    /// canonical bytes and the signature nonce.
    fn signing_digest(proof_bytes: &[u8], nonce: &[u8; 32]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(proof_bytes);
        hasher.update(nonce);
        *hasher.finalize().as_bytes()
    }

    /// Digest for this grant's signature.
    pub fn signing_digest_bytes(&self) -> [u8; 32] {
        Self::signing_digest(&self.signature.proof_bytes, &self.signature.nonce)
    }

    /// True iff the signature's `proof_bytes` matches this grant's own
    /// canonical bytes (structural binding — does NOT verify the FALCON
    /// signature; crypto lives in TrustChain).
    pub fn proof_bytes_match(&self) -> bool {
        self.signature.proof_bytes == self.my_canonical_bytes()
    }

    /// True iff this grant is expired as of `now`.
    pub fn is_expired(&self, now: SystemTime) -> bool {
        matches!(self.not_after, Some(t) if now > t)
    }
}

// ---------------------------------------------------------------------------
// AuthorizationSet + AuthDecision
// ---------------------------------------------------------------------------

/// The complete authorization state for an asset: its owners and grants.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationSet {
    /// Owners holding the distribution right.
    pub owners: Vec<Owner>,
    /// Grants of access to grantees.
    pub grants: Vec<Grant>,
}

/// Result of an authorization check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthDecision {
    /// Access is authorized.
    Allowed,
    /// Access is denied, with a human-readable reason.
    Denied(String),
}

impl AuthDecision {
    /// True iff allowed.
    pub fn is_allowed(&self) -> bool {
        matches!(self, AuthDecision::Allowed)
    }
}

impl AuthorizationSet {
    /// Create an authorization set with a single owner and no grants.
    pub fn with_owner(identity_id: impl Into<String>) -> Self {
        Self {
            owners: vec![Owner::new(identity_id)],
            grants: Vec::new(),
        }
    }

    /// Is `identity_id` an owner (distribution right)?
    pub fn is_owner(&self, identity_id: &str) -> bool {
        self.owners.iter().any(|o| o.identity_id == identity_id)
    }

    /// Structural authorization decision for `identity_id` requesting `scope`
    /// as of `now`.
    ///
    /// Owners are always allowed. Otherwise a non-expired grant to
    /// `identity_id` with a `scope` that covers the request authorizes it.
    /// `Transfer` covers `Use` and `Read`; `Use` covers `Read`.
    ///
    /// This is the structural decision only — it assumes grant signatures were
    /// already verified at ingest (crypto lives in TrustChain).
    pub fn decide(&self, identity_id: &str, scope: GrantScope, now: SystemTime) -> AuthDecision {
        if self.is_owner(identity_id) {
            return AuthDecision::Allowed;
        }
        let covered = self.grants.iter().any(|g| {
            g.grantee == identity_id && !g.is_expired(now) && scope_covers(g.scope, scope)
        });
        if covered {
            AuthDecision::Allowed
        } else {
            AuthDecision::Denied(format!(
                "{identity_id} is not an owner and holds no grant covering {scope:?}"
            ))
        }
    }
}

/// True iff a `held` grant scope authorizes a `requested` scope.
/// Ordering: `Transfer` ⊇ `Use` ⊇ `Read`.
fn scope_covers(held: GrantScope, requested: GrantScope) -> bool {
    fn rank(s: GrantScope) -> u8 {
        match s {
            GrantScope::Read => 0,
            GrantScope::Use => 1,
            GrantScope::Transfer => 2,
        }
    }
    rank(held) >= rank(requested)
}

/// Which way an operation flows between the parties of a bilateral exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Direction {
    InitiatorToResponder = 1,
    ResponderToInitiator = 2,
}
impl Direction {
    /// The opposite direction.
    pub fn reverse(self) -> Self {
        match self {
            Self::InitiatorToResponder => Self::ResponderToInitiator,
            Self::ResponderToInitiator => Self::InitiatorToResponder,
        }
    }
    /// Stable one-byte code: the explicit discriminant.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// Exact authorization triple: unlike [`AuthorizationSet::decide`], matching never widens.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExactAuthorization {
    pub network_id: NetworkId,
    pub asset_id: AssetId,
    pub scope: GrantScope,
}
impl ExactAuthorization {
    /// Canonical digest (`hm:authz:exact:v1`); the asset id is length-prefixed.
    pub fn digest(&self) -> [u8; 32] {
        let id = self.asset_id.0.as_bytes();
        let mut h = blake3::Hasher::new();
        h.update(b"hm:authz:exact:v1").update(&self.network_id.0);
        h.update(&(id.len() as u64).to_le_bytes()).update(id);
        h.update(&[match self.scope {
            GrantScope::Read => 0,
            GrantScope::Use => 1,
            GrantScope::Transfer => 2,
        }]);
        *h.finalize().as_bytes()
    }
    /// Token-consumption match: the same triple in the same direction, exactly.
    pub fn permits(&self, held: Direction, requested: &Self, wanted: Direction) -> bool {
        self == requested && held == wanted
    }
}

// ---------------------------------------------------------------------------
// CapacityProfile — descriptive, never a proof
// ---------------------------------------------------------------------------

/// A single named capacity dimension of an asset (descriptive only).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacityDimension {
    /// Name of the dimension (e.g. "cpu_cores", "storage_bytes").
    pub name: String,
    /// Total descriptive units in this dimension.
    pub total_units: u64,
}

/// Descriptive capacity of an asset. This is an attribute, NOT a proof and
/// NEVER a gate — capacity is never validated against a minimum.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacityProfile {
    /// Capacity dimensions.
    pub dimensions: Vec<CapacityDimension>,
}

impl CapacityProfile {
    /// Total units advertised for `name`, if present.
    pub fn units(&self, name: &str) -> Option<u64> {
        self.dimensions
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.total_units)
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/authz.rs"]
mod tests;
