// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Sealing the attestations of an asset into its chain.

use hypermesh_lib::attestation::{
    build_seal, MembershipProof, MirrorAttestation, MirrorSeal, SealBreak,
};
use tracing::info;

use super::verify_attestation;
use crate::blockchain::block::{Block, BlockAssetEntry};
use crate::blockchain::chain::NodeBlockchain;

/// What an owner's seal produced.
#[derive(Clone, Debug)]
pub struct MirrorSealReceipt {
    /// The checkpoint block appended to the spine, carrying the seal inside the
    /// entry's `state_proof`.
    pub block: Block,
    /// The seal itself — BLAKE3 root, cardinality, sealing identity.
    pub seal: MirrorSeal,
    /// The exact attestation set the root commits to, in canonical matrix
    /// order. Whole-set verification
    /// ([`hypermesh_lib::attestation::verify_sealed_set`]) requires this set and
    /// is therefore a local-session capability; the durable way to open the seal
    /// is a per-attestation [`MembershipProof`] minted here — see
    /// [`membership_proof`](Self::membership_proof) (F1).
    pub attestations: Vec<MirrorAttestation>,
}

impl MirrorSealReceipt {
    /// Mint the witness a mirror keeps so it can prove — after any restart, and
    /// without anyone retaining the sealed set — that it was inside this seal.
    ///
    /// The seal root is a Merkle root, so the witness is one leaf plus an
    /// `O(log n)` path; the verifier folds it with
    /// [`verify_membership`](hypermesh_lib::attestation::verify_membership)
    /// against the on-chain [`MirrorSeal`] alone.
    ///
    /// Returns `None` if `attestation` is not in the sealed set.
    pub fn membership_proof(&self, attestation: &MirrorAttestation) -> Option<MembershipProof> {
        hypermesh_lib::attestation::membership_proof(&self.attestations, attestation)
    }
}

impl NodeBlockchain {
    /// Seal the accumulated mirror attestations for `asset_hash` into the
    /// spine as an owner checkpoint.
    ///
    /// Steps:
    /// 1. **Owner gate** — `sealed_by` must hold the distribution right in the
    ///    asset's head-entry `AuthorizationSet`.
    /// 2. **Self gate** — on a chain with a signer, `sealed_by` must be THIS
    ///    node's identity. You seal as yourself; otherwise the H3 envelope
    ///    (signed by us) would assert someone else's WHO and peers would
    ///    reject the block at `signer_binds_to_author`.
    /// 3. **Re-verify** every pooled attestation (the pool only holds verified
    ///    ones; re-verifying makes the sealed set self-evidently sound).
    /// 4. Compute the [`MirrorSeal`] over the set in canonical MATRIX order and
    ///    write it into the checkpoint entry's `state_proof`, from which
    ///    `proof_hash` — and therefore the block hash — commits to it.
    ///
    /// The checkpoint entry is an ordinary spine entry: `add_block` stamps its
    /// lineage as the asset's next `asset_seq`, so the title stays a
    /// single-parent, gap-free chain. Attestations are NOT drained — verifying
    /// a seal requires the set it committed to, and a later seal is a fresh
    /// cumulative snapshot.
    pub async fn seal_mirror_attestations(
        &self,
        asset_hash: &[u8; 32],
        sealed_by: &str,
    ) -> Result<MirrorSealReceipt, String> {
        let head = self.asset_head_entry(asset_hash).await.ok_or_else(|| {
            format!(
                "cannot seal mirror attestations: this container holds no entry for asset {}",
                &hex::encode(asset_hash)[..16]
            )
        })?;

        self.check_seal_authority(&head, sealed_by)?;

        let attestations = self.mirror_attestations(asset_hash).await;
        for (position, attestation) in attestations.iter().enumerate() {
            if !verify_attestation(attestation) {
                return Err(format!(
                    "cannot seal: pooled attestation {position} (mirror {}) no longer verifies",
                    attestation.mirror,
                ));
            }
        }

        let seal = build_seal(sealed_by, &attestations);
        let entry = build_seal_entry(&head, sealed_by, seal.clone());
        let block = self.add_block(vec![entry]).await?;

        info!(
            asset = %&hex::encode(asset_hash)[..16],
            count = seal.count,
            root = %hypermesh_lib::shorten(&seal.root, 16),
            block = block.index,
            "S3.3: sealed mirror attestations into the spine"
        );

        Ok(MirrorSealReceipt {
            block,
            seal,
            attestations,
        })
    }

