// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The four proofs: where, who, what and when.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{Duration, SystemTime};

use crate::types::ProofType;

// ---------------------------------------------------------------------------
// SpaceProof — WHERE (Residency & Custodial Lineage)
// ---------------------------------------------------------------------------

/// Proof of Space: WHERE the asset is stored and where it has been. Captures
/// physical/virtual storage path, capacity profile, and 3D matrix location,
/// forming a verifiable chain of custody with mirror attestations.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpaceProof {
    /// Node providing storage.
    pub node_id: String,
    /// Storage location path (IPv6 network path).
    pub storage_path: String,
    /// Bytes actually stored.
    pub total_size: u64,
    /// Total storage capacity (descriptive; not a gate).
    pub total_storage: u64,
    /// Content integrity hash.
    pub file_hash: String,
    /// When the proof was created.
    pub proof_timestamp: SystemTime,
}

impl SpaceProof {
    /// Canonical proof type discriminant.
    pub fn proof_type() -> ProofType {
        ProofType::Space
    }

    /// Construct a space proof for `node_id` at `storage_path` advertising
    /// `total_storage`.
    pub fn new(node_id: String, storage_path: String, total_storage: u64) -> Self {
        Self {
            node_id,
            storage_path,
            total_size: 0,
            total_storage,
            file_hash: String::new(),
            proof_timestamp: SystemTime::now(),
        }
    }

    /// Structural validity: non-empty node id and stored ≤ capacity.
    ///
    /// NOTE: `total_storage` is descriptive capacity — it is NOT gated against
    /// any minimum. WHERE is answered by a present, self-consistent proof.
    pub fn is_structurally_valid(&self) -> bool {
        !self.node_id.is_empty() && self.total_size <= self.total_storage
    }
}

impl fmt::Display for SpaceProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SpaceProof(node={}, stored={}B, capacity={}B)",
            self.node_id, self.total_size, self.total_storage,
        )
    }
}

impl PartialEq for SpaceProof {
    fn eq(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.storage_path == other.storage_path
            && self.total_size == other.total_size
            && self.total_storage == other.total_storage
            && self.file_hash == other.file_hash
    }
}

impl Default for SpaceProof {
    fn default() -> Self {
        Self::new(
            "test-node".to_string(),
            "/tmp/test".to_string(),
            1024 * 1024 * 1024,
        )
    }
}

// ---------------------------------------------------------------------------
// StakeProof — WHO / TITLE & ENTITLEMENT (no magnitude)
// ---------------------------------------------------------------------------

/// Proof of Stake: WHO owns / holds legal or access entitlement to an asset.
/// This is an **authorization and title binding** (FALCON identity), NOT a
/// financial staking deposit. Represents who has a legitimate "stake" in the
/// data, resource, or CAESAR-based value-packet/goods.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StakeProof {
    /// Entity owning / authorized for the asset (e.g. CA, node, service).
    pub stake_holder: String,
    /// Identity of the validating node (BLAKE3 hex of the FALCON pubkey).
    pub stake_holder_id: String,
    /// When the authorization was created.
    pub stake_timestamp: SystemTime,
}

impl StakeProof {
    /// Canonical proof type discriminant.
    pub fn proof_type() -> ProofType {
        ProofType::Stake
    }

    /// Construct an authorization proof binding `stake_holder_id` (identity) to
    /// a human-readable `stake_holder`.
    pub fn new(stake_holder: String, stake_holder_id: String) -> Self {
        Self {
            stake_holder,
            stake_holder_id,
            stake_timestamp: SystemTime::now(),
        }
    }

    /// Construct an authorization proof with an EXPLICIT timestamp.
    ///
    /// Determinism seam (S3.0/B2): the genesis path must be a pure function of
    /// its inputs, so it cannot read the wall clock. Live/runtime paths keep
    /// using [`new`](Self::new), which stamps `SystemTime::now()`.
    pub fn new_at(
        stake_holder: String,
        stake_holder_id: String,
        stake_timestamp: SystemTime,
    ) -> Self {
        Self {
            stake_holder,
            stake_holder_id,
            stake_timestamp,
        }
    }

    /// Structural validity: authorization requires a bound identity (WHO), not
    /// a magnitude. A non-empty `stake_holder_id` is the identity binding.
    pub fn is_structurally_valid(&self) -> bool {
        !self.stake_holder_id.is_empty()
    }
}

impl fmt::Display for StakeProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "StakeProof(holder={}, id={})",
            self.stake_holder, self.stake_holder_id,
        )
    }
}

