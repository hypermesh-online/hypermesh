// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! S3.3 — MIRROR ATTESTATIONS: matrix-indexed, sealed by the owner.
//!
//! # The model (locked, D1)
//!
//! An asset's chain is a **linear title** extended only by the holder of the
//! distribution right — create → grant → transfer. That spine is S3.2
//! ([`StateProof::prev_asset_entry`](crate::proof::StateProof::prev_asset_entry)
//! + `asset_seq`), single-parent, and it is NOT what this module touches.
//!
//! Everyone hosting an asset — via its blocks and shards — is a MIRROR
//! (VISION §4: *access IS mirroring*). Each mirror's "I hold and validated
//! this" statement is a [`MirrorAttestation`], and attestations accumulate
//! **OFF the spine**. They never consume a `prev_asset_entry` / `asset_seq`
//! slot, so N mirrors attesting concurrently cannot fork or renumber the title.
//!
//! # Why matrix index, not time
//!
//! *"Think about seeds mirroring on torrent, and how blocks actually hold an
//! index in the matrix."* Attestations are ordered by **matrix position**
//! ([`MatrixIndex`]) — the mirror set is organized **spatially**, not
//! temporally. This is the load-bearing design constraint: a total order over
//! integer lattice points needs no trusted clock, no Lamport counter, and no
//! vector clock. Two mirrors that attest "simultaneously" still have exactly
//! one canonical order, because they occupy different cells of the matrix
//! (and, within a cell, different identities).
//!
//! Consequently [`seal_root`] is a pure function of the SET, not of arrival
//! order: shuffle the input and the root is byte-identical.
//!
//! # The owner's seal
//!
//! Accumulated attestations become durable when the OWNER seals them: a
//! [`MirrorSeal`] (BLAKE3 **Merkle** root over the canonically-ordered set + its
//! cardinality + who sealed it) is written into the `StateProof` body of one
//! checkpoint entry on the spine. The root is a Merkle root rather than a flat
//! fold so that a mirror can OPEN the commitment with its own leaf and path
//! ([`membership_proof`] / [`verify_membership`]) — the on-chain footprint is
//! identical, but the witness travels with the claimant instead of requiring
//! every verifier to retain the full set. Because `proof_hash =
//! BLAKE3(serialize(state_proof))` and `Block::calculate_hash` folds
//! `(asset_hash || proof_hash)`, the seal is hash-committed transitively and
//! FALCON-signed by H3's envelope — with **zero `Block` / `BlockAssetEntry`
//! field change** and **no multi-parent merge**. The spine stays single-parent;
//! mirror history becomes auditable.
//!
//! # Why this cannot ride on `signed_proof`
//!
//! H3's `signed_proof` is `Option<WireSignedProof>` — cardinality **1**, while
//! a title needs N signers; the block-accept gate `signer_binds_to_author`
//! **requires signer == author**, so a third-party signature makes the block
//! REJECT; it signs `json(state_proof)` ("I attest to my own PoS"), not "I
//! attest to this asset at this point"; and it is excluded from
//! `calculate_hash`, so an unchained signature could be stripped undetected.
//! The correct template is `verify_grant` — structural bind + FALCON verify +
//! binding to a **named third party** — and that is what this module follows.
//!
//! # Layering
//!
//! Types and the structural/binding half of verification live here (`lib` is
//! *the types*, VISION §3). FALCON verification lives in BlockMatrix
//! (`blockchain::attestations::verify_attestation`), exactly as `Grant`'s
//! structural half lives here and `verify_grant`'s crypto half lives there —
//! `lib` carries no post-quantum crypto dependency.

use serde::{Deserialize, Serialize};

use crate::proof::WireSignedProof;

mod merkle;
mod seal;
pub use merkle::{
    membership_proof, seal_root, verify_membership, MembershipProof, MerkleStep, SEAL_ROOT_DOMAIN,
};
pub use seal::{
    build_seal, canonical_order, sealed_set_contains, verify_sealed_set, MirrorSeal, SealBreak,
};

/// Domain separator for attestation canonical bytes. A FALCON signature over
/// these bytes can never be replayed as a signature over a `Grant`, a
/// `StateProof`, or a future attestation format.
pub const ATTESTATION_DOMAIN: &[u8] = b"HYPERMESH/S3.3/MIRROR-ATTESTATION/v1";