    /// Verify a previously sealed set: does `attestations` still hash to the
    /// root the owner committed to?
    ///
    /// A stripped, added or altered attestation changes the recomputed root and
    /// is reported as [`SealBreak::RootMismatch`] (or `CountMismatch` for a
    /// cardinality change).
    pub fn verify_sealed_attestations(
        asset_hash: &[u8; 32],
        attestations: &[MirrorAttestation],
        seal: &MirrorSeal,
    ) -> Result<(), SealBreak> {
        hypermesh_lib::attestation::verify_sealed_set(asset_hash, attestations, seal)
    }

    /// The most recent seal on `asset_hash`'s spine, with the entry carrying
    /// it — the on-chain, hash-committed mirror history.
    pub async fn latest_mirror_seal(
        &self,
        asset_hash: &[u8; 32],
    ) -> Option<(BlockAssetEntry, MirrorSeal)> {
        self.asset_history_entries(asset_hash)
            .await
            .into_iter()
            .rev()
            .find_map(|entry| {
                entry
                    .state_proof
                    .mirror_seal
                    .clone()
                    .map(|seal| (entry, seal))
            })
    }

    /// The owner gate, plus the "seal as yourself" gate.
    ///
    /// **S3.5 TODO (explicit, not a silent allow-anyone):** every
    /// `AssetRegistration` constructor currently hardcodes
    /// `AuthorizationSet::default()` and `with_owner` has zero production
    /// callers, so a daemon-created asset is OWNERLESS today. That case is
    /// REJECTED here with a labelled error rather than defaulting to "anyone
    /// may seal" — S3.5 sets ownership at creation, after which this gate
    /// starts passing for real owners.
    pub(super) fn check_seal_authority(
        &self,
        head: &BlockAssetEntry,
        sealed_by: &str,
    ) -> Result<(), String> {
        if sealed_by.is_empty() {
            return Err("cannot seal: sealer identity is empty".to_string());
        }

        let authorization = &head.registration.authorization;
        if authorization.owners.is_empty() {
            return Err(
                "cannot seal mirror attestations: this asset has NO owner. Every \
                 AssetRegistration constructor still hardcodes AuthorizationSet::default() \
                 and `with_owner` has no production caller — setting ownership at creation \
                 is S3.5. Failing closed rather than letting anyone seal."
                    .to_string(),
            );
        }
        if !authorization.is_owner(sealed_by) {
            return Err(format!(
                "cannot seal mirror attestations: {sealed_by} does not hold the distribution \
                 right for this asset — only an OWNER may seal"
            ));
        }

        // Seal as yourself: our H3 envelope signs the checkpoint entry, and a
        // peer binds hex(BLAKE3(signer_pubkey)) to the entry's claimed author.
        if let Some(signer) = self.signer.as_ref() {
            let ours = blake3::hash(signer.public_key_bytes()).to_hex().to_string();
            if ours != sealed_by {
                return Err(format!(
                    "cannot seal mirror attestations as {sealed_by}: this node signs as {ours} \
                     — a seal must be signed by the owner who issues it"
                ));
            }
        }

        Ok(())
    }
}

/// Domain separator for the checkpoint's derived time-proof nonce (F2). A
/// nonce derived under this tag can never collide with one derived for any
/// other purpose, and never with the wall-clock nanos `TimeProof::new` uses.
pub(super) const SEAL_TIME_NONCE_DOMAIN: &[u8] = b"HYPERMESH/S3.3/SEAL-CHECKPOINT-TIME-NONCE/v1";

