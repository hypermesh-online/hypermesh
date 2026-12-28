// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Attestations waiting for a seal, within limits.

use hypermesh_lib::attestation::{MatrixIndex, MirrorAttestation};
use std::collections::{BTreeMap, HashMap};
use tracing::warn;

/// S3.4 — maximum live attestations held for ONE asset.
///
/// SECONDARY guard. One mirror at one cell has exactly one live attestation, so
/// this is a cap on distinct `(matrix cell, mirror)` attestors per asset. FALCON
/// keypairs are free to mint, so identity count is not a scarce resource; this
/// bounds one asset's *key space*, and
/// [`MAX_ATTESTATION_POOL_BYTES`] bounds the memory.
pub const MAX_ATTESTATIONS_PER_ASSET: usize = 256;

/// S3.4 — maximum live attestations held across all assets.
///
/// SECONDARY guard, backstopping the per-asset cap: without it, an attacker
/// holding N assets could still reach `N × MAX_ATTESTATIONS_PER_ASSET`. The wire
/// surface additionally refuses attestations for assets this container does not
/// hold, which is what keeps N itself bounded by real local state rather than by
/// attacker-chosen hashes.
pub const MAX_TOTAL_ATTESTATIONS: usize = 8192;

/// S3.4/F1 — total bytes of mirror-attestation material this container holds
/// off-spine. **This is the bound that binds.**
///
/// # Why a byte budget and not a count
///
/// The counts above cannot bound memory on their own, and the gap was not
/// theoretical. `MirrorAttestation::spine_point` was an unbounded
/// attacker-chosen `String`, held TWICE (the field, and again inside
/// `signature.proof_bytes`, which must equal the canonical bytes it appears in).
/// QA drove the shipped wire path — `encode → decode → accept_wire_attestation`,
/// one FALCON keypair, 256 attacker-chosen matrix cells per asset — with
/// `spine_point = "S".repeat(13_400)` (the largest that fits
/// `MAX_ATTESTATION_WIRE_BYTES`) and measured:
///
/// ```text
/// attestations accepted   : 8192 (cap 8192)
/// attacker uploaded       : 510.3 MiB
/// victim RSS before/after : 4568 KiB -> 250632 KiB   (+240.3 MiB)
/// resident per attestation: 30,758 bytes
/// attacker keypairs needed: 1
/// ```
///
/// 240 MiB is **6 % of R13's entire 4 GB minimum-spec RAM**, from one identity,
/// unreclaimable short of restart. The count cap was doing nothing about it.
///
/// # The number, against R13
///
/// Two changes bound this, and both are needed. `MAX_SPINE_POINT_BYTES` (256, in
/// `lib`'s audit gate) caps what one attestation can weigh; this budget caps
/// what all of them together can weigh, so no future field can quietly widen the
/// bound the way `spine_point` did.
///
/// With the field cap in force an attestation's charged footprint is
/// ~4.6 KiB at its absolute maximum and ~4.2 KiB for honest material (dominated
/// by FALCON-1024: a 1793-byte public key and a ~1280-byte signature — the
/// irreducible cost of an attestation being a signed third-party statement).
/// **32 MiB** is therefore ~7,300 honest attestations: the byte budget is
/// reached slightly BEFORE [`MAX_TOTAL_ATTESTATIONS`], which is what makes it
/// the operative bound rather than decoration.
///
/// Against R13 (1 Mb/s, 50 GB, 4 GB RAM, 2-core 1 GHz), 32 MiB is **0.8 %** of
/// RAM — half the received-chain store's 64 MiB, which is the right
/// ratio: that store caches other containers' titles, this pool holds live
/// third-party statements about assets we already hold. A minimum-spec node
/// keeps ~3.9 GB for the block store, the matrix, STOQ buffers and the asset
/// pipeline's streaming windows, so this pool cannot be the thing that OOMs it.
///
/// # This is a resource limit, not a proof term
///
/// It gates admission of network input into local memory. No `StateProof` reads
/// it and no authorization decision consults it; PoStake remains authorization,
/// never a magnitude.
pub const MAX_ATTESTATION_POOL_BYTES: usize = 32 * 1024 * 1024;