/// Domain separator for a single attestation's commitment (the leaf folded
/// into a [`MirrorSeal`] root).
pub const ATTESTATION_COMMITMENT_DOMAIN: &[u8] = b"HYPERMESH/S3.3/ATTESTATION-COMMITMENT/v1";

/// S3.4/F1 — largest accepted [`MirrorAttestation::spine_point`], in bytes.
///
/// # Why this field needs a cap at all
///
/// `spine_point` is the ONLY unbounded attacker-chosen field an attestation
/// carries. Everything else is already pinned:
///
/// * `asset_hash`, `matrix_index`, `spine_seq` — fixed width;
/// * `mirror` — [`binds_to_signer`](MirrorAttestation::binds_to_signer) forces
///   it to equal `hex(BLAKE3(pubkey))`, i.e. exactly 64 bytes;
/// * `signature.signer_pubkey` / `signature.signature` — a FALCON-1024 key and
///   detached signature, or the signature does not verify;
/// * `signature.proof_bytes` — must equal
///   [`my_canonical_bytes`](MirrorAttestation::my_canonical_bytes), so it is a
///   function of the fields above **plus `spine_point`**.
///
/// So `spine_point` sets the size of the whole object, and it appears in it
/// TWICE (the field, and again inside `proof_bytes`). Uncapped, an attestor
/// signs a 13 KiB `spine_point` itself — signing imposes no size limit — and
/// each pool slot costs ~30 KiB instead of ~4 KiB.
///
/// # The number, and why nothing honest is near it
///
/// A `spine_point` is a `lineage_id`: `hex(proof_hash)` of the entry the mirror
/// validated (BlockMatrix `BlockAssetEntry::lineage_id`). `proof_hash` is a
/// BLAKE3 digest, so the ONLY value any producer emits is **64 bytes** of
/// lowercase hex. 256 is four times that — enough hex for a 128-byte digest,
/// which is twice the width BLAKE3 or any successor in this codebase produces.
/// Honest material cannot approach it; the 13,400-byte attack cannot come near
/// passing.
///
/// # This is a bound on network input, NOT a proof term
///
/// It gates admission of a third party's statement into local memory. It is not
/// consulted by any [`StateProof`](crate::proof::StateProof), carries no
/// magnitude, and no authorization decision reads it.
pub const MAX_SPINE_POINT_BYTES: usize = 256;

// ---------------------------------------------------------------------------
// MatrixIndex — the spatial ordering key
// ---------------------------------------------------------------------------

/// Integer index of a cell in the Block-MATRIX — the **spatial ordering key**
/// for mirror attestations.
///
/// Deliberately distinct from [`MatrixPosition`](crate::types::MatrixPosition),
/// which is `f64` geospatial data: floats have no total order (`NaN`) and no
/// stable equality, so they cannot key a deterministic, hash-committed set.
/// An index into a lattice is an integer.
///
/// BlockMatrix's `matrix::coordinate::MatrixCoordinate` is the same `(i64,i64,i64)`
/// shape and converts into this via `From`; it lives in BlockMatrix with a
/// large surface of tensor/routing extensions. Hoisting that whole type into
/// `lib` is the de-monolith's job (VISION §7) — this is the minimal ordering
/// key the sealed set needs, and `Ord` (which `MatrixCoordinate` does not
/// derive) is exactly what makes the seal deterministic.
///
/// Ordering is lexicographic on `(x, y, z)` — a total order over the lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MatrixIndex {
    /// X coordinate of the matrix cell.
    pub x: i64,
    /// Y coordinate of the matrix cell.
    pub y: i64,
    /// Z coordinate of the matrix cell.
    pub z: i64,
}

impl MatrixIndex {
    /// Create a matrix index.
    pub fn new(x: i64, y: i64, z: i64) -> Self {
        Self { x, y, z }
    }

    /// The lattice origin.
    pub fn origin() -> Self {
        Self { x: 0, y: 0, z: 0 }
    }

