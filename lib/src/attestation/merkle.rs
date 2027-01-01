// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The Merkle root of a sealed set, and the proof that one member is in it.

use serde::{Deserialize, Serialize};

use super::seal::{canonical_order, MirrorSeal, SealBreak};
use super::MirrorAttestation;

/// Domain separator for the seal root over an ordered attestation set.
pub const SEAL_ROOT_DOMAIN: &[u8] = b"HYPERMESH/S3.3/MIRROR-SEAL-ROOT/v1";

/// Prefix byte distinguishing a Merkle LEAF from an internal node, so no leaf
/// commitment can ever be reinterpreted as a subtree hash (second-preimage
/// separation — the classic flat-hash Merkle mistake).
pub(super) const MERKLE_LEAF_TAG: u8 = 0x00;

/// Prefix byte for an internal Merkle node.
pub(super) const MERKLE_NODE_TAG: u8 = 0x01;

/// Hash of a Merkle LEAF: the attestation's commitment under the leaf tag.
pub(super) fn leaf_hash(commitment: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[MERKLE_LEAF_TAG]);
    hasher.update(commitment);
    *hasher.finalize().as_bytes()
}

/// Hash of an internal Merkle node over its two children, in order.
pub(super) fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[MERKLE_NODE_TAG]);
    hasher.update(left);
    hasher.update(right);
    *hasher.finalize().as_bytes()
}

/// Merkle root over already-ordered, already-tagged leaves.
///
/// An ODD node at a level is PROMOTED unchanged to the next level — it is never
/// duplicated against itself (the Bitcoin CVE-2012-2459 shape, where a
/// duplicated tail makes two different leaf sets share a root). Promotion plus
/// the cardinality folded into [`fold_root`] fixes the tree shape exactly, so
/// no two distinct sets can produce the same seal root.
///
/// The empty set has root `[0u8; 32]`; its cardinality (0) is still folded in
/// by [`fold_root`], so an empty seal is a well-defined, distinct commitment.
pub(super) fn merkle_root_of(leaves: &[[u8; 32]]) -> [u8; 32] {
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i < level.len() {
            match level.get(i + 1) {
                Some(right) => next.push(node_hash(&level[i], right)),
                None => next.push(level[i]),
            }
            i += 2;
        }
        level = next;
    }
    level.first().copied().unwrap_or([0u8; 32])
}

/// Fold the cardinality and the domain separator over a Merkle root to produce
/// the SEAL root. Splitting this out is what lets a membership proof reconstruct
/// the sealed root from a leaf + path + `seal.count` alone.
pub(super) fn fold_root(count: u64, merkle_root: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(SEAL_ROOT_DOMAIN);
    hasher.update(&count.to_le_bytes());
    hasher.update(merkle_root);
    *hasher.finalize().as_bytes()
}

/// BLAKE3 **Merkle** root over an attestation set, in canonical matrix order.
///
/// Deterministic by construction: the input is sorted by `(matrix index,
/// mirror)` before the tree is built, so shuffling the slice cannot change the
/// result. The cardinality is folded over the tree root, so a set cannot be
/// re-partitioned into a different set with the same commitment.
///
/// # Why a tree and not a flat fold (F1)
///
/// The attestation pool is in-memory and deliberately not rebuilt from blocks —
/// attestations are third-party statements that arrive over the network, not
/// derived state. A flat root can only ever be opened by presenting the WHOLE
/// set, so after a restart (or after any attestation is replaced by a newer one
/// from the same mirror at the same cell) the on-chain commitment had no
/// retrievable witness: the seal was on-chain and unopenable.
///
/// A Merkle root has an identical on-chain footprint — still one 32-byte root
/// in [`MirrorSeal`] — but it can be opened *partially*: the party ASSERTING
/// membership supplies its own leaf and path
/// ([`membership_proof`] / [`verify_membership`]), and the verifier needs no
/// global state at all. That is the normal way a commitment is opened, and it
/// puts the burden of retention on the claimant rather than on every verifier.
/// Whole-set verification ([`verify_sealed_set`]) is unchanged and keeps every
/// tamper-evidence property it had.
pub fn seal_root(attestations: &[MirrorAttestation]) -> [u8; 32] {
    let leaves: Vec<[u8; 32]> = canonical_order(attestations)
        .iter()
        .map(|attestation| leaf_hash(&attestation.commitment()))
        .collect();
    fold_root(attestations.len() as u64, &merkle_root_of(&leaves))
}

