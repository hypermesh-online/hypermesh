// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Canonical Proof of State types (single source of truth).
//!
//! These types define the four-proof Proof of State system used across all
//! HyperMesh crates. Rather than using Proof of Work and Proof of Stake for
//! energy-intensive leader elections or financial staking cartels, HyperMesh
//! implements a Four-Dimensional Real-World Asset (RWA) State Verification model:
//!
//! CANONICAL MODEL (asset-pos-model-canonical):
//! - **PoStake = WHO / TITLE & ENTITLEMENT** — Who holds the legitimate "stake"
//!   in the resource, data, or CAESAR value-packet/goods (`stake_holder` +
//!   `stake_holder_id`). Enforces cryptographic ownership and authorization grants,
//!   with **no** financial coin-staking magnitude or cartel lockup.
//! - **PoWork = WHAT / PROCESS & ARTIFACT INTEGRITY** — Cryptographic non-repudiation
//!   for the work performed ("sign it and hash it to verify that it is what we claim
//!   it is"). `work_hash: [u8; 32]` is the BLAKE3 digest of the execution context,
//!   NOT an arbitrary hashcash puzzle or compute-capacity number.
//! - **PoSpace = WHERE / RESIDENCY & CUSTODIAL LINEAGE** — Location and historical
//!   custody trail. Captures storage path, hardware profile, and 3D Block-MATRIX
//!   coordinates `(x, y, z)`, tracking where the asset lives and where it has been.
//! - **PoTime = WHEN / TEMPORAL ANCHOR** — Monotonic sequence anchoring, freshness TTL,
//!   and replay protection.
//! - Capacity is a *descriptive* asset attribute (`authz::CapacityProfile`),
//!   never an admission gate.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

use crate::types::ProofType;

mod elements;
mod signed;
pub use elements::{SpaceProof, StakeProof, TimeProof, WorkProof};
pub use signed::{ExchangeRecord, ExecutionReceipt, OperationCommitment, WireSignedProof};

// ---------------------------------------------------------------------------
// StateProof — the single canonical composite of all four proofs
// ---------------------------------------------------------------------------

/// Complete Proof of State: WHERE + WHO + WHAT/HOW + WHEN.
///
/// Every asset and block in HyperMesh requires all four proofs. This is **the**
/// canonical composite type; there is no second composite anywhere in the
/// workspace. TrustChain re-exports it and attaches generation / crypto logic
/// via the `StateProofOps` extension trait; STOQ and BlockMatrix consume this
/// shape directly without a TrustChain dependency.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateProof {
    /// WHO — ownership / authorization proof (identity binding, no magnitude).
    pub stake_proof: StakeProof,
    /// WHEN — temporal ordering proof.
    pub time_proof: TimeProof,
    /// WHERE — storage location proof.
    pub space_proof: SpaceProof,
    /// WHAT/HOW — hash of work done.
    pub work_proof: WorkProof,

    /// S3.2 — ASSET LINEAGE: identity of the prior entry for the SAME asset,
    /// or `None` when this is the asset's own genesis (the first time the asset
    /// appears on this chain).
    ///
    /// The value is the lowercase hex of the predecessor entry's `proof_hash`
    /// (`BLAKE3(serialize(predecessor state_proof))`). Two properties make that
    /// the right identity:
    ///
    /// 1. **It is already hash-committed.** `Block::calculate_hash` folds
    ///    `(asset_hash || proof_hash)` for every entry, so naming a predecessor
    ///    by its `proof_hash` names something the predecessor's block hash
    ///    already covers — a lineage pointer cannot reference a phantom entry
    ///    without breaking that block's hash.
    /// 2. **It addresses an ENTRY, not a block.** One block legitimately
    ///    carries entries for many assets (`register_asset_records` batches the
    ///    whole hardware assessment into one block) and may carry more than one
    ///    entry for the same asset. A block hash would be ambiguous at exactly
    ///    the granularity the asset chain needs.
    ///
    /// Because this field lives INSIDE the proof, it is covered by
    /// `proof_hash = BLAKE3(serialize(state_proof))` — which makes each entry's
    /// identity depend on its predecessor's, i.e. a genuine per-asset hash
    /// chain — and it is FALCON-signed by H3's `signed_proof` envelope. It
    /// therefore inherits authentication and hash-commitment without adding a
    /// single field to `Block` or `BlockAssetEntry`.
    ///
    /// `#[serde(default)]` keeps the JSON wire path tolerant; the persisted
    /// on-disk format is bincode (positional), so this IS a format change for
    /// already-persisted chains — see the S3.2 notes.
    #[serde(default)]
    pub prev_asset_entry: Option<String>,

    /// S3.2 — per-asset sequence number. `0` for the asset's genesis entry,
    /// incremented by exactly one for every subsequent entry of that asset.
    ///
    /// Redundant with the prev-pointer walk by design: it makes a truncated or
    /// re-rooted lineage detectable in O(1) at accept time rather than only by
    /// walking the whole history.
    #[serde(default)]
    pub asset_seq: u64,

    /// S3.3 — MIRROR SEAL: the owner's checkpoint over the mirror attestations
    /// accumulated OFF-spine for this asset, or `None` on an ordinary entry.
    ///
    /// Mirror "share" attestations ([`MirrorAttestation`](crate::attestation::MirrorAttestation))
    /// are matrix-indexed and accumulate off the spine, so N mirrors cannot
    /// fork or renumber the single-parent title. Periodically the OWNER (holder
    /// of the distribution right) seals the accumulated set into the spine by
    /// writing a [`MirrorSeal`] here — a BLAKE3 root over the set in canonical
    /// matrix order, plus its cardinality and the sealing identity.
    ///
    /// Carried inside the proof body for exactly the reason S3.2's lineage is:
    /// `proof_hash = BLAKE3(serialize(state_proof))` and
    /// `Block::calculate_hash` folds `(asset_hash || proof_hash)`, so the seal
    /// is hash-committed transitively AND covered by H3's FALCON envelope —
    /// with zero `Block` / `BlockAssetEntry` field change and no multi-parent
    /// merge. An attestation stripped from or added to the set after sealing
    /// changes the recomputed root and is detectable
    /// ([`verify_sealed_set`](crate::attestation::verify_sealed_set)).
    #[serde(default)]
    pub mirror_seal: Option<crate::attestation::MirrorSeal>,
}