    /// Canonical little-endian encoding — 24 bytes, fixed width, so it needs no
    /// length prefix inside a canonical-bytes stream.
    pub fn canonical_bytes(&self) -> [u8; 24] {
        let mut out = [0u8; 24];
        out[0..8].copy_from_slice(&self.x.to_le_bytes());
        out[8..16].copy_from_slice(&self.y.to_le_bytes());
        out[16..24].copy_from_slice(&self.z.to_le_bytes());
        out
    }
}

impl std::fmt::Display for MatrixIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({},{},{})", self.x, self.y, self.z)
    }
}

/// Length-prefix a byte string into a canonical stream.
///
/// `Grant::canonical_bytes` uses NUL separators; identities and hex digests
/// cannot contain NUL so that is sound there, but a length prefix is
/// unambiguous for ANY input and removes the separator-injection question
/// entirely. Length is `u32` little-endian.
fn push_lp(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

// ---------------------------------------------------------------------------
// MirrorAttestation
// ---------------------------------------------------------------------------

/// A mirror's signed statement: *"at matrix cell C, I hold and independently
/// validated asset A as of spine point P."*
///
/// This is a **third-party** signature by construction — the attestor is
/// normally NOT the asset's author or owner (that is the whole point: a mirror
/// is someone else holding your asset). Verification therefore binds the
/// signature to the ATTESTOR, never to the asset's author.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorAttestation {
    /// `hA` — content hash of the asset being mirrored.
    pub asset_hash: [u8; 32],

    /// WHERE in the matrix this mirror sits. The **ordering key** of the
    /// attestation set (D1): spatial index replaces temporal ordering.
    pub matrix_index: MatrixIndex,

    /// The attesting mirror's identity — `hex(BLAKE3(FALCON-1024 pubkey))`,
    /// the universal actor string (same as `peer_node_id`,
    /// `stake_proof.stake_holder_id`, `Owner.identity_id`, `Grant.grantee`).
    /// No translation layer.
    pub mirror: String,

    /// The SPINE POINT this attestation is made against: the `lineage_id`
    /// (lowercase hex of the entry's `proof_hash`) of the asset's head entry
    /// the mirror validated. Naming the spine point is what makes an
    /// attestation about a specific *point in the title*, not a floating claim.
    pub spine_point: String,

    /// `asset_seq` of that spine point — redundant with `spine_point` by
    /// design, exactly as S3.2's `asset_seq` is redundant with
    /// `prev_asset_entry`: it makes staleness an O(1) integer comparison.
    pub spine_seq: u64,

    /// FALCON-1024 envelope over [`canonical_bytes`](Self::canonical_bytes).
    ///
    /// Reuses the canonical [`WireSignedProof`] envelope rather than minting a
    /// third identical shape (`WireSignedProof` / `GrantSig` already exist):
    /// detached FALCON-1024 signature over `BLAKE3(proof_bytes || nonce)` with
    /// the signer's full public key carried alongside.
    pub signature: WireSignedProof,
}

impl MirrorAttestation {
    /// Canonical bytes of the attested fields (everything except the
    /// signature). This is what `signature.proof_bytes` must equal, and what
    /// gets signed.
    ///
    /// Domain-separated and length-prefixed, so no two distinct attestations —
    /// and nothing outside this format — can produce the same byte string.
    pub fn canonical_bytes(
        asset_hash: &[u8; 32],
        matrix_index: MatrixIndex,
        mirror: &str,
        spine_point: &str,
        spine_seq: u64,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(ATTESTATION_DOMAIN.len() + 128);
        push_lp(&mut out, ATTESTATION_DOMAIN);
        out.extend_from_slice(asset_hash);
        out.extend_from_slice(&matrix_index.canonical_bytes());
        push_lp(&mut out, mirror.as_bytes());
        push_lp(&mut out, spine_point.as_bytes());
        out.extend_from_slice(&spine_seq.to_le_bytes());
        out
    }

    /// Canonical bytes for *this* attestation, from its own fields.
    pub fn my_canonical_bytes(&self) -> Vec<u8> {
        Self::canonical_bytes(
            &self.asset_hash,
            self.matrix_index,
            &self.mirror,
            &self.spine_point,
            self.spine_seq,
        )
    }