/// The checkpoint's own WHEN proof (F2).
///
/// # Why a derived nonce and not a fresh clock read
///
/// `build_seal_entry` used to clone the head's [`TimeProof`] verbatim, so the
/// checkpoint and the head carried an IDENTICAL nonce — two distinct spine
/// entries asserting the same replay-freshness token, which is precisely what a
/// nonce exists to prevent. The nonce is now derived from the SEAL ITSELF
/// (`asset_hash || root || count || sealed_by`), which makes it:
/// * **distinct** from the head's, and from any other seal's, and
/// * **reproducible** — anyone holding the same seal derives the same nonce, so
///   the seal path stays a pure function of its inputs (the S3.0/B2 determinism
///   seam). A `SystemTime::now()` here would have re-introduced exactly the
///   wall-clock read S3.0 removed.
///
/// # Why the timestamp is inherited, not invented
///
/// A timestamp is a claim about the world. The only wall clock we could consult
/// is the local one, and reading it is what the determinism seam forbids — so
/// we do NOT fabricate a fresh WHEN we cannot defend. The checkpoint carries
/// forward the asset's temporal anchor and states its real temporal position
/// through the spine: `add_block` stamps this entry as the asset's next
/// `asset_seq`, and S3.2 makes that sequence gap-free and single-parent. The
/// authoritative "this seal came after that entry" is the lineage, not a
/// self-reported clock — which is the same reason HyperMesh orders mirror
/// attestations by MATRIX INDEX rather than by time.
///
/// [`TimeProof`]: hypermesh_lib::proof::TimeProof
pub(super) fn seal_time_proof(
    head: &hypermesh_lib::proof::TimeProof,
    asset_hash: &[u8; 32],
    seal: &MirrorSeal,
) -> hypermesh_lib::proof::TimeProof {
    let mut hasher = blake3::Hasher::new();
    hasher.update(SEAL_TIME_NONCE_DOMAIN);
    hasher.update(asset_hash);
    hasher.update(seal.root.as_bytes());
    hasher.update(&seal.count.to_le_bytes());
    hasher.update(seal.sealed_by.as_bytes());
    let digest = hasher.finalize();
    let mut nonce_bytes = [0u8; 8];
    nonce_bytes.copy_from_slice(&digest.as_bytes()[..8]);
    // `TimeProof::is_structurally_valid` accepts any nonce; `max(1)` matches
    // `TimeProof::new`'s "never zero" convention so a derived nonce is never
    // mistaken for an unset one.
    let nonce = u64::from_le_bytes(nonce_bytes).max(1);

    hypermesh_lib::proof::TimeProof::new_at(
        head.network_time_offset,
        head.time_verification_timestamp,
        nonce,
    )
}

/// Build the checkpoint entry that carries `seal` into the spine.
///
/// Reuses the asset's HEAD entry as the template: same registration, same
/// storage pointer, same WHERE/WHAT proofs (a seal moves no data and does no new
/// work — its content correlation is unchanged). WHO is re-stamped to the
/// sealer, so the entry's claimed author is the identity that signs it, and
/// WHEN gets its own seal-derived nonce — see [`seal_time_proof`] (F2).
///
/// Lineage is deliberately left unset: `add_block`'s S3.2 stamper overwrites
/// caller-supplied lineage under the head reservation, and re-derives
/// `proof_hash` and the H3 signature after doing so.
pub(super) fn build_seal_entry(
    head: &BlockAssetEntry,
    sealed_by: &str,
    seal: MirrorSeal,
) -> BlockAssetEntry {
    let mut proof = head.state_proof.clone();
    proof.stake_proof.stake_holder_id = sealed_by.to_string();
    proof.time_proof = seal_time_proof(&head.state_proof.time_proof, &head.asset_hash, &seal);
    proof.mirror_seal = Some(seal);
    proof.prev_asset_entry = None;
    proof.asset_seq = 0;

    BlockAssetEntry::new_bound(
        head.asset_hash,
        &proof,
        head.storage_pointer.clone(),
        head.registration.clone(),
    )
}