impl StateProof {
    /// Create a new composite proof from its four components.
    ///
    /// Asset lineage starts at the asset's genesis (`prev = None, seq = 0`);
    /// the chain's write chokepoint stamps the real lineage when the entry is
    /// appended. This keeps genesis construction a pure, deterministic function
    /// of its inputs (S3.0/B2).
    pub fn new(
        stake_proof: StakeProof,
        time_proof: TimeProof,
        space_proof: SpaceProof,
        work_proof: WorkProof,
    ) -> Self {
        Self {
            stake_proof,
            time_proof,
            space_proof,
            work_proof,
            prev_asset_entry: None,
            asset_seq: 0,
            // S3.3: a fresh proof carries no mirror seal; the owner's seal path
            // writes one onto a dedicated checkpoint entry.
            mirror_seal: None,
        }
    }

    /// S3.2: does this proof claim to be the asset's FIRST entry?
    pub fn is_asset_genesis(&self) -> bool {
        self.prev_asset_entry.is_none() && self.asset_seq == 0
    }

    /// All four proof types present in this system.
    pub fn proof_types() -> &'static [ProofType] {
        &[
            ProofType::Space,
            ProofType::Stake,
            ProofType::Work,
            ProofType::Time,
        ]
    }

    /// List of proof types present (always all four for a valid `StateProof`).
    pub fn present_proofs(&self) -> Vec<ProofType> {
        Self::proof_types().to_vec()
    }

    /// Structural validity of all four proofs (binary pass/fail).
    pub fn is_structurally_valid(&self) -> bool {
        self.space_proof.is_structurally_valid()
            && self.stake_proof.is_structurally_valid()
            && self.work_proof.is_structurally_valid()
            && self.time_proof.is_structurally_valid()
    }

    /// Binary structural validation. Alias of [`Self::is_structurally_valid`]
    /// retained as the canonical spelling used across the workspace.
    pub fn validate(&self) -> bool {
        self.is_structurally_valid()
    }

    /// Validate against network requirements.
    ///
    /// CANONICAL MODEL: proofs answer WHO (authorization) / WHAT (work hash) /
    /// WHERE (location) / WHEN (time), never a magnitude. There is NO minimum
    /// stake / storage / compute gate — the only quantitative bound is the
    /// temporal freshness of the WHEN proof.
    pub fn validate_with_requirements(&self, requirements: &StateRequirements) -> bool {
        // WHO must be authorized (identity bound). No amount check.
        if self.stake_proof.stake_holder_id.is_empty() {
            return false;
        }
        // WHEN: proof must be temporally fresh (a time bound, not a magnitude).
        if self.time_proof.network_time_offset > requirements.max_time_offset {
            return false;
        }
        self.validate()
    }

    /// Serialize for network transmission.
    pub fn to_bytes(&self) -> Result<Vec<u8>, crate::error::HypermeshError> {
        bincode::serialize(self).map_err(|e| {
            crate::error::HypermeshError::StateProof(format!("Failed to serialize StateProof: {e}"))
        })
    }

    /// Deserialize from network transmission.
    pub fn from_bytes(data: &[u8]) -> Result<Self, crate::error::HypermeshError> {
        bincode::deserialize(data).map_err(|e| {
            crate::error::HypermeshError::StateProof(format!(
                "Failed to deserialize StateProof: {e}"
            ))
        })
    }

    /// BLAKE3 hash of the canonical serialization.
    pub fn hash(&self) -> Result<[u8; 32], crate::error::HypermeshError> {
        let bytes = self.to_bytes()?;
        Ok(*blake3::hash(&bytes).as_bytes())
    }

    /// Build a structurally valid proof for tests.
    ///
    /// Only compiled for test builds or when the `test-utils` feature is on, so
    /// test proofs cannot reach a production binary.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn new_for_testing() -> Self {
        let mut space = SpaceProof::new(
            "test_node_001".to_string(),
            "test_storage_path".to_string(),
            100 * 1024 * 1024 * 1024,
        );
        space.total_size = 50 * 1024 * 1024 * 1024;
        space.file_hash =
            "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".to_string();

        Self {
            stake_proof: StakeProof::new(
                "test_stake_holder".to_string(),
                "test_node_001".to_string(),
            ),
            time_proof: TimeProof::new(Duration::from_secs(1)),
            space_proof: space,
            work_proof: WorkProof::from_work(
                "test_owner".to_string(),
                "test_workload_001".to_string(),
                b"test-work-material",
            ),
            prev_asset_entry: None,
            asset_seq: 0,
            mirror_seal: None,
        }
    }

    /// Alias of [`Self::new_for_testing`] retained for existing call sites.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn default_for_testing() -> Self {
        Self::new_for_testing()
    }

    /// Fully deterministic proof whose hash is pinned against the 494666a8 baseline.
    #[cfg(test)]
    pub(crate) fn golden_for_testing() -> Self {
        let t = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut space = SpaceProof::new("node-alpha".into(), "/hypermesh/a".into(), 4096);
        (space.total_size, space.file_hash, space.proof_timestamp) = (1024, "abcd".into(), t);
        let stake = StakeProof::new_at("holder-a".into(), "node-alpha".into(), t);
        let time = TimeProof::new_at(Duration::from_millis(150), t, 7);
        let work = WorkProof::new_at("node-alpha".into(), "wl-1".into(), [0xAB; 32], t);
        Self::new(stake, time, space, work)
    }
}