/// Per-attestation allocator and container bookkeeping charged on top of the
/// measured field lengths: the `BTreeMap` node, the map's own key/value slots,
/// and allocator size-class rounding on each of the attestation's several small
/// allocations.
pub(super) const ATTESTATION_BOOKKEEPING_BYTES: usize = 512;

/// S3.4/F1 — bytes an attestation is charged against
/// [`MAX_ATTESTATION_POOL_BYTES`].
///
/// Computed STRUCTURALLY, not by serializing: every variable-length part is
/// reachable directly, so the measurement is O(1) on a path that must stay
/// cheap enough to run BEFORE the FALCON verification (F3).
///
/// The accounting, and why each term is an upper bound on real memory:
///
/// * `size_of::<MirrorAttestation>()` — the inline struct, including the
///   `WireSignedProof`'s three `Vec` headers and its fixed 32-byte nonce.
/// * `mirror` charged **twice** — the field, and again as the `String` half of
///   the pool's `(MatrixIndex, String)` key, which is a clone.
/// * `spine_point` — the field itself.
/// * `proof_bytes` — the SECOND copy of `spine_point` (plus ~176 bytes of
///   canonical framing), which is why the field cap is what makes this small.
/// * `signature` + `signer_pubkey` — the FALCON-1024 material, at their exact
///   lengths.
///
/// Deliberately an OVER-estimate: against the QA reproduction it charges
/// ~30,905 bytes where RSS grew 30,758 per attestation. Under-counting is what
/// turns a byte budget back into the fiction the counts were.
pub fn attestation_footprint_bytes(attestation: &MirrorAttestation) -> usize {
    std::mem::size_of::<MirrorAttestation>()
        .saturating_add(attestation.mirror.len())
        // the pool's BTreeMap key holds a second copy of the mirror identity
        .saturating_add(attestation.mirror.len())
        .saturating_add(attestation.spine_point.len())
        .saturating_add(attestation.signature.proof_bytes.len())
        .saturating_add(attestation.signature.signature.len())
        .saturating_add(attestation.signature.signer_pubkey.len())
        .saturating_add(ATTESTATION_BOOKKEEPING_BYTES)
}

/// Why a verified attestation could not be recorded.
///
/// Distinct from a verification failure on purpose: the attestation is sound,
/// there is simply no room. Callers log it differently, and a mirror can retry.
///
/// Produced in exactly one place — [`MirrorAttestationPool::admission_check`] —
/// which both the early capacity probe (F3) and the authoritative insert call.
/// There is no second capacity rule to drift from this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolFull {
    /// This asset already holds [`MAX_ATTESTATIONS_PER_ASSET`] attestors.
    Asset {
        /// The per-asset cap.
        limit: usize,
    },
    /// The pool holds [`MAX_TOTAL_ATTESTATIONS`] attestations across all assets.
    Global {
        /// The global cap.
        limit: usize,
    },
    /// The byte budget [`MAX_ATTESTATION_POOL_BYTES`] — the memory bound.
    Bytes {
        /// Bytes already held (net of anything this admission would release).
        held: usize,
        /// Bytes this admission would add.
        incoming: usize,
        /// The budget.
        budget: usize,
    },
}

impl std::fmt::Display for PoolFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Asset { limit } => write!(
                f,
                "this asset already holds {limit} mirror attestations — refusing a new \
                 attestor (nothing already recorded is evicted)"
            ),
            Self::Global { limit } => write!(
                f,
                "the mirror attestation pool holds {limit} attestations — refusing a new \
                 attestor (nothing already recorded is evicted)"
            ),
            Self::Bytes {
                held,
                incoming,
                budget,
            } => write!(
                f,
                "the mirror attestation pool's byte budget is full: {held} held + \
                 {incoming} incoming exceeds {budget} — refusing (nothing already \
                 recorded is evicted)"
            ),
        }
    }
}

