// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Seals: a set of attestations put on the owner's chain, and how one fails.

use serde::{Deserialize, Serialize};

use super::merkle::seal_root;
use super::{MatrixIndex, MirrorAttestation};

// ---------------------------------------------------------------------------
// MirrorSeal
// ---------------------------------------------------------------------------

/// The owner's checkpoint over an accumulated attestation set.
///
/// Carried INSIDE [`StateProof`](crate::proof::StateProof) on one spine entry,
/// so it inherits `proof_hash` commitment (and thus the block hash) plus H3's
/// FALCON envelope — with no `Block` / `BlockAssetEntry` field change.
///
/// # Opening the commitment (F1)
///
/// Two capabilities, deliberately different in scope:
/// * [`verify_membership`] — the party ASSERTING that it mirrored an asset
///   supplies its own leaf + [`MembershipProof`]. Needs no global state, works
///   after any restart, and is the durable audit path.
/// * [`verify_sealed_set`] — whole-set verification. Requires the exact set,
///   which the in-memory pool only holds for the current session, so this is a
///   LOCAL-SESSION capability (and the one the sealer itself uses at seal time
///   to mint membership proofs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorSeal {
    /// Lowercase hex of the BLAKE3 Merkle root over the canonically-ordered
    /// set — see [`seal_root`].
    pub root: String,
    /// Number of attestations under the root. Redundant with the root (a
    /// stripped attestation already changes it) but makes truncation an O(1)
    /// check and states the cardinality on-chain.
    pub count: u64,
    /// Identity that sealed — must be an OWNER of the asset (distribution
    /// right). `hex(BLAKE3(FALCON pubkey))`.
    pub sealed_by: String,
}

impl MirrorSeal {
    /// Root as raw bytes, if it is well-formed hex.
    pub fn root_bytes(&self) -> Option<[u8; 32]> {
        let raw = hex::decode(&self.root).ok()?;
        <[u8; 32]>::try_from(raw.as_slice()).ok()
    }
}

/// Why a sealed attestation set failed verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SealBreak {
    /// The presented set has a different cardinality than the seal states.
    CountMismatch {
        /// Cardinality the seal committed to.
        sealed: u64,
        /// Cardinality of the presented set.
        presented: usize,
    },
    /// Two attestations share a `(matrix cell, mirror)` key — the set is not a
    /// well-formed mirror set and its root is not well-defined.
    DuplicateAttestor {
        /// The duplicated matrix cell.
        matrix_index: MatrixIndex,
        /// The duplicated mirror identity.
        mirror: String,
    },
    /// An attestation in the set is not structurally valid (envelope does not
    /// cover its fields, or the signer does not bind to the claimed mirror).
    NotStructurallyValid {
        /// Position in the canonically-ordered set.
        position: usize,
    },
    /// An attestation in the set is for a different asset than the seal claims.
    WrongAsset {
        /// Position in the canonically-ordered set.
        position: usize,
    },
    /// The recomputed root does not equal the sealed root — an attestation was
    /// stripped, added, or altered after sealing.
    RootMismatch {
        /// Root the seal committed to.
        sealed: String,
        /// Root recomputed over the presented set.
        recomputed: String,
    },
}

impl std::fmt::Display for SealBreak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CountMismatch { sealed, presented } => write!(
                f,
                "seal committed to {sealed} attestations, {presented} presented"
            ),
            Self::DuplicateAttestor {
                matrix_index,
                mirror,
            } => write!(
                f,
                "duplicate attestor {mirror} at matrix cell {matrix_index}"
            ),
            Self::NotStructurallyValid { position } => {
                write!(f, "attestation {position} is not structurally valid")
            }
            Self::WrongAsset { position } => {
                write!(f, "attestation {position} is for a different asset")
            }
            Self::RootMismatch { sealed, recomputed } => write!(
                f,
                "seal root {sealed} != recomputed {recomputed} — the attestation set was altered"
            ),
        }
    }
}

/// Canonically order an attestation set: by `(matrix index, mirror)`.
///
/// Returns references in order — the order is a pure function of the SET, so
/// callers may pass attestations in any arrival order.
pub fn canonical_order(attestations: &[MirrorAttestation]) -> Vec<&MirrorAttestation> {
    let mut ordered: Vec<&MirrorAttestation> = attestations.iter().collect();
    ordered.sort_by(|a, b| a.order_key().cmp(&b.order_key()));
    ordered
}

/// Build a [`MirrorSeal`] over `attestations`, sealed by `sealed_by`.
///
/// Caller is responsible for the OWNER check and for having verified each
/// attestation's FALCON signature — this function only commits.
pub fn build_seal(sealed_by: impl Into<String>, attestations: &[MirrorAttestation]) -> MirrorSeal {
    MirrorSeal {
        root: hex::encode(seal_root(attestations)),
        count: attestations.len() as u64,
        sealed_by: sealed_by.into(),
    }
}

/// Verify a presented attestation set against a seal for `asset_hash`.
///
/// Checks, in order: cardinality, per-attestation asset binding and structural
/// validity, no duplicate `(cell, mirror)` key, and finally the recomputed
/// root. A stripped, added, or altered attestation fails.
///
/// This does NOT FALCON-verify — the caller (BlockMatrix) runs
/// `verify_attestation` per attestation when it needs cryptographic proof of
/// WHO attested, exactly as `AssetLineage::verify` leaves signatures to its
/// caller.
///
/// # Scope (F1)
///
/// Whole-set verification needs the whole set, and the attestation pool is
/// in-memory and not rebuilt from blocks — so this is a **local-session**
/// capability. The durable, restart-surviving way to open a seal is
/// [`verify_membership`], where the claimant carries its own witness.
pub fn verify_sealed_set(
    asset_hash: &[u8; 32],
    attestations: &[MirrorAttestation],
    seal: &MirrorSeal,
) -> Result<(), SealBreak> {
    if seal.count != attestations.len() as u64 {
        return Err(SealBreak::CountMismatch {
            sealed: seal.count,
            presented: attestations.len(),
        });
    }

    let ordered = canonical_order(attestations);
    for (position, attestation) in ordered.iter().enumerate() {
        if attestation.asset_hash != *asset_hash {
            return Err(SealBreak::WrongAsset { position });
        }
        if !attestation.is_structurally_valid() {
            return Err(SealBreak::NotStructurallyValid { position });
        }
        if let Some(previous) = position.checked_sub(1).and_then(|p| ordered.get(p)) {
            if previous.order_key() == attestation.order_key() {
                return Err(SealBreak::DuplicateAttestor {
                    matrix_index: attestation.matrix_index,
                    mirror: attestation.mirror.clone(),
                });
            }
        }
    }

    let recomputed = hex::encode(seal_root(attestations));
    if recomputed != seal.root {
        return Err(SealBreak::RootMismatch {
            sealed: seal.root.clone(),
            recomputed,
        });
    }

    Ok(())
}

/// Is `needle` a member of the set the seal commits to?
///
/// Membership is only meaningful against an INTACT set, so the set is verified
/// against the seal first: `Ok(true)` means "this attestation is inside a set
/// that hashes to the sealed root".
pub fn sealed_set_contains(
    asset_hash: &[u8; 32],
    attestations: &[MirrorAttestation],
    seal: &MirrorSeal,
    needle: &MirrorAttestation,
) -> Result<bool, SealBreak> {
    verify_sealed_set(asset_hash, attestations, seal)?;
    let target = needle.commitment();
    Ok(attestations.iter().any(|a| a.commitment() == target))
}