impl PartialEq for StakeProof {
    fn eq(&self, other: &Self) -> bool {
        self.stake_holder == other.stake_holder
            && self.stake_holder_id == other.stake_holder_id
            && self.stake_timestamp == other.stake_timestamp
    }
}

impl Default for StakeProof {
    fn default() -> Self {
        Self::new("test".to_string(), "test-001".to_string())
    }
}

// ---------------------------------------------------------------------------
// WorkProof — WHAT (Process & Artifact Integrity)
// ---------------------------------------------------------------------------

/// Proof of Work: WHAT work was done — process and artifact integrity.
/// Cryptographically validates that the operation was executed authentically
/// ("sign it and hash it to verify that it is what we claim it is").
/// Captured as the BLAKE3 digest of the execution context.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkProof {
    /// Entity that performed / requested the work.
    pub owner_id: String,
    /// Unique work identifier.
    pub workload_id: String,
    /// BLAKE3 hash of the work performed (the proof — WHAT/HOW).
    pub work_hash: [u8; 32],
    /// When the proof was created.
    pub proof_timestamp: SystemTime,
}

impl WorkProof {
    /// Canonical proof type discriminant.
    pub fn proof_type() -> ProofType {
        ProofType::Work
    }

    /// Construct a work proof binding `owner_id` and `workload_id` to the
    /// BLAKE3 `work_hash` of the work performed.
    pub fn new(owner_id: String, workload_id: String, work_hash: [u8; 32]) -> Self {
        Self {
            owner_id,
            workload_id,
            work_hash,
            proof_timestamp: SystemTime::now(),
        }
    }

    /// Construct a work proof with an EXPLICIT timestamp.
    ///
    /// Determinism seam (S3.0/B2): used by the genesis path, which must not
    /// read the wall clock. Live/runtime paths keep [`new`](Self::new).
    pub fn new_at(
        owner_id: String,
        workload_id: String,
        work_hash: [u8; 32],
        proof_timestamp: SystemTime,
    ) -> Self {
        Self {
            owner_id,
            workload_id,
            work_hash,
            proof_timestamp,
        }
    }

    /// Compute a work proof by hashing `work_bytes`.
    pub fn from_work(owner_id: String, workload_id: String, work_bytes: &[u8]) -> Self {
        Self::new(owner_id, workload_id, *blake3::hash(work_bytes).as_bytes())
    }

    /// Structural validity: WHAT requires a non-empty owner and a non-zero
    /// work hash (i.e. some work was actually hashed).
    pub fn is_structurally_valid(&self) -> bool {
        !self.owner_id.is_empty() && self.work_hash != [0u8; 32]
    }
}

impl fmt::Display for WorkProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "WorkProof(owner={}, workload={}, hash={})",
            self.owner_id,
            self.workload_id,
            hex::encode(&self.work_hash[..4]),
        )
    }
}

impl PartialEq for WorkProof {
    fn eq(&self, other: &Self) -> bool {
        self.owner_id == other.owner_id
            && self.workload_id == other.workload_id
            && self.work_hash == other.work_hash
    }
}

impl Default for WorkProof {
    fn default() -> Self {
        Self::new(
            "test-owner".to_string(),
            "test-workload".to_string(),
            [1u8; 32],
        )
    }
}

// ---------------------------------------------------------------------------
// TimeProof — WHEN
// ---------------------------------------------------------------------------

/// Proof of Time: WHEN it occurred (temporal ordering, replay prevention).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimeProof {
    /// Network time synchronization offset.
    pub network_time_offset: Duration,
    /// When the proof was created.
    pub time_verification_timestamp: SystemTime,
    /// Nonce to prevent replay.
    pub nonce: u64,
    /// Cryptographic proof hash (BLAKE3).
    pub proof_hash: Vec<u8>,
}

impl TimeProof {
    /// Canonical proof type discriminant.
    pub fn proof_type() -> ProofType {
        ProofType::Time
    }