/// Off-spine accumulation of mirror attestations, organized by matrix position.
///
/// `asset_hash → BTreeMap<(matrix cell, mirror), attestation>`.
///
/// The inner map is a `BTreeMap` on purpose: iteration is already in canonical
/// `(cell, mirror)` order, so [`attestations_for`](Self::attestations_for)
/// hands the sealer a set whose order is a function of the MATRIX, never of
/// arrival. Dedupe falls out of the same key — one mirror at one cell has
/// exactly one live attestation, and re-attesting at a newer spine point
/// replaces it rather than inflating the set.
///
/// # Bounded, and why nothing is evicted (S3.4)
///
/// Once attestations arrive over the wire this map is fed by strangers, and an
/// unbounded map fed by strangers is a memory-exhaustion primitive. The bound
/// that binds is **[`MAX_ATTESTATION_POOL_BYTES`] (32 MiB)**, measured per
/// attestation by [`attestation_footprint_bytes`] and maintained incrementally
/// in `bytes_held`. [`MAX_ATTESTATIONS_PER_ASSET`] and
/// [`MAX_TOTAL_ATTESTATIONS`] remain as key-space guards, but neither is
/// load-bearing for memory: before F1 their product bounded nothing at all,
/// because one slot could be made 30 KiB wide (see
/// [`MAX_ATTESTATION_POOL_BYTES`] for the measured reproduction).
///
/// Worst-case footprint of this pool, stated plainly: **32 MiB of attestation
/// material**, plus `MAX_TOTAL_ATTESTATIONS / MAX_ATTESTATIONS_PER_ASSET` ×
/// (32-byte key + `BTreeMap` header) of outer-map overhead — a few KiB. Against
/// R13's 4 GB that is 0.8 % of RAM. At capacity a NEW attestor is REFUSED.
///
/// Eviction was rejected deliberately. An attestation is a mirror's evidence
/// that it held and validated an asset, and the owner's seal is what makes that
/// evidence durable. Any eviction policy — oldest-first, random, anything — is
/// a lever an attacker pulls by flooding: mint attestors until the honest
/// mirror's record is pushed out, then wait for the owner to seal a set that no
/// longer contains it. Refusing admission at capacity cannot delete evidence
/// that is already recorded; it can only delay a newcomer, and a REPLACEMENT
/// (same cell, same mirror, newer spine point) is never refused because it does
/// not grow the set.
///
/// The residual, stated rather than hidden: an attacker who wins the race can
/// occupy an asset's 256 slots and keep later honest mirrors out until an
/// operator releases them. That is a delay, not a deletion, and it is strictly
/// preferable to handing out a deletion primitive.
#[derive(Clone, Debug, Default)]
pub struct MirrorAttestationPool {
    by_asset: HashMap<[u8; 32], BTreeMap<(MatrixIndex, String), MirrorAttestation>>,
    /// Live attestation count across every asset, maintained on insert/removal
    /// so the global bound is O(1) rather than a walk of every asset.
    total: usize,
    /// Charged bytes across every held attestation, maintained incrementally so
    /// the byte budget is O(1) to test rather than a walk of the whole pool.
    ///
    /// INVARIANT: `bytes_held == by_asset.values().flatten().map(|(_, a)|
    /// attestation_footprint_bytes(a)).sum()`. Every mutation of `by_asset` goes
    /// through [`Self::try_insert`] or [`Self::clear_asset`], and both
    /// re-establish it; `debug_assert_accounting` checks it after each.
    bytes_held: usize,
}

impl MirrorAttestationPool {
    /// Empty pool.
    pub fn new() -> Self {
        Self::default()
    }

