// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use pqcrypto_falcon::falcon1024;
use pqcrypto_traits::sign::{DetachedSignature, PublicKey};

/// Mint a real FALCON-signed attestation whose mirror identity binds to the
/// signing key — the way an actual mirror would produce one.
fn attest(
    asset_hash: [u8; 32],
    matrix_index: MatrixIndex,
    spine_point: &str,
    spine_seq: u64,
    nonce_seed: u8,
) -> MirrorAttestation {
    let (pk, sk) = falcon1024::keypair();
    let mirror = blake3::hash(pk.as_bytes()).to_hex().to_string();
    let proof_bytes = MirrorAttestation::canonical_bytes(
        &asset_hash,
        matrix_index,
        &mirror,
        spine_point,
        spine_seq,
    );
    let mut nonce = [0u8; 32];
    nonce[0] = nonce_seed;
    let digest = MirrorAttestation::signing_digest(&proof_bytes, &nonce);
    let sig = falcon1024::detached_sign(&digest, &sk);
    MirrorAttestation {
        asset_hash,
        matrix_index,
        mirror,
        spine_point: spine_point.to_string(),
        spine_seq,
        signature: WireSignedProof {
            proof_bytes,
            signature: sig.as_bytes().to_vec(),
            signer_pubkey: pk.as_bytes().to_vec(),
            nonce,
        },
    }
}

/// The FALCON half — lives in BlockMatrix in production; exercised here so
/// the recipe is proven to round-trip at the type's own layer.
fn falcon_ok(attestation: &MirrorAttestation) -> bool {
    let Ok(pk) = falcon1024::PublicKey::from_bytes(&attestation.signature.signer_pubkey) else {
        return false;
    };
    let Ok(sig) = falcon1024::DetachedSignature::from_bytes(&attestation.signature.signature)
    else {
        return false;
    };
    let digest = attestation.signing_digest_bytes();
    falcon1024::verify_detached_signature(&sig, &digest, &pk).is_ok()
}

fn set_of(n: u8, asset: [u8; 32]) -> Vec<MirrorAttestation> {
    (0..n)
        .map(|i| {
            attest(
                asset,
                MatrixIndex::new(i as i64, (n - i) as i64, 3),
                "spine-point-abc",
                7,
                i,
            )
        })
        .collect()
}

#[test]
fn attestation_roundtrips_and_binds() {
    let a = attest([9u8; 32], MatrixIndex::new(1, 2, 3), "head-id", 4, 1);
    assert!(a.proof_bytes_match());
    assert!(a.binds_to_signer());
    assert!(falcon_ok(&a));
    assert!(a.is_structurally_valid());
}

#[test]
fn tampered_matrix_index_rejected() {
    let mut a = attest([9u8; 32], MatrixIndex::new(1, 2, 3), "head-id", 4, 1);
    a.matrix_index = MatrixIndex::new(1, 2, 4);
    assert!(
        !a.proof_bytes_match(),
        "tampered cell breaks structural binding"
    );
    assert!(!a.is_structurally_valid());
}

#[test]
fn tampered_spine_point_rejected() {
    let mut a = attest([9u8; 32], MatrixIndex::new(1, 2, 3), "head-id", 4, 1);
    a.spine_point = "other-head".to_string();
    assert!(!a.is_structurally_valid());
}

#[test]
fn identity_binding_mismatch_rejected() {
    let mut a = attest([9u8; 32], MatrixIndex::new(1, 2, 3), "head-id", 4, 1);
    // Re-sign under a stranger's identity string: canonical bytes are
    // consistent, but the signer no longer derives the claimed mirror.
    let (pk, sk) = falcon1024::keypair();
    a.mirror = "0".repeat(64);
    a.signature.proof_bytes = a.my_canonical_bytes();
    let digest = MirrorAttestation::signing_digest(&a.signature.proof_bytes, &a.signature.nonce);
    a.signature.signature = falcon1024::detached_sign(&digest, &sk).as_bytes().to_vec();
    a.signature.signer_pubkey = pk.as_bytes().to_vec();
    assert!(a.proof_bytes_match(), "structural bind still holds");
    assert!(falcon_ok(&a), "FALCON still verifies");
    assert!(!a.binds_to_signer(), "identity binding must fail");
    assert!(!a.is_structurally_valid());
}

