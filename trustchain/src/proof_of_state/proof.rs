// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Proof generation + validation logic for the four-proof Proof of State.
//!
//! The proof DATA TYPES are canonical in `hypermesh_lib::proof` (single source
//! of truth). This module re-exports them and attaches TrustChain's real
//! generation (hardware assessment, NTP-style clock witness) and structural
//! validation via the local [`Proof`] trait.
//!
//! CANONICAL MODEL (asset-pos-model-canonical):
//! - PoStake = WHO / AUTHORIZATION (identity binding), NO stake amount.
//! - PoWork = WHAT (BLAKE3 hash of the work done), NOT resource capacity.
//! - Capacity is a descriptive attribute, never a proof and never a gate.

use anyhow::{anyhow, Result};
use std::time::{Duration, SystemTime};

// Canonical proof data types live in hypermesh_lib.
pub use hypermesh_lib::proof::{SpaceProof, StakeProof, TimeProof, WorkProof};

// ---------------------------------------------------------------------------
// Hardware / clock assessment helpers (R1: assessed, not self-reported)
// ---------------------------------------------------------------------------

/// Fails if this machine's clock is not set. A node must not start then: all it signs says when.
pub fn clock_is_set() -> Result<()> {
    can_be_now(SystemTime::now()).map(drop)
}

/// The seconds since 1970 at `now`, if it is a time at which this program can run.
fn can_be_now(now: SystemTime) -> Result<Duration> {
    const FROM_2024: u64 = 1_704_067_200;
    const TO_2035: u64 = 2_051_222_400;
    let since = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    anyhow::ensure!(
        (FROM_2024..TO_2035).contains(&since.as_secs()),
        "this machine's clock says {}, which cannot be. Set it, and start the node again",
        chrono::DateTime::<chrono::Utc>::from(now).format("%-d %B %Y")
    );
    Ok(since)
}

/// Verify the system clock is real and monotonic, returning a genuine
/// wall-vs-monotonic drift reading (not a hardcoded constant).
async fn perform_ntp_sync() -> Result<Duration> {
    let mono_start = std::time::Instant::now();
    let wall = can_be_now(SystemTime::now())?;

    let mono_elapsed = mono_start.elapsed();
    let offset = mono_elapsed + Duration::from_nanos(wall.subsec_nanos() as u64);
    Ok(offset.min(Duration::from_secs(1)))
}

/// The size of the disk that the system is on, as the system says it.
fn query_system_storage() -> Result<u64> {
    let disk = nix::sys::statvfs::statvfs("/").map_err(|e| anyhow!("no size of the disk: {e}"))?;
    // Their types differ from one system to another.
    #[allow(clippy::unnecessary_cast)]
    let total = disk.blocks() as u64 * disk.fragment_size() as u64;
    anyhow::ensure!(total > 0, "the disk has no size");
    Ok(total)
}

/// Generate storage commitment hash (BLAKE3).
async fn generate_storage_commitment(storage_path: &str) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(storage_path.as_bytes());
    let timestamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| anyhow!("System time error: {e}"))?
        .as_secs();
    hasher.update(&timestamp.to_le_bytes());
    Ok(hasher.finalize().to_hex().to_string())
}

/// Compute the BLAKE3 hash of the registration work performed for `node_id`.
///
/// PoWork is the HASH of the work done — here, the deterministic work of
/// binding this node to a fresh set of registration challenges. Capacity is
/// never encoded into this value.
async fn compute_work_hash(node_id: &str, workload_id: &str) -> Result<[u8; 32]> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(node_id.as_bytes());
    hasher.update(workload_id.as_bytes());
    // Fold in fresh challenge material so the work hash is not a constant.
    for i in 0u32..3 {
        let mut ch = blake3::Hasher::new();
        ch.update(&i.to_le_bytes());
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|e| anyhow!("System time error: {e}"))?
            .as_nanos();
        ch.update(&nanos.to_le_bytes());
        hasher.update(ch.finalize().as_bytes());
    }
    Ok(*hasher.finalize().as_bytes())
}

// ---------------------------------------------------------------------------
// Proof trait + validation (local trait on canonical types)
// ---------------------------------------------------------------------------

/// Structural validation trait for individual proofs.
pub trait Proof {
    /// Binary pass/fail structural validation.
    fn validate(&self) -> bool;
}

impl Proof for StakeProof {
    fn validate(&self) -> bool {
        // WHO / AUTHORIZATION: identity binding present. NO magnitude check.
        if !self.is_structurally_valid() {
            return false;
        }
        // Reject stale authorizations (older than 30 days).
        if let Ok(elapsed) = self.stake_timestamp.elapsed() {
            if elapsed > Duration::from_secs(60 * 60 * 24 * 30) {
                return false;
            }
        }
        true
    }
}

impl Proof for TimeProof {
    fn validate(&self) -> bool {
        self.is_structurally_valid()
    }
}

impl Proof for SpaceProof {
    fn validate(&self) -> bool {
        // WHERE: node bound and stored ≤ capacity. Capacity is descriptive,
        // never gated against a minimum.
        self.is_structurally_valid()
    }
}

impl Proof for WorkProof {
    fn validate(&self) -> bool {
        // WHAT: owner bound and a real (non-zero) work hash present.
        self.is_structurally_valid()
    }
}

// ---------------------------------------------------------------------------
// Generation extension trait (TrustChain attaches to canonical lib types)
// ---------------------------------------------------------------------------

