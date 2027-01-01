// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::os_integration::{DeviceFingerprint, DeviceIdentifiers};
use trustchain::proof_of_state::StateRequirements;

fn test_fingerprint(seed: &str) -> DeviceFingerprint {
    DeviceFingerprint::compose(DeviceIdentifiers {
        machine_id: Some(format!("machine-{seed}")),
        product_uuid: Some(format!("uuid-{seed}")),
        board_serial: Some(format!("board-{seed}")),
        product_serial: None,
        primary_disk_serial: Some(format!("disk-{seed}")),
        primary_mac: Some("aa:bb:cc:dd:ee:ff".to_string()),
    })
}

/// A FIXED epoch — used wherever the assertion is about determinism.
fn fixed_epoch() -> GenesisEpoch {
    GenesisEpoch::from_unix_secs(1_780_000_000)
}

/// A live epoch — used wherever the assertion is about `validate()`, which
/// rejects an authorization older than 30 days.
fn live_epoch() -> GenesisEpoch {
    GenesisEpoch::now()
}

fn test_hw(cores: u32, mhz: u32, mem_gb: u64, storage_gb: u64) -> HardwareAssessment {
    HardwareAssessment {
        cpu_cores: cores,
        cpu_mhz: mhz,
        memory_bytes: mem_gb * 1024 * 1024 * 1024,
        storage_bytes: storage_gb * 1024 * 1024 * 1024,
        storage_available_bytes: (storage_gb / 2) * 1024 * 1024 * 1024,
        node_id: "test-genesis-node".to_string(),
        coordinate: MatrixCoordinate::new(1, 2, 3).expect("test: valid coord"),
        device_fingerprint: test_fingerprint("A"),
        disk_serial: Some("disk-A".to_string()),
    }
}

#[test]
fn r13_minimum_device_passes_default_requirements() {
    // R13: 2-core 1GHz, 4GB RAM, 50GB storage
    let hw = test_hw(2, 1000, 4, 50);
    let proof = generate_genesis_proof(&hw, live_epoch());
    let reqs = StateRequirements::default();

    assert!(
        proof.validate_with_requirements(&reqs),
        "R13 minimum device must pass default requirements: \
         identity={} (bound?), location={} (bound?), work_hash_set={}",
        proof.stake_proof.stake_holder_id,
        proof.space_proof.storage_path,
        proof.work_proof.work_hash != [0u8; 32],
    );
}

#[test]
fn high_end_device_passes_default_requirements() {
    let hw = test_hw(16, 3500, 64, 2000);
    let proof = generate_genesis_proof(&hw, live_epoch());
    let reqs = StateRequirements::default();
    assert!(proof.validate_with_requirements(&reqs));
}

#[test]
fn proof_contains_correct_coordinate() {
    // The coordinate is now a DERIVED attribute recorded inside the
    // storage_path (node_id is the device node ID, not the coord string).
    let hw = test_hw(4, 2000, 8, 100);
    let proof = generate_genesis_proof(&hw, live_epoch());
    assert_eq!(proof.space_proof.node_id, "test-genesis-node");
    assert!(
        proof.space_proof.storage_path.contains("cell=(1,2,3)"),
        "coordinate must be recorded in storage_path: {}",
        proof.space_proof.storage_path
    );
}

#[test]
fn stake_holder_carries_recoverable_fingerprint() {
    let hw = test_hw(4, 2000, 8, 100);
    let proof = generate_genesis_proof(&hw, live_epoch());
    let recovered =
        recorded_fingerprint_hex(&proof).expect("genesis proof must record fingerprint");
    assert_eq!(recovered, hw.device_fingerprint.hex());
    // stake_holder_id is the device node ID, not genesis_node_{coord}.
    assert_eq!(proof.stake_proof.stake_holder_id, "test-genesis-node");
}

#[test]
fn different_device_produces_different_fingerprint_binding() {
    let mut hw_a = test_hw(4, 2000, 8, 100);
    hw_a.device_fingerprint = test_fingerprint("A");
    let mut hw_b = test_hw(4, 2000, 8, 100);
    hw_b.device_fingerprint = test_fingerprint("B");

    let proof_a = generate_genesis_proof(&hw_a, live_epoch());
    let proof_b = generate_genesis_proof(&hw_b, live_epoch());

    // Same node label, DIFFERENT device -> different recorded fingerprint
    // and different PoSpace commitment. This is what lets the continuity
    // gate reject a copied identity on a different machine.
    assert_ne!(
        recorded_fingerprint_hex(&proof_a),
        recorded_fingerprint_hex(&proof_b),
    );
    assert_ne!(proof_a.space_proof.file_hash, proof_b.space_proof.file_hash);
}