/// S3.4/F1 — the `spine_point` cap, at the ONE gate.
///
/// The attack is a 13,400-byte `spine_point` (the largest that fits the
/// 64 KiB wire cap), signed by the attacker itself so the envelope is
/// perfectly valid. What refuses it is the SIZE, not the crypto.
#[test]
fn spine_point_is_length_capped_at_the_audit_gate() {
    let asset = [0x5Au8; 32];
    let cell = MatrixIndex::new(1, 2, 3);

    // The only length any producer emits: hex of a BLAKE3 digest.
    let honest = attest(asset, cell, &"ab".repeat(32), 4, 1);
    assert_eq!(honest.spine_point.len(), 64);
    assert!(
        honest.is_structurally_valid(),
        "an honest lineage_id must pass"
    );

    // Exactly at the cap: accepted. One byte over: refused.
    let at_cap = attest(asset, cell, &"c".repeat(MAX_SPINE_POINT_BYTES), 4, 2);
    assert!(at_cap.is_structurally_valid(), "the cap is inclusive");
    let over = attest(asset, cell, &"c".repeat(MAX_SPINE_POINT_BYTES + 1), 4, 3);
    assert!(
        !over.is_structurally_valid(),
        "one byte over must be refused"
    );
    assert!(
        over.proof_bytes_match() && over.binds_to_signer() && falcon_ok(&over),
        "the refusal is by SIZE — the envelope and identity binding are sound"
    );

    // The measured attack.
    let attack = attest(asset, cell, &"S".repeat(13_400), 4, 4);
    assert!(!attack.is_structurally_valid());

    // And because the gate is one gate, the seal paths refuse it too — an
    // oversized attestation cannot be laundered through a membership proof.
    let seal = build_seal("owner-1", std::slice::from_ref(&attack));
    assert!(matches!(
        verify_sealed_set(&asset, std::slice::from_ref(&attack), &seal),
        Err(SealBreak::NotStructurallyValid { .. })
    ));
    let proof = membership_proof(std::slice::from_ref(&attack), &attack)
        .expect("test: leaf exists regardless of size");
    assert!(matches!(
        verify_membership(&asset, &attack, &proof, &seal),
        Err(SealBreak::NotStructurallyValid { .. })
    ));
}

#[test]
fn seal_root_is_order_independent() {
    let asset = [3u8; 32];
    let mut set = set_of(6, asset);
    let root = seal_root(&set);
    set.reverse();
    assert_eq!(root, seal_root(&set), "reversal must not change the root");
    set.swap(0, 3);
    set.swap(1, 5);
    assert_eq!(root, seal_root(&set), "shuffle must not change the root");
}

#[test]
fn seal_detects_strip_and_add() {
    let asset = [3u8; 32];
    let set = set_of(5, asset);
    let seal = build_seal("owner-1", &set);
    assert!(verify_sealed_set(&asset, &set, &seal).is_ok());

    let mut stripped = set.clone();
    stripped.pop();
    assert!(matches!(
        verify_sealed_set(&asset, &stripped, &seal),
        Err(SealBreak::CountMismatch { .. })
    ));

    let mut added = set.clone();
    added.push(attest(
        asset,
        MatrixIndex::new(99, 99, 99),
        "spine-point-abc",
        7,
        99,
    ));
    assert!(matches!(
        verify_sealed_set(&asset, &added, &seal),
        Err(SealBreak::CountMismatch { .. })
    ));

    // Same cardinality, different member: root must catch it.
    let mut swapped = set.clone();
    swapped[2] = attest(asset, MatrixIndex::new(2, 3, 3), "spine-point-abc", 7, 42);
    assert!(matches!(
        verify_sealed_set(&asset, &swapped, &seal),
        Err(SealBreak::RootMismatch { .. })
    ));
}

#[test]
fn seal_rejects_duplicate_attestor_and_wrong_asset() {
    let asset = [3u8; 32];
    let mut set = set_of(3, asset);
    let clone = set[0].clone();
    set.push(clone);
    let seal = build_seal("owner-1", &set);
    assert!(matches!(
        verify_sealed_set(&asset, &set, &seal),
        Err(SealBreak::DuplicateAttestor { .. })
    ));

    let other = set_of(2, [4u8; 32]);
    let other_seal = build_seal("owner-1", &other);
    assert!(matches!(
        verify_sealed_set(&asset, &other, &other_seal),
        Err(SealBreak::WrongAsset { .. })
    ));
}

