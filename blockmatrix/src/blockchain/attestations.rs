// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! S3.3 — mirror attestations: FALCON verification, off-spine accumulation,
//! and the owner's seal.
//!
//! # Where this sits
//!
//! S3.2 gave the asset a **linear title** — a single-parent spine extended only
//! by the holder of the distribution right (`prev_asset_entry` / `asset_seq`).
//! S3.3 adds the OTHER dimension: everyone who *holds* the asset is a MIRROR
//! (VISION §4 — access IS mirroring), and a mirror's "I hold and validated
//! this" statement is a [`MirrorAttestation`].
//!
//! Attestations accumulate **off the spine**, in [`MirrorAttestationPool`].
//! Recording one consumes NO `prev_asset_entry` / `asset_seq` slot and writes
//! no block, so N mirrors attesting concurrently can neither fork nor renumber
//! the title. They are keyed — and therefore ORDERED — by **matrix position**
//! (D1: *"seeds mirroring on torrent, and blocks hold an index in the
//! matrix"*), which is what removes any need for a trusted clock, a Lamport
//! counter, or a vector clock in the mirror dimension.
//!
//! # Why the pool lives on the chain
//!
//! Next to the S3.1 [`AssetChainIndex`](super::asset_index::AssetChainIndex),
//! and for the same reason: it is per-asset, in-memory, derived-not-authoritative
//! state that the write path consults. The seal needs the pool and the asset's
//! head in one atomic-enough step, and the ONLY object holding both is the
//! chain. Keeping it anywhere else would mean a second place that has to be
//! kept consistent with the spine.
//!
//! Unlike the index, the pool is NOT rebuilt from blocks: attestations are
//! third-party statements that arrive over the network, not derived from the
//! local block set. That is precisely why they must be SEALED to become
//! durable — an unsealed pool is live state (NGauge's "who is mirroring right
//! now"), a sealed root is the audit trail.
//!
//! # Verification is third-party by design
//!
//! [`verify_attestation`] follows `verify_grant`
//! (`assets/core/authz.rs`) exactly: structural bind → FALCON-1024 verify →
//! identity binding to the **named third party**. It deliberately does NOT do
//! what H3's `signer_binds_to_author` does (require signer == author): a
//! mirror is by definition someone OTHER than the asset's author, and binding
//! to the author is exactly the check that makes `signed_proof` unable to
//! carry this.

use hypermesh_lib::attestation::{MatrixIndex, MirrorAttestation};
use tracing::{info, warn};

use super::block::BlockAssetEntry;
use super::chain::NodeBlockchain;
use crate::matrix::coordinate::MatrixCoordinate;

mod pool;
mod seal;
use pool::refuse_pool_full;
pub use pool::{
    attestation_footprint_bytes, MirrorAttestationPool, PoolFull, MAX_ATTESTATIONS_PER_ASSET,
    MAX_ATTESTATION_POOL_BYTES, MAX_TOTAL_ATTESTATIONS,
};
pub use seal::MirrorSealReceipt;

/// Convert a BlockMatrix matrix coordinate into the `lib`-level ordering key.
///
/// Same `(i64, i64, i64)` lattice point; [`MatrixIndex`] additionally derives
/// `Ord`, which is what makes the sealed set deterministic.
pub fn matrix_index_of(coordinate: &MatrixCoordinate) -> MatrixIndex {
    MatrixIndex::new(coordinate.x, coordinate.y, coordinate.z)
}