#[test]
fn work_hash_is_populated_and_device_bound() {
    // PoWork is the HASH of work done (WHAT). The genesis work hash is the
    // BLAKE3 iteration answer bound to the device fingerprint — non-zero,
    // and DIFFERENT for a different device.
    let hw_a = test_hw(4, 2000, 8, 100);
    let proof_a = generate_genesis_proof(&hw_a, live_epoch());
    assert_ne!(
        proof_a.work_proof.work_hash, [0u8; 32],
        "work hash must be populated (real work performed)"
    );

    let mut hw_b = test_hw(4, 2000, 8, 100);
    hw_b.device_fingerprint = test_fingerprint("B");
    let proof_b = generate_genesis_proof(&hw_b, live_epoch());
    assert_ne!(
        proof_a.work_proof.work_hash, proof_b.work_proof.work_hash,
        "work hash must be device-bound (differs by fingerprint)"
    );
}

#[test]
fn genesis_capacity_and_authorization_are_descriptive_and_self_owned() {
    // Hardware capacity lives in a descriptive CapacityProfile, NOT in any
    // proof; genesis assets are self-owned (distribution right).
    let hw = test_hw(2, 1000, 4, 50);
    let profile = genesis_capacity_profile(&hw);
    assert_eq!(profile.units("compute_units"), Some(2000));
    assert_eq!(profile.units("memory_mb"), Some(4096));

    let auth = genesis_authorization(&hw);
    assert!(auth.is_owner(&hw.node_id), "genesis node must self-own");
    assert!(auth.grants.is_empty(), "genesis has no grants yet");
}

#[test]
fn time_proof_offset_is_real_and_bounded() {
    use trustchain::proof_of_state::proof::Proof;
    // B2: the offset is the sub-second remainder of the GENESIS EPOCH — a
    // real, bounded reading derived from an input rather than a hidden
    // clock read, and never a hardcoded zero-by-construction.
    let proof = generate_genesis_proof(&test_hw(2, 1000, 4, 50), live_epoch());
    assert!(proof.time_proof.validate());
    assert!(proof.time_proof.network_time_offset < std::time::Duration::from_secs(1));
}

#[test]
fn genesis_proof_is_deterministic_for_identical_inputs() {
    // B2: the whole point — no clock read, no drawn nonce, so the same
    // inputs give the same bytes. Before S3.0 this was impossible:
    // `SystemTime::now()` appeared in three proofs and the PoTime nonce was
    // derived from the wall clock, so two calls one nanosecond apart
    // differed.
    let hw = test_hw(2, 1000, 4, 50);
    let a = generate_genesis_proof(&hw, fixed_epoch());
    let b = generate_genesis_proof(&hw, fixed_epoch());

    assert_eq!(a.stake_proof.stake_timestamp, b.stake_proof.stake_timestamp);
    assert_eq!(a.space_proof.proof_timestamp, b.space_proof.proof_timestamp);
    assert_eq!(a.work_proof.proof_timestamp, b.work_proof.proof_timestamp);
    assert_eq!(a.time_proof.nonce, b.time_proof.nonce);
    assert_eq!(a.time_proof.proof_hash, b.time_proof.proof_hash);
    assert_eq!(
        serde_json::to_vec(&a).expect("test: serialize"),
        serde_json::to_vec(&b).expect("test: serialize"),
        "genesis proof must be byte-identical for identical inputs",
    );
}

#[test]
fn genesis_proof_differs_by_epoch_and_by_device() {
    let hw_a = test_hw(2, 1000, 4, 50);
    let mut hw_b = test_hw(2, 1000, 4, 50);
    hw_b.device_fingerprint = test_fingerprint("B");

    let base = generate_genesis_proof(&hw_a, fixed_epoch());
    let later = generate_genesis_proof(&hw_a, GenesisEpoch::from_unix_secs(1_780_000_001));
    let other_device = generate_genesis_proof(&hw_b, fixed_epoch());

    assert_ne!(base.time_proof.nonce, later.time_proof.nonce);
    assert_ne!(base.time_proof.nonce, other_device.time_proof.nonce);
    assert_ne!(
        base.stake_proof.stake_timestamp,
        later.stake_proof.stake_timestamp,
    );
}