    /// F1/F3 — the ONE capacity rule, asked in one place.
    ///
    /// Called twice per accept, deliberately:
    ///
    /// 1. as an EARLY probe, under a read lock, before any FALCON-1024 work —
    ///    so a refusal at steady-state capacity costs O(1) map probes instead of
    ///    a signature verification (F3);
    /// 2. as the AUTHORITATIVE check inside [`Self::try_insert`], under the
    ///    write lock that actually admits the attestation.
    ///
    /// Both are required. The lock is not held between them, so the early probe
    /// is only an optimization and can never be the sole gate. Because they call
    /// THIS function with THIS attestation — not two transcriptions of the same
    /// rule — they cannot disagree about whether the pool is full or about which
    /// [`PoolFull`] refused. That is the divergence class S3.3's B1 finding was.
    ///
    /// # Replacements
    ///
    /// A replacement (same asset, same `(cell, mirror)`) is not growth of the
    /// SET, so neither count guard applies to it. It can still be growth in
    /// BYTES — a mirror re-attesting with a longer `spine_point` — so the byte
    /// budget is judged against the net change, releasing what the incumbent
    /// charged and charging what the newcomer weighs.
    pub fn admission_check(&self, attestation: &MirrorAttestation) -> Result<(), PoolFull> {
        let key = (attestation.matrix_index, attestation.mirror.clone());

        // Probe WITHOUT creating the asset's slot: a refused attestation must
        // not leave an empty set behind (which would itself be an unbounded-key
        // primitive keyed by an attacker-chosen asset hash).
        let existing = self.by_asset.get(&attestation.asset_hash);
        let incumbent = existing.and_then(|set| set.get(&key));

        if incumbent.is_none() {
            if existing.map_or(0, BTreeMap::len) >= MAX_ATTESTATIONS_PER_ASSET {
                return Err(PoolFull::Asset {
                    limit: MAX_ATTESTATIONS_PER_ASSET,
                });
            }
            if self.total >= MAX_TOTAL_ATTESTATIONS {
                return Err(PoolFull::Global {
                    limit: MAX_TOTAL_ATTESTATIONS,
                });
            }
        }

        let released = incumbent.map_or(0, attestation_footprint_bytes);
        let incoming = attestation_footprint_bytes(attestation);
        let held = self.bytes_held.saturating_sub(released);
        if held.saturating_add(incoming) > MAX_ATTESTATION_POOL_BYTES {
            return Err(PoolFull::Bytes {
                held,
                incoming,
                budget: MAX_ATTESTATION_POOL_BYTES,
            });
        }
        Ok(())
    }

    /// Record a VERIFIED attestation, replacing any prior attestation from the
    /// same mirror at the same matrix cell.
    ///
    /// Returns `Ok(displaced)` — the attestation this one replaced, if any — or
    /// [`PoolFull`] when the admission would exceed a bound, as judged by
    /// [`Self::admission_check`].
    ///
    /// The caller must have run [`verify_attestation`] first —
    /// [`NodeBlockchain::record_mirror_attestation`] is the gate that
    /// guarantees it.
    pub fn try_insert(
        &mut self,
        attestation: MirrorAttestation,
    ) -> Result<Option<MirrorAttestation>, PoolFull> {
        // The authoritative gate. Read-only, so a refusal leaves the pool
        // untouched and its accounting trivially intact.
        self.admission_check(&attestation)?;

        let key = (attestation.matrix_index, attestation.mirror.clone());
        let incoming = attestation_footprint_bytes(&attestation);
        let displaced = self
            .by_asset
            .entry(attestation.asset_hash)
            .or_default()
            .insert(key, attestation);

        let released = displaced.as_ref().map_or(0, attestation_footprint_bytes);
        if displaced.is_none() {
            self.total = self.total.saturating_add(1);
        }
        self.bytes_held = self
            .bytes_held
            .saturating_sub(released)
            .saturating_add(incoming);
        self.debug_assert_accounting();
        Ok(displaced)
    }

    /// Live attestations held across every asset.
    pub fn total(&self) -> usize {
        self.total
    }

    /// F1 — charged bytes across every held attestation, against
    /// [`MAX_ATTESTATION_POOL_BYTES`].
    pub fn bytes_held(&self) -> usize {
        self.bytes_held
    }

    /// Recompute `total` from the attestations actually held — the definition
    /// the incremental counter is a cache of.
    pub fn recomputed_total(&self) -> usize {
        self.by_asset
            .values()
            .map(BTreeMap::len)
            .fold(0usize, usize::saturating_add)
    }

    /// Recompute the byte accounting from the attestations actually held — the
    /// definition `bytes_held` is a cache OF.
    pub fn recomputed_bytes(&self) -> usize {
        self.by_asset
            .values()
            .flat_map(BTreeMap::values)
            .map(attestation_footprint_bytes)
            .fold(0usize, usize::saturating_add)
    }