/// FALCON-verify a [`MirrorAttestation`] and confirm it is bound to its
/// attesting mirror.
///
/// Returns `true` iff:
/// 1. [`MirrorAttestation::is_structurally_valid`] holds — the WHOLE audit
///    gate, by delegation (envelope covers this attestation's fields, the
///    signer binds to the claimed mirror, and every identity/spine/key field
///    the audit path requires is present), and
/// 2. the FALCON-1024 detached signature over `BLAKE3(proof_bytes || nonce)`
///    verifies against the embedded `signer_pubkey`.
///
/// # The accept gate is a SUPERSET of the audit gate, by construction (B1)
///
/// This function used to re-list the structural checks it cared about
/// (`proof_bytes_match` + `binds_to_signer`) instead of calling the audit gate.
/// That divergence was a denial-of-audit: `is_structurally_valid` ALSO requires
/// a non-empty `spine_point`, so an attestation with `spine_point: ""` — fully
/// FALCON-valid, correctly identity-bound — was ACCEPTED here, recorded, and
/// hash-committed into a `MirrorSeal`. The resulting seal was then permanently
/// unverifiable: [`verify_sealed_set`](hypermesh_lib::attestation::verify_sealed_set)
/// rejects the very set the owner sealed, forever, whether or not anything was
/// stripped. One cheap attestation destroyed the tamper-evidence of an
/// immutable on-chain root.
///
/// The fix is structural, NOT a special case for `spine_point`: the accept gate
/// now *calls* the audit gate, so there is exactly ONE list of structural
/// requirements. A field added to `is_structurally_valid` tomorrow is enforced
/// at accept time the same day, and the two gates cannot drift apart again.
/// `superset_property` in the tests below asserts the implication directly.
///
/// The identity binding is the `verify_grant` binding applied to a named third
/// party. A THIRD-PARTY signature — one from a key that is not the asset's
/// author or owner — passes here, which is the entire point: the attestor is
/// a different actor from the title holder.
pub fn verify_attestation(attestation: &MirrorAttestation) -> bool {
    // (1) The audit gate, in full, by delegation — never re-listed here.
    if !attestation.is_structurally_valid() {
        return false;
    }

    // (2) FALCON-1024 over BLAKE3(proof_bytes || nonce).
    let digest = attestation.signing_digest_bytes();
    <crate::identity::FalconIdentity as hypermesh_lib::NodeSigner>::verify_signature(
        &attestation.signature.signer_pubkey,
        &digest,
        &attestation.signature.signature,
    )
    .unwrap_or(false)
}

impl NodeBlockchain {
    /// Record a mirror's attestation for an asset — OFF-SPINE.
    ///
    /// Verifies the attestation with [`verify_attestation`] — which is the FULL
    /// audit gate ([`MirrorAttestation::is_structurally_valid`]) plus FALCON, so
    /// nothing that a later `verify_sealed_set` would reject can ever be
    /// recorded (B1) — then files it by `(matrix cell, mirror)`. This writes NO
    /// block and
    /// touches NO asset's `prev_asset_entry` / `asset_seq`: the title is
    /// unchanged, which is what lets any number of mirrors attest
    /// concurrently.
    ///
    /// The attestation's `spine_point` is NOT required to be the asset's
    /// current head — mirrors legitimately attest to the point they validated,
    /// and the head may have moved since. Staleness is visible (`spine_point` /
    /// `spine_seq` are both carried) and is a policy question for the sealer,
    /// not an accept gate here.
    ///
    /// # Order of judgement (F3): capacity BEFORE the signature
    ///
    /// At steady-state capacity every junk submission used to cost a full
    /// FALCON-1024 verification before the bound was consulted — a
    /// CPU-exhaustion primitive reachable from the wire. Capacity is now probed
    /// first, under a read lock, and the probe is not a second rule: it calls
    /// [`MirrorAttestationPool::admission_check`], the same function
    /// [`MirrorAttestationPool::try_insert`] calls authoritatively under the
    /// write lock. The lock is not held between them, so the probe is only an
    /// optimization — never the gate — and a REPLACEMENT passes it, because a
    /// replacement is not growth.
    pub async fn record_mirror_attestation(
        &self,
        attestation: MirrorAttestation,
    ) -> Result<(), String> {
        // (1) F3 — capacity, before any FALCON work.
        if let Err(full) = self
            .mirror_attestations
            .read()
            .await
            .admission_check(&attestation)
        {
            return Err(refuse_pool_full(&attestation, &full));
        }

        // (2) the one audit gate, plus FALCON-1024.
        if !verify_attestation(&attestation) {
            warn!(
                mirror = %attestation.mirror,
                cell = %attestation.matrix_index,
                "S3.3: rejected mirror attestation — structural validity (B1: the \
                 full audit gate) or FALCON signature failed"
            );
            return Err("mirror attestation rejected: it failed the audit gate \
                 (MirrorAttestation::is_structurally_valid — non-empty mirror, \
                 spine_point, pubkey and signature; envelope covers these fields; \
                 hex(BLAKE3(signer_pubkey)) == mirror) or its FALCON-1024 signature"
                .to_string());
        }

        // (3) S3.4: the pool is bounded, and THIS is the authoritative gate —
        // the probe at (1) ran without the write lock and can have gone stale.
        // Same rule, same function, so the two cannot name different bounds.
        let displaced = self
            .mirror_attestations
            .write()
            .await
            .try_insert(attestation.clone())
            .map_err(|full| refuse_pool_full(&attestation, &full))?;

        info!(
            mirror = %attestation.mirror,
            cell = %attestation.matrix_index,
            replaced = displaced.is_some(),
            "S3.3: recorded mirror attestation off-spine"
        );
        Ok(())
    }