#[test]
fn live_time_proof_still_draws_a_fresh_nonce() {
    // Guard: B2 must NOT have weakened live replay protection. Two live
    // `TimeProof::new` calls still differ.
    use trustchain::proof_of_state::proof::TimeProof;
    let a = TimeProof::new(std::time::Duration::from_millis(5));
    std::thread::sleep(std::time::Duration::from_millis(2));
    let b = TimeProof::new(std::time::Duration::from_millis(5));
    assert_ne!(a.nonce, b.nonce, "live proofs must stay unrepeatable");
}

#[test]
fn proof_validates_individually() {
    use trustchain::proof_of_state::proof::Proof;

    let hw = test_hw(4, 2000, 8, 100);
    let proof = generate_genesis_proof(&hw, live_epoch());

    assert!(proof.stake_proof.validate(), "PoStake must pass");
    assert!(proof.time_proof.validate(), "PoTime must pass");
    assert!(proof.space_proof.validate(), "PoSpace must pass");
    assert!(proof.work_proof.validate(), "PoWork must pass");
}

#[test]
fn stake_is_authorization_not_amount() {
    // CANONICAL MODEL: PoStake carries a bound identity (WHO), never an
    // amount. The R13 device is authorized because its identity is bound,
    // not because a magnitude clears a threshold.
    let hw = test_hw(2, 1000, 4, 50);
    let proof = generate_genesis_proof(&hw, live_epoch());
    assert!(
        !proof.stake_proof.stake_holder_id.is_empty(),
        "PoStake must carry a bound identity (authorization)"
    );
    assert_eq!(proof.stake_proof.stake_holder_id, hw.node_id);
}

#[test]
fn continuity_same_device_matches() {
    // Genesis on device A; live boot on device A → Match, startup permitted
    // under both enforcement modes.
    let hw = test_hw(4, 2000, 8, 100);
    let proof = generate_genesis_proof(&hw, live_epoch());
    let recorded = recorded_fingerprint_hex(&proof);
    let live_hex = hw.device_fingerprint.hex();

    let decision = evaluate_continuity(recorded.as_deref(), &live_hex);
    assert_eq!(decision, ContinuityDecision::Match);
    assert!(decision.permits_startup(true));
    assert!(decision.permits_startup(false));
}

#[test]
fn continuity_copied_identity_on_different_machine_is_rejected() {
    // Genesis recorded on device A.
    let mut hw_a = test_hw(4, 2000, 8, 100);
    hw_a.device_fingerprint = test_fingerprint("A");
    let genesis_a = generate_genesis_proof(&hw_a, live_epoch());
    let recorded = recorded_fingerprint_hex(&genesis_a);

    // The SAME genesis directory is copied to machine B, whose LIVE
    // fingerprint is different (different machine-id/DMI/disk/MAC).
    let live_b = test_fingerprint("B").hex();

    let decision = evaluate_continuity(recorded.as_deref(), &live_b);
    assert!(
        matches!(decision, ContinuityDecision::Mismatch { .. }),
        "copied identity on a different machine must be a Mismatch: {decision:?}"
    );
    // Under --require-hardware-auth the copy is REJECTED (startup denied).
    assert!(
        !decision.permits_startup(true),
        "copied identity dir must FAIL startup under --require-hardware-auth"
    );
    // Without enforcement, startup is permitted (caller logs a warning).
    assert!(decision.permits_startup(false));
}

#[test]
fn continuity_legacy_genesis_without_fingerprint() {
    // A genesis predating the device-auth binding records no fingerprint.
    let live_hex = test_fingerprint("A").hex();
    let decision = evaluate_continuity(None, &live_hex);
    assert_eq!(decision, ContinuityDecision::NoRecordedFingerprint);
    // Cannot enforce continuity → denied under enforcement (re-genesis
    // required), permitted otherwise.
    assert!(!decision.permits_startup(true));
    assert!(decision.permits_startup(false));
}