    /// The BLAKE3 digest the FALCON signature covers, given canonical bytes and
    /// the envelope nonce — the same recipe as `WireSignedProof` and `GrantSig`.
    pub fn signing_digest(proof_bytes: &[u8], nonce: &[u8; 32]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(proof_bytes);
        hasher.update(nonce);
        *hasher.finalize().as_bytes()
    }

    /// Digest for this attestation's signature.
    pub fn signing_digest_bytes(&self) -> [u8; 32] {
        Self::signing_digest(&self.signature.proof_bytes, &self.signature.nonce)
    }

    /// (1) Structural binding: the envelope covers THIS attestation's fields.
    /// Tampering with the asset, the matrix index, the mirror identity or the
    /// spine point after signing breaks this.
    pub fn proof_bytes_match(&self) -> bool {
        self.signature.proof_bytes == self.my_canonical_bytes()
    }

    /// (3) Identity binding: `hex(BLAKE3(signer_pubkey)) == mirror`.
    ///
    /// Without this any key could mint an attestation asserting that SOMEONE
    /// ELSE mirrors an asset. Note the crucial difference from H3's
    /// `signer_binds_to_author`: the signer binds to the ATTESTOR, which is a
    /// named third party — that is exactly the check `verify_grant` performs
    /// against `Grant.grantor`.
    pub fn binds_to_signer(&self) -> bool {
        let derived = blake3::hash(&self.signature.signer_pubkey)
            .to_hex()
            .to_string();
        self.mirror == derived
    }

    /// Structural validity: non-empty identities, a `spine_point` within
    /// [`MAX_SPINE_POINT_BYTES`], the envelope covering these fields, and the
    /// signer binding to the claimed mirror.
    ///
    /// This is the whole check MINUS the FALCON verification, which lives in
    /// BlockMatrix (step (2) of `verify_attestation`). Never treat this alone
    /// as acceptance.
    ///
    /// # Why the size cap is HERE and nowhere else (S3.4/F1)
    ///
    /// This function is the ONE audit gate. BlockMatrix's `verify_attestation`
    /// calls it, and `record_mirror_attestation` calls that, so a requirement
    /// added here reaches the accept path automatically — which is exactly the
    /// property S3.3's B1 finding forced (a second list at the accept gate is
    /// what diverged before). Putting the cap at the accept gate only would
    /// recreate that divergence in the opposite direction: memory bounded on
    /// the way in, but [`verify_sealed_set`] and [`verify_membership`] still
    /// willing to open a seal over material the pool would never hold.
    pub fn is_structurally_valid(&self) -> bool {
        !self.mirror.is_empty()
            && !self.spine_point.is_empty()
            && self.spine_point.len() <= MAX_SPINE_POINT_BYTES
            && !self.signature.signer_pubkey.is_empty()
            && !self.signature.signature.is_empty()
            && self.proof_bytes_match()
            && self.binds_to_signer()
    }

    /// The key this attestation is ORDERED and DEDUPED by: `(matrix cell,
    /// mirror identity)`.
    ///
    /// Matrix cell first — spatial index is the primary order (D1). Identity
    /// breaks ties, because one cell can hold more than one mirror. One mirror
    /// at one cell has exactly one live attestation; re-attesting at a newer
    /// spine point replaces it rather than accumulating duplicates.
    pub fn order_key(&self) -> (MatrixIndex, &str) {
        (self.matrix_index, self.mirror.as_str())
    }

    /// This attestation's LEAF COMMITMENT — what the seal root folds.
    ///
    /// Covers the canonical bytes **and** the full signature envelope
    /// (pubkey, nonce, signature). Swapping one mirror's signature for
    /// another's, or re-signing with a different nonce, changes the
    /// commitment and therefore the root.
    pub fn commitment(&self) -> [u8; 32] {
        let mut buf = Vec::new();
        push_lp(&mut buf, ATTESTATION_COMMITMENT_DOMAIN);
        push_lp(&mut buf, &self.my_canonical_bytes());
        push_lp(&mut buf, &self.signature.signer_pubkey);
        buf.extend_from_slice(&self.signature.nonce);
        push_lp(&mut buf, &self.signature.signature);
        *blake3::hash(&buf).as_bytes()
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/attestation.rs"]
mod tests;
