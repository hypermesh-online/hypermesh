// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn sample_space() -> SpaceProof {
    let mut p = SpaceProof::new("node-alpha".into(), "/hypermesh/a".into(), 4096);
    p.total_size = 1024;
    p.file_hash = "abcd".into();
    p
}

fn sample_stake() -> StakeProof {
    StakeProof::new("holder-a".into(), "node-alpha".into())
}

fn sample_work() -> WorkProof {
    WorkProof::new("node-alpha".into(), "wl-1".into(), [0xAB; 32])
}

fn sample_time() -> TimeProof {
    TimeProof::new(Duration::from_millis(150))
}

// --- SpaceProof ---

#[test]
fn space_proof_display_and_valid() {
    let p = sample_space();
    assert!(format!("{p}").contains("SpaceProof"));
    assert!(p.is_structurally_valid());
}

#[test]
fn space_proof_serde_roundtrip() {
    let p = sample_space();
    let json = serde_json::to_string(&p).expect("test: serialize");
    let back: SpaceProof = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(p, back);
}

#[test]
fn space_proof_capacity_not_gated() {
    // Tiny capacity is fine — capacity is descriptive, never a minimum.
    let p = SpaceProof::new("n".into(), "/p".into(), 1);
    assert!(p.is_structurally_valid());
}

// --- StakeProof (authorization, no magnitude) ---

#[test]
fn stake_proof_is_authorization_not_amount() {
    let p = sample_stake();
    assert!(p.is_structurally_valid(), "bound identity authorizes");
    assert!(format!("{p}").contains("node-alpha"));
}

#[test]
fn stake_proof_empty_identity_invalid() {
    let p = StakeProof::new("holder".into(), String::new());
    assert!(!p.is_structurally_valid(), "no identity => not authorized");
}

#[test]
fn stake_proof_serde_roundtrip() {
    let p = sample_stake();
    let json = serde_json::to_string(&p).expect("test: serialize");
    let back: StakeProof = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(p, back);
}

// --- WorkProof (hash-centric) ---

#[test]
fn work_proof_is_hash_centric() {
    let p = WorkProof::from_work("owner".into(), "wl".into(), b"the work");
    assert_eq!(p.work_hash, *blake3::hash(b"the work").as_bytes());
    assert!(p.is_structurally_valid());
}

#[test]
fn work_proof_zero_hash_invalid() {
    let p = WorkProof::new("owner".into(), "wl".into(), [0u8; 32]);
    assert!(!p.is_structurally_valid(), "no work hashed => invalid");
}

#[test]
fn work_proof_serde_roundtrip() {
    let p = sample_work();
    let json = serde_json::to_string(&p).expect("test: serialize");
    let back: WorkProof = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(p, back);
}

// --- TimeProof ---

#[test]
fn time_proof_valid_and_display() {
    let p = sample_time();
    assert!(p.is_structurally_valid());
    assert!(format!("{p}").contains("TimeProof"));
}

#[test]
fn time_proof_bytes_roundtrip() {
    let p = sample_time();
    let bytes = p.to_bytes();
    let back = TimeProof::from_bytes(&bytes).expect("test: from_bytes");
    assert_eq!(p, back);
}

// --- StateProof ---

#[test]
fn state_proof_new_valid_and_types() {
    let pos = StateProof::new(sample_stake(), sample_time(), sample_space(), sample_work());
    assert!(pos.is_structurally_valid());
    assert_eq!(StateProof::proof_types().len(), 4);
    assert_eq!(pos.present_proofs().len(), 4);
    assert!(format!("{pos}").contains("StateProof"));
}

#[test]
fn state_proof_serde_roundtrip() {
    let pos = StateProof::new(sample_stake(), sample_time(), sample_space(), sample_work());
    let json = serde_json::to_string(&pos).expect("test: serialize");
    let back: StateProof = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(pos, back);
}