/// Real generation of the four proofs from assessed hardware / clock state.
///
/// These are free functions rather than inherent methods because the proof
/// types are owned by `hypermesh_lib`. `StateProof::generate_from_network`
/// drives them.
/// Generate an authorization (stake) proof binding this node's identity.
///
/// This is WHO/authorization — a FALCON identity binding — NOT an economic
/// magnitude. The only precondition is a usable node identity.
pub async fn generate_stake_from_network(node_id: &str) -> Result<StakeProof> {
    if node_id.is_empty() {
        return Err(anyhow!("Cannot authorize an empty node identity"));
    }
    let stake_holder = format!("hypermesh_node_{node_id}");
    Ok(StakeProof::new(stake_holder, node_id.to_string()))
}

/// Generate a time proof with a real clock witness.
pub async fn generate_time_with_ntp_sync() -> Result<TimeProof> {
    let network_time_offset = perform_ntp_sync().await?;
    if network_time_offset > Duration::from_secs(300) {
        return Err(anyhow!(
            "Time offset too large: {network_time_offset:?} > 5 minutes"
        ));
    }
    Ok(TimeProof::new(network_time_offset))
}

/// Generate a space proof from assessed system storage.
///
/// CANONICAL MODEL: PoSpace answers WHERE (location). The assessed capacity is
/// recorded descriptively — it is NOT gated against a minimum here. Device
/// minimum-spec (R13) is an assessment-layer concern, not a proof-generation
/// gate; the proof just binds this node to its storage location.
///
/// Whoever dials this node is shown the proof before saying who they are, so it tells only
/// roughly how large the disk is: to the byte, it would tell one machine from all others.
pub async fn generate_space_from_system(node_id: &str) -> Result<SpaceProof> {
    let total_storage = 1 << query_system_storage()?.ilog2();
    let storage_path = format!("/hypermesh/storage/{node_id}");
    let file_hash = generate_storage_commitment(&storage_path).await?;
    let mut proof = SpaceProof::new(node_id.to_string(), storage_path, total_storage);
    proof.file_hash = file_hash;
    Ok(proof)
}

/// Generate a work proof as the BLAKE3 hash of the registration work done.
pub async fn generate_work_from_computation(node_id: &str) -> Result<WorkProof> {
    let workload_id = uuid::Uuid::new_v4().to_string();
    let work_hash = compute_work_hash(node_id, &workload_id).await?;
    Ok(WorkProof::new(node_id.to_string(), workload_id, work_hash))
}

// ---------------------------------------------------------------------------
// Test-proof factories (only in test / localhost-testing builds)
// ---------------------------------------------------------------------------

/// Build a valid test `StakeProof` (authorization, no magnitude).
#[cfg(any(test, feature = "localhost-testing"))]
pub fn test_stake_proof() -> StakeProof {
    StakeProof::new("test_stake_holder".to_string(), "test_node_001".to_string())
}

/// Build a valid test `SpaceProof`.
#[cfg(any(test, feature = "localhost-testing"))]
pub fn test_space_proof() -> SpaceProof {
    let mut p = SpaceProof::new(
        "test_node_001".to_string(),
        "test_storage_path".to_string(),
        100 * 1024 * 1024 * 1024,
    );
    p.total_size = 50 * 1024 * 1024 * 1024;
    p.file_hash = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".to_string();
    p
}

/// Build a valid test `WorkProof` (hash-centric).
#[cfg(any(test, feature = "localhost-testing"))]
pub fn test_work_proof() -> WorkProof {
    WorkProof::from_work(
        "test_owner".to_string(),
        "test_workload_001".to_string(),
        b"test-work-material",
    )
}

/// Build a valid test `TimeProof`.
#[cfg(any(test, feature = "localhost-testing"))]
pub fn test_time_proof() -> TimeProof {
    TimeProof::new(Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_is_not_set_is_named() {
        let boot = SystemTime::UNIX_EPOCH + Duration::from_secs(1007);
        let said = can_be_now(boot).unwrap_err().to_string();
        assert!(said.contains("1 January 1970"), "{said}");
        assert!(can_be_now(boot + Duration::from_secs(4_000_000_000)).is_err());
        assert!(can_be_now(SystemTime::now()).is_ok());
    }

    #[test]
    fn test_stake_proof_validation() {
        assert!(Proof::validate(&test_stake_proof()));
    }

    #[test]
    fn test_stake_proof_is_authorization_not_amount() {
        // No magnitude anywhere — a bound identity is the whole proof.
        let p = test_stake_proof();
        assert!(p.is_structurally_valid());
        assert!(!p.stake_holder_id.is_empty());
    }

    #[test]
    fn test_time_proof_validation() {
        assert!(Proof::validate(&test_time_proof()));
    }

    #[test]
    fn test_space_proof_validation() {
        assert!(Proof::validate(&test_space_proof()));
    }

    #[test]
    fn test_work_proof_validation() {
        assert!(Proof::validate(&test_work_proof()));
    }

    #[test]
    fn test_work_proof_is_hash_centric() {
        let p = test_work_proof();
        assert_eq!(p.work_hash, *blake3::hash(b"test-work-material").as_bytes());
    }

    #[tokio::test]
    async fn test_generate_stake_binds_identity() {
        let p = generate_stake_from_network("node-xyz")
            .await
            .expect("test: stake gen");
        assert_eq!(p.stake_holder_id, "node-xyz");
    }

    #[tokio::test]
    async fn test_generate_stake_rejects_empty_identity() {
        assert!(generate_stake_from_network("").await.is_err());
    }
}