    /// Construct a time proof for `network_time_offset`, deriving a nonce and a
    /// BLAKE3 proof hash over the offset/timestamp/nonce.
    pub fn new(network_time_offset: Duration) -> Self {
        let time_verification_timestamp = SystemTime::now();
        // Nonce derived from wall-clock nanos (no rand dep in lib).
        let nonce = time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            .max(1);

        let proof_hash = {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&network_time_offset.as_micros().to_le_bytes());
            let timestamp_micros = time_verification_timestamp
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_micros())
                .unwrap_or(0);
            hasher.update(&timestamp_micros.to_le_bytes());
            hasher.update(&nonce.to_le_bytes());
            hasher.finalize().as_bytes().to_vec()
        };

        Self {
            network_time_offset,
            time_verification_timestamp,
            nonce,
            proof_hash,
        }
    }

    /// Construct a time proof with an EXPLICIT timestamp and nonce.
    ///
    /// Determinism seam (S3.0/B2). [`new`](Self::new) derives BOTH the
    /// timestamp and the nonce from the wall clock, which is exactly what a
    /// LIVE proof needs (replay freshness) and exactly what a GENESIS proof
    /// cannot have (it must be reproducible by anyone holding the same
    /// inputs). Genesis supplies its epoch and a nonce derived from the
    /// genesis inputs; nothing on the handshake / runtime path may use this.
    ///
    /// The `proof_hash` is computed over (offset, timestamp, nonce) with the
    /// same construction as [`new`](Self::new), so
    /// [`is_structurally_valid`](Self::is_structurally_valid) holds.
    pub fn new_at(
        network_time_offset: Duration,
        time_verification_timestamp: SystemTime,
        nonce: u64,
    ) -> Self {
        let proof_hash = {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&network_time_offset.as_micros().to_le_bytes());
            let timestamp_micros = time_verification_timestamp
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_micros())
                .unwrap_or(0);
            hasher.update(&timestamp_micros.to_le_bytes());
            hasher.update(&nonce.to_le_bytes());
            hasher.finalize().as_bytes().to_vec()
        };

        Self {
            network_time_offset,
            time_verification_timestamp,
            nonce,
            proof_hash,
        }
    }

    /// Recompute the expected proof hash and compare — structural validity.
    pub fn is_structurally_valid(&self) -> bool {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.network_time_offset.as_micros().to_le_bytes());
        let timestamp_micros = self
            .time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        hasher.update(&timestamp_micros.to_le_bytes());
        hasher.update(&self.nonce.to_le_bytes());
        hasher.finalize().as_bytes().to_vec() == self.proof_hash
    }

    /// Serialize for network transmission.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.network_time_offset.as_micros().to_le_bytes());
        let timestamp_micros = self
            .time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        bytes.extend_from_slice(&timestamp_micros.to_le_bytes());
        bytes.extend_from_slice(&self.nonce.to_le_bytes());
        bytes.extend_from_slice(&self.proof_hash);
        bytes
    }

    /// Deserialize from network transmission.
    pub fn from_bytes(data: &[u8]) -> Result<Self, crate::error::HypermeshError> {
        if data.len() < 40 {
            return Err(crate::error::HypermeshError::Validation(
                "Invalid data length for TimeProof".to_string(),
            ));
        }
        let network_time_offset_bytes: [u8; 16] = data[0..16]
            .try_into()
            .map_err(|_| crate::error::HypermeshError::Validation("Invalid offset slice".into()))?;
        let network_time_offset =
            Duration::from_micros(u128::from_le_bytes(network_time_offset_bytes) as u64);

        let timestamp_bytes: [u8; 16] = data[16..32]
            .try_into()
            .map_err(|_| crate::error::HypermeshError::Validation("Invalid ts slice".into()))?;
        let timestamp_micros = u128::from_le_bytes(timestamp_bytes) as u64;
        let time_verification_timestamp =
            SystemTime::UNIX_EPOCH + Duration::from_micros(timestamp_micros);

        let nonce_bytes: [u8; 8] = data[32..40]
            .try_into()
            .map_err(|_| crate::error::HypermeshError::Validation("Invalid nonce slice".into()))?;
        let nonce = u64::from_le_bytes(nonce_bytes);

        let proof_hash = data[40..].to_vec();

        Ok(Self {
            network_time_offset,
            time_verification_timestamp,
            nonce,
            proof_hash,
        })
    }
}

impl fmt::Display for TimeProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TimeProof(offset={:?}, nonce={})",
            self.network_time_offset, self.nonce,
        )
    }
}

impl PartialEq for TimeProof {
    fn eq(&self, other: &Self) -> bool {
        let self_micros = self
            .time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        let other_micros = other
            .time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        self.network_time_offset == other.network_time_offset
            && self_micros == other_micros
            && self.nonce == other.nonce
            && self.proof_hash == other.proof_hash
    }
}

impl Default for TimeProof {
    fn default() -> Self {
        Self::new(Duration::from_secs(0))
    }
}