impl fmt::Display for StateProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "StateProof({}, {}, {}, {})",
            self.space_proof, self.stake_proof, self.work_proof, self.time_proof,
        )
    }
}

// ---------------------------------------------------------------------------
// StateRequirements — network validation bounds
// ---------------------------------------------------------------------------

/// Requirements a [`StateProof`] is validated against.
///
/// CANONICAL MODEL: proofs answer WHO / WHAT / WHERE / WHEN, never a magnitude.
/// There is NO minimum stake / storage / compute — the only quantitative bound
/// is the WHEN proof's freshness (`max_time_offset`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateRequirements {
    /// Maximum tolerated clock offset for synchronization (WHEN freshness).
    pub max_time_offset: Duration,
}

impl Default for StateRequirements {
    fn default() -> Self {
        Self {
            max_time_offset: Duration::from_secs(60),
        }
    }
}

impl StateRequirements {
    /// Production bound: 30s clock freshness.
    pub fn production() -> Self {
        Self {
            max_time_offset: Duration::from_secs(30),
        }
    }

    /// Relaxed bound for localhost testing: 300s clock freshness.
    pub fn localhost_testing() -> Self {
        Self {
            max_time_offset: Duration::from_secs(300),
        }
    }
}

// ---------------------------------------------------------------------------
// Validatable trait — interface only, TrustChain implements
// ---------------------------------------------------------------------------

/// Validation interface for proof types. TrustChain provides the real
/// implementations with crypto verification.
pub trait Validatable {
    /// Check whether this item passes structural validation.
    fn validate(&self) -> Result<(), crate::error::HypermeshError>;
}

// ---------------------------------------------------------------------------
// ProofValidationResult
// ---------------------------------------------------------------------------

/// Per-proof validation result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProofValidationResult {
    pub space_valid: bool,
    pub stake_valid: bool,
    pub work_valid: bool,
    pub time_valid: bool,
}

impl ProofValidationResult {
    /// True only if all four proofs are valid.
    pub fn is_valid(&self) -> bool {
        self.space_valid && self.stake_valid && self.work_valid && self.time_valid
    }

    /// Fraction of valid proofs (0.0–1.0).
    pub fn confidence(&self) -> f64 {
        let valid_count = [
            self.space_valid,
            self.stake_valid,
            self.work_valid,
            self.time_valid,
        ]
        .iter()
        .filter(|&&v| v)
        .count();
        valid_count as f64 / 4.0
    }

    /// Which proof types failed validation.
    pub fn failed_proofs(&self) -> Vec<ProofType> {
        let mut failed = Vec::new();
        if !self.space_valid {
            failed.push(ProofType::Space);
        }
        if !self.stake_valid {
            failed.push(ProofType::Stake);
        }
        if !self.work_valid {
            failed.push(ProofType::Work);
        }
        if !self.time_valid {
            failed.push(ProofType::Time);
        }
        failed
    }
}

impl fmt::Display for ProofValidationResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ProofValidation(valid={}, confidence={:.0}%)",
            self.is_valid(),
            self.confidence() * 100.0,
        )
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
#[path = "tests/proof.rs"]
mod tests;