/// One step up a Merkle path: the sibling hash and which side it sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerkleStep {
    /// The sibling subtree hash at this level.
    pub sibling: [u8; 32],
    /// `true` when the sibling is the RIGHT child (so the accumulator is the
    /// left one), `false` when it is the left child.
    pub sibling_on_right: bool,
}

/// A witness that one attestation is inside the set a [`MirrorSeal`] commits to.
///
/// This is the F1 answer to "the sealed root has no retrievable witness": the
/// claimant retains its own `O(log n)` path, and the verifier reconstructs the
/// sealed root from it — nobody has to hold the full set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembershipProof {
    /// Position of the leaf in the canonically-ordered set. Carried for
    /// diagnostics and for [`SealBreak`] positions; the path itself is what the
    /// verification folds.
    pub leaf_index: usize,
    /// Sibling hashes from the leaf's level up to the root.
    pub path: Vec<MerkleStep>,
}

/// Build a [`MembershipProof`] for `needle` against `attestations`.
///
/// Returns `None` when `needle` is not in the set (compared by commitment, so a
/// byte-identical re-signature is the same leaf and an altered one is not).
///
/// The set is needed HERE, once, by whoever holds it at seal time — the point
/// of the proof is that nobody needs it afterwards.
pub fn membership_proof(
    attestations: &[MirrorAttestation],
    needle: &MirrorAttestation,
) -> Option<MembershipProof> {
    let ordered = canonical_order(attestations);
    let target = needle.commitment();
    let leaf_index = ordered
        .iter()
        .position(|attestation| attestation.commitment() == target)?;

    let mut level: Vec<[u8; 32]> = ordered
        .iter()
        .map(|attestation| leaf_hash(&attestation.commitment()))
        .collect();
    let mut index = leaf_index;
    let mut path = Vec::new();

    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i < level.len() {
            match level.get(i + 1) {
                Some(right) => {
                    if index == i {
                        path.push(MerkleStep {
                            sibling: *right,
                            sibling_on_right: true,
                        });
                    } else if index == i + 1 {
                        path.push(MerkleStep {
                            sibling: level[i],
                            sibling_on_right: false,
                        });
                    }
                    next.push(node_hash(&level[i], right));
                }
                // Promoted odd node: no sibling, so no path step.
                None => next.push(level[i]),
            }
            i += 2;
        }
        index /= 2;
        level = next;
    }

    Some(MembershipProof { leaf_index, path })
}

/// Verify that `attestation` is a member of the set `seal` commits to, using
/// only `proof` — no access to the rest of the set.
///
/// The attestation must be for `asset_hash` and must pass the same structural
/// gate the whole-set path applies, so a membership proof can never launder an
/// attestation that [`verify_sealed_set`] would reject.
pub fn verify_membership(
    asset_hash: &[u8; 32],
    attestation: &MirrorAttestation,
    proof: &MembershipProof,
    seal: &MirrorSeal,
) -> Result<(), SealBreak> {
    if attestation.asset_hash != *asset_hash {
        return Err(SealBreak::WrongAsset {
            position: proof.leaf_index,
        });
    }
    if !attestation.is_structurally_valid() {
        return Err(SealBreak::NotStructurallyValid {
            position: proof.leaf_index,
        });
    }

    let mut accumulator = leaf_hash(&attestation.commitment());
    for step in &proof.path {
        accumulator = if step.sibling_on_right {
            node_hash(&accumulator, &step.sibling)
        } else {
            node_hash(&step.sibling, &accumulator)
        };
    }

    let recomputed = hex::encode(fold_root(seal.count, &accumulator));
    if recomputed != seal.root {
        return Err(SealBreak::RootMismatch {
            sealed: seal.root.clone(),
            recomputed,
        });
    }
    Ok(())
}