#[test]
fn state_proof_bytes_roundtrip_and_hash() {
    let pos = StateProof::new(sample_stake(), sample_time(), sample_space(), sample_work());
    let bytes = pos.to_bytes().expect("test: to_bytes");
    let back = StateProof::from_bytes(&bytes).expect("test: from_bytes");
    assert_eq!(pos, back);
    assert_eq!(
        pos.hash().expect("test: hash"),
        back.hash().expect("test: hash")
    );
}

#[test]
fn state_proof_requirements_reject_unbound_identity() {
    let mut pos = StateProof::new(sample_stake(), sample_time(), sample_space(), sample_work());
    let reqs = StateRequirements::default();
    assert!(pos.validate_with_requirements(&reqs));

    // WHO must be bound — authorization, not a magnitude.
    pos.stake_proof.stake_holder_id = String::new();
    assert!(!pos.validate_with_requirements(&reqs));
}

#[test]
fn exchange_binds_golden_presenter_and_rejects_foreign_receipt() {
    const PROOF: &str = "444fd604de5275626b465d2d21e1461b9160ff53980d1d7f8f1e5dfd834ebeb8";
    const OPERATION: &str = "45c1cd9331e0081d995f86c0c8dc45c8c514a0aead04b8130c1eb59878abaad5";
    const RECORD: &str = "71f337d2bd644b53fa9cbc7e2b637654b13e6c217542d590f824cad40be4945b";
    let hash = StateProof::golden_for_testing().hash().expect("test: hash");
    assert_eq!(hex::encode(hash), PROOF);
    let op = OperationCommitment::new("read", &[1; 32]);
    let other_op = OperationCommitment::new("use", &[1; 32]);
    let (context, other_context) = ([2; 32], [3; 32]);
    let receipt = ExecutionReceipt::new(&op, &context, [4; 32]);
    let record = ExchangeRecord {
        presenter_proof: hash,
        context,
        operation: op,
        receipt,
    };
    let commitment = record.commitment().expect("test: receipt answers");
    for (operation, context) in [(other_op, context), (op, other_context)] {
        assert!(!receipt.answers(&operation, &context));
        let mut foreign = record;
        (foreign.operation, foreign.context) = (operation, context);
        assert!(foreign.commitment().is_err());
    }
    assert_eq!(hex::encode(op.0), OPERATION);
    assert_eq!(hex::encode(commitment), RECORD);
}

// --- WireSignedProof ---

#[test]
fn wire_signed_proof_signer_helpers() {
    let wire = WireSignedProof {
        proof_bytes: vec![1, 2, 3],
        signature: vec![9],
        signer_pubkey: vec![0xAA, 0xBB],
        nonce: [0u8; 32],
    };
    assert_eq!(wire.signer_pubkey_bytes(), &[0xAA, 0xBB]);
    assert!(wire.signer_matches(&[0xAA, 0xBB]));
    assert!(!wire.signer_matches(&[0xCC]));
}

// --- ProofValidationResult ---

#[test]
fn validation_result_all_valid() {
    let r = ProofValidationResult {
        space_valid: true,
        stake_valid: true,
        work_valid: true,
        time_valid: true,
    };
    assert!(r.is_valid());
    assert_eq!(r.confidence(), 1.0);
    assert!(r.failed_proofs().is_empty());
}

#[test]
fn validation_result_partial() {
    let r = ProofValidationResult {
        space_valid: true,
        stake_valid: false,
        work_valid: true,
        time_valid: false,
    };
    assert!(!r.is_valid());
    assert_eq!(r.confidence(), 0.5);
    let failed = r.failed_proofs();
    assert_eq!(failed.len(), 2);
    assert!(failed.contains(&ProofType::Stake));
    assert!(failed.contains(&ProofType::Time));
}

#[test]
fn validation_result_display() {
    let r = ProofValidationResult {
        space_valid: true,
        stake_valid: true,
        work_valid: false,
        time_valid: true,
    };
    assert!(format!("{r}").contains("75%"));
}