    /// S3.4 — the accept path for an attestation that arrived OVER THE WIRE.
    ///
    /// One admission rule on top of
    /// [`record_mirror_attestation`](Self::record_mirror_attestation), and NOT a
    /// second list of verification checks: **we only cache statements about
    /// assets this container holds** — on its own spine, or as a received
    /// asset-chain adopted by
    /// [`accept_asset_chain`](Self::accept_asset_chain).
    ///
    /// The pool is keyed by a 32-byte asset hash that a remote sender chooses
    /// freely. Without this rule the key space belongs to the sender, and the
    /// global pool bound becomes a lever rather than a protection: fill it with
    /// statements about assets nobody has, and honest attestations for real
    /// assets get refused. Tying the key space to assets we actually hold makes
    /// the bound a function of local state.
    ///
    /// It is also the cheap gate: an unknown asset is refused by a map probe,
    /// before any FALCON-1024 verification is attempted.
    ///
    /// Everything else — envelope structure, identity binding, the signature
    /// itself, the pool bound — is [`verify_attestation`] and the pool, reached
    /// by delegation. Nothing is restated here.
    pub async fn accept_wire_attestation(
        &self,
        attestation: MirrorAttestation,
    ) -> Result<(), String> {
        if !self.holds_asset(&attestation.asset_hash).await {
            return Err(format!(
                "mirror attestation not cached: this container holds no asset {} \
                 (neither on its block chain nor as an adopted received chain)",
                &hex::encode(attestation.asset_hash)[..16],
            ));
        }
        // Peers choose which received chains we hold, so statements about those
        // may fill only half the pool. The rest is for assets of our own.
        if !self.has_ever_seen_asset(&attestation.asset_hash).await {
            let pool = self.mirror_attestations.read().await;
            let full = pool.total() >= MAX_TOTAL_ATTESTATIONS / 2
                || pool.bytes_held() >= MAX_ATTESTATION_POOL_BYTES / 2;
            if full {
                return Err("mirror attestation not cached: no room left for \
                            assets received from peers"
                    .to_string());
            }
        }
        self.record_mirror_attestation(attestation).await
    }

    /// Every attestation accumulated for `asset_hash`, in canonical matrix
    /// order (the order [`seal_root`](hypermesh_lib::attestation::seal_root)
    /// folds).
    pub async fn mirror_attestations(&self, asset_hash: &[u8; 32]) -> Vec<MirrorAttestation> {
        self.mirror_attestations
            .read()
            .await
            .attestations_for(asset_hash)
    }

    /// How many mirrors have attested to `asset_hash`.
    pub async fn mirror_attestation_count(&self, asset_hash: &[u8; 32]) -> usize {
        self.mirror_attestations.read().await.count_for(asset_hash)
    }

    /// S3.4 — live attestations held across every asset. This is the quantity
    /// [`MAX_TOTAL_ATTESTATIONS`] bounds.
    pub async fn mirror_attestation_total(&self) -> usize {
        self.mirror_attestations.read().await.total()
    }

    /// S3.4/F1 — charged bytes of mirror-attestation material held off-spine,
    /// against [`MAX_ATTESTATION_POOL_BYTES`]. This is the quantity that binds.
    pub async fn mirror_attestation_bytes(&self) -> usize {
        self.mirror_attestations.read().await.bytes_held()
    }

    /// S3.4/F1 — release every pooled attestation for `asset_hash`; returns how
    /// many were dropped.
    ///
    /// The explicit counterpart to refuse-at-capacity, and the reason
    /// [`MirrorAttestationPool::clear_asset`] is reachable at all: pool space is
    /// reclaimed by a LOCAL decision, never by an attacker's traffic. Nothing on
    /// the wire path calls this.
    ///
    /// # Why NOT at seal time
    ///
    /// Draining the pool when the owner seals would also reclaim, and the seal
    /// is durable on-chain — but it would silently change what a seal MEANS. A
    /// seal is a cumulative snapshot of an asset's whole mirror set
    /// ([`seal_mirror_attestations`](Self::seal_mirror_attestations)); drain it
    /// and every later seal commits only to mirrors that arrived since the last
    /// one, so a verifier reading the newest seal sees a shrinking mirror set
    /// and an honest mirror sealed once disappears from the record thereafter.
    /// Changing the semantics of an on-chain, hash-committed root is not
    /// something a memory bound gets to do. The byte budget is what makes the
    /// pool bounded; this is the release valve.
    pub async fn clear_mirror_attestations(&self, asset_hash: &[u8; 32]) -> usize {
        self.mirror_attestations
            .write()
            .await
            .clear_asset(asset_hash)
    }

    /// The asset's current head ENTRY (not just its locator).
    async fn asset_head_entry(&self, asset_hash: &[u8; 32]) -> Option<BlockAssetEntry> {
        let locator = self.asset_head(asset_hash).await?;
        self.entry_at(&locator).await
    }
}