#[test]
fn membership_holds_only_against_intact_set() {
    let asset = [3u8; 32];
    let set = set_of(4, asset);
    let seal = build_seal("owner-1", &set);
    let member = set[1].clone();
    assert_eq!(sealed_set_contains(&asset, &set, &seal, &member), Ok(true));

    let stranger = attest(
        asset,
        MatrixIndex::new(-5, -5, -5),
        "spine-point-abc",
        7,
        77,
    );
    assert_eq!(
        sealed_set_contains(&asset, &set, &seal, &stranger),
        Ok(false)
    );

    let mut altered = set.clone();
    altered[0].signature.nonce[31] ^= 1;
    assert!(sealed_set_contains(&asset, &altered, &seal, &member).is_err());
}

#[test]
fn canonical_order_is_matrix_lexicographic() {
    let asset = [1u8; 32];
    let a = attest(asset, MatrixIndex::new(0, 5, 0), "p", 0, 1);
    let b = attest(asset, MatrixIndex::new(0, 1, 9), "p", 0, 2);
    let c = attest(asset, MatrixIndex::new(-1, 9, 9), "p", 0, 3);
    let set = vec![a.clone(), b.clone(), c.clone()];
    let ordered: Vec<MatrixIndex> = canonical_order(&set)
        .iter()
        .map(|x| x.matrix_index)
        .collect();
    assert_eq!(
        ordered,
        vec![
            MatrixIndex::new(-1, 9, 9),
            MatrixIndex::new(0, 1, 9),
            MatrixIndex::new(0, 5, 0)
        ]
    );
}

#[test]
fn membership_proof_opens_the_root_without_the_set() {
    // F1: the witness travels with the claimant. Every arity from 1..=9
    // covers both balanced levels and PROMOTED odd nodes.
    for n in 1..=9u8 {
        let asset = [n; 32];
        let set = set_of(n, asset);
        let seal = build_seal("owner-1", &set);
        for member in &set {
            let proof = membership_proof(&set, member).expect("test: member has a witness");
            assert_eq!(
                verify_membership(&asset, member, &proof, &seal),
                Ok(()),
                "n={n}: a member must open the seal with its own witness"
            );
        }
        let stranger = attest(asset, MatrixIndex::new(-77, -77, -77), "sp", 1, 200);
        assert!(membership_proof(&set, &stranger).is_none());
        let borrowed = membership_proof(&set, &set[0]).expect("test: witness");
        assert!(
            verify_membership(&asset, &stranger, &borrowed, &seal).is_err(),
            "a non-member cannot ride someone else's path"
        );
    }
}

#[test]
fn membership_proof_is_bound_to_count_and_asset() {
    let asset = [8u8; 32];
    let set = set_of(5, asset);
    let seal = build_seal("owner-1", &set);
    let proof = membership_proof(&set, &set[3]).expect("test: witness");

    // Truncating the claimed cardinality breaks the fold.
    let mut lied = seal.clone();
    lied.count -= 1;
    assert!(matches!(
        verify_membership(&asset, &set[3], &proof, &lied),
        Err(SealBreak::RootMismatch { .. })
    ));

    // Wrong asset, and structurally invalid members, are refused.
    assert!(matches!(
        verify_membership(&[7u8; 32], &set[3], &proof, &seal),
        Err(SealBreak::WrongAsset { .. })
    ));
    let mut hollow = set[3].clone();
    hollow.spine_point = String::new();
    assert!(matches!(
        verify_membership(&asset, &hollow, &proof, &seal),
        Err(SealBreak::NotStructurallyValid { .. })
    ));
}

#[test]
fn merkle_root_is_still_order_independent_and_distinct_per_set() {
    let asset = [2u8; 32];
    let mut set = set_of(7, asset);
    let root = seal_root(&set);
    set.swap(0, 6);
    set.swap(2, 4);
    assert_eq!(
        root,
        seal_root(&set),
        "shuffle cannot change the Merkle root"
    );
    // Distinct cardinalities never collide, even on promoted-odd shapes.
    let roots: std::collections::HashSet<[u8; 32]> =
        (0..8u8).map(|n| seal_root(&set_of(n, asset))).collect();
    assert_eq!(roots.len(), 8, "each cardinality must have its own root");
}

#[test]
fn domain_separation_blocks_cross_type_replay() {
    // A grant's canonical bytes can never equal an attestation's: the
    // attestation stream begins with its own length-prefixed domain tag.
    let a = MirrorAttestation::canonical_bytes(&[0u8; 32], MatrixIndex::origin(), "m", "s", 0);
    let g = crate::authz::Grant::canonical_bytes("m", "s", crate::authz::GrantScope::Read, None);
    assert_ne!(a, g);
    assert!(a.starts_with(&(ATTESTATION_DOMAIN.len() as u32).to_le_bytes()));
}