    /// A6 — tie `total` and `bytes_held` to their definitions.
    ///
    /// Both are private fields maintained incrementally so the bounds are O(1);
    /// today only [`Self::try_insert`] and [`Self::clear_asset`] mutate
    /// `by_asset`, and both maintain them. Nothing in the type SAID so. This
    /// assertion says so: a future prune or expiry that touches `by_asset`
    /// directly aborts here in debug and test builds instead of silently
    /// desyncing [`MAX_TOTAL_ATTESTATIONS`] or
    /// [`MAX_ATTESTATION_POOL_BYTES`] — which, being bounds on
    /// attacker-supplied input, are bounds that must not be able to drift
    /// upward unobserved. Compiled out of release builds; the walk is O(n).
    #[inline]
    fn debug_assert_accounting(&self) {
        debug_assert_eq!(
            self.total,
            self.recomputed_total(),
            "MirrorAttestationPool.total desynced from the attestations held — a mutation \
             bypassed try_insert()/clear_asset()"
        );
        debug_assert_eq!(
            self.bytes_held,
            self.recomputed_bytes(),
            "MirrorAttestationPool.bytes_held desynced from the attestations held — a \
             mutation bypassed try_insert()/clear_asset()"
        );
    }

    /// Every attestation held for `asset_hash`, in canonical matrix order.
    pub fn attestations_for(&self, asset_hash: &[u8; 32]) -> Vec<MirrorAttestation> {
        self.by_asset
            .get(asset_hash)
            .map(|set| set.values().cloned().collect())
            .unwrap_or_default()
    }

    /// How many mirrors have attested to `asset_hash`.
    pub fn count_for(&self, asset_hash: &[u8; 32]) -> usize {
        self.by_asset.get(asset_hash).map_or(0, BTreeMap::len)
    }

    /// The attestation from `mirror` at `cell` for `asset_hash`, if held.
    pub fn attestation_by(
        &self,
        asset_hash: &[u8; 32],
        cell: MatrixIndex,
        mirror: &str,
    ) -> Option<&MirrorAttestation> {
        self.by_asset
            .get(asset_hash)
            .and_then(|set| set.get(&(cell, mirror.to_string())))
    }

    /// Number of distinct assets with at least one attestation.
    pub fn asset_count(&self) -> usize {
        self.by_asset.len()
    }

    /// Drop every attestation for `asset_hash` — the asset left this container.
    /// Returns how many were dropped.
    ///
    /// # The reclaim path, and why it is not eviction (F1)
    ///
    /// This is the explicit counterpart to refuse-at-capacity: pool space is
    /// released by a LOCAL decision about local state, never by an attacker's
    /// traffic. It is reached from
    /// [`NodeBlockchain::clear_mirror_attestations`] (an operator/host
    /// decision) and from
    /// [`NodeBlockchain::forget_received_asset_chain`], which is the one place
    /// where an asset genuinely stops being held: once the received chain is
    /// gone, `holds_asset` is false, so
    /// [`accept_wire_attestation`](NodeBlockchain::accept_wire_attestation)
    /// would refuse a NEW attestation for it — keeping the old ones would charge
    /// the budget for statements about an asset we no longer have.
    ///
    /// Nothing remote can trigger either caller, so this cannot become the
    /// deletion primitive an eviction policy would be.
    pub fn clear_asset(&mut self, asset_hash: &[u8; 32]) -> usize {
        let Some(set) = self.by_asset.remove(asset_hash) else {
            return 0;
        };
        let dropped = set.len();
        let released = set
            .values()
            .map(attestation_footprint_bytes)
            .fold(0usize, usize::saturating_add);
        self.total = self.total.saturating_sub(dropped);
        self.bytes_held = self.bytes_held.saturating_sub(released);
        self.debug_assert_accounting();
        dropped
    }
}

/// The ONE place a [`PoolFull`] becomes a logged refusal and an error string.
///
/// Both capacity sites — the F3 early probe and the authoritative
/// [`MirrorAttestationPool::try_insert`] — funnel through here, so a refusal
/// reads identically whichever one produced it and no capacity rejection path
/// can be added without a `warn!`. `warn` and not `debug`: `main.rs` caps the
/// default subscriber at INFO, and a refusal nobody sees is a refusal nobody can
/// diagnose.
pub(super) fn refuse_pool_full(attestation: &MirrorAttestation, full: &PoolFull) -> String {
    warn!(
        mirror = %attestation.mirror,
        cell = %attestation.matrix_index,
        asset = %&hex::encode(attestation.asset_hash)[..16],
        "S3.4: mirror attestation not recorded — {full}"
    );
    format!("mirror attestation not recorded: {full}")
}
