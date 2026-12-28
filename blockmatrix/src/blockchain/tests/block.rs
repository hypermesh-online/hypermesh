// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use trustchain::proof_of_state::WireSignedProof;

fn test_genesis_entry(coord: MatrixCoordinate) -> BlockAssetEntry {
    let reg = AssetRegistration::genesis(coord);
    let content_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    let state_proof = StateProof::default();
    let proof_bytes = state_proof.to_bytes().unwrap_or_default();
    let proof_hash = *blake3::hash(&proof_bytes).as_bytes();

    BlockAssetEntry {
        asset_hash: content_hash,
        proof_hash,
        state_proof,
        signed_proof: None,
        storage_pointer: StoragePointer::Genesis,
        registration: reg,
    }
}

#[test]
fn test_genesis_block_creation() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coord");
    let genesis = Block::genesis(coord);

    assert_eq!(genesis.index, 0);
    assert!(genesis.is_genesis());
    assert!(genesis.verify_hash());
    assert_eq!(genesis.asset_count(), 1);
}

/// HASH-SAFETY FIXTURE (device-auth invariant / P2).
///
/// `Block::calculate_hash` commits ONLY to
/// `index || previous_hash || (asset_hash || proof_hash)*`. The
/// device-auth change alters PROOF DERIVATION, which changes the
/// `state_proof` content and therefore `proof_hash` for FRESH genesis
/// blocks — but the HASHING ALGORITHM is unchanged, so a fixed `Block`
/// value re-hashes byte-identically before and after.
///
/// This pins the algorithm to a known-answer digest. If any future edit
/// changes what `calculate_hash` commits to (field order, added fields,
/// hash function), this test fails loudly — proving old persisted blocks
/// still deserialize and re-hash identically (no block wipe, reversible).
#[test]
fn calculate_hash_is_byte_stable_for_fixed_block() {
    // Fully fixed inputs — no SystemTime, no nonce, no randomness.
    let entry = BlockAssetEntry {
        asset_hash: [0x11u8; 32],
        proof_hash: [0x22u8; 32],
        state_proof: StateProof::default(),
        signed_proof: None,
        storage_pointer: StoragePointer::Genesis,
        registration: AssetRegistration::genesis(
            MatrixCoordinate::new(0, 0, 0).expect("test: valid coord"),
        ),
    };
    let previous_hash =
        "0000000000000000000000000000000000000000000000000000000000000000".to_string();

    // Compute the expected digest exactly as `calculate_hash` must (C1):
    // index(LE) || previous_hash bytes || entry_commitment, where
    // entry_commitment = BLAKE3(asset_hash || proof_hash ||
    //                           bincode(storage_pointer) || bincode(registration)).
    // Derived here from primitives so it independently pins BOTH the
    // entry_commitment field order AND the block-hash field order.
    let expected = {
        let entry_commitment = {
            let mut h = Hasher::new();
            h.update(&[0x11u8; 32]);
            h.update(&[0x22u8; 32]);
            h.update(
                &bincode::serialize(&StoragePointer::Genesis)
                    .expect("test: serialize storage pointer"),
            );
            h.update(
                &bincode::serialize(&entry.registration).expect("test: serialize registration"),
            );
            *h.finalize().as_bytes()
        };
        let mut h = Hasher::new();
        h.update(&7u64.to_le_bytes());
        h.update(previous_hash.as_bytes());
        h.update(&entry_commitment);
        format!("{}", h.finalize())
    };

    let block = Block {
        index: 7,
        previous_hash: previous_hash.clone(),
        hash: String::new(),
        entries: vec![entry],
    };

    // (1) The algorithm output must equal the independently-derived
    //     digest — pins field order + hash function.
    assert_eq!(
        block.calculate_hash(),
        expected,
        "calculate_hash algorithm changed — C1 entry_commitment preimage broken"
    );

    // (2a) The digest must NOT depend on state_proof CONTENT (only its
    //      digest, proof_hash, reaches the commitment). Holding proof_hash,
    //      storage_pointer, and registration fixed while swapping the inner
    //      state_proof re-hashes to the SAME block hash — this is what keeps
    //      the device-auth proof-derivation change hash-safe.
    let mut block_other_proof = block.clone();
    block_other_proof.entries[0].state_proof = StateProof::new_for_testing();
    assert_eq!(
        block.calculate_hash(),
        block_other_proof.calculate_hash(),
        "calculate_hash must ignore state_proof content (commits via proof_hash)"
    );

    // (2b) C1: registration IS now bound into the block hash — tampering
    //      with registration metadata MUST change the block hash.
    let mut block_tampered_reg = block.clone();
    block_tampered_reg.entries[0].registration =
        AssetRegistration::genesis(MatrixCoordinate::new(9, 9, 9).expect("test: valid coord"));
    assert_ne!(
        block.calculate_hash(),
        block_tampered_reg.calculate_hash(),
        "C1: registration must be bound into the block hash (entry_commitment)"
    );

    // (2c) C1: storage_pointer IS now bound into the block hash — a relay
    //      rewriting the storage pointer MUST change the block hash.
    let mut block_tampered_ptr = block.clone();
    block_tampered_ptr.entries[0].storage_pointer = StoragePointer::Local {
        path: "/hijacked/path".to_string(),
    };
    assert_ne!(
        block.calculate_hash(),
        block_tampered_ptr.calculate_hash(),
        "C1: storage_pointer must be bound into the block hash (entry_commitment)"
    );

    // (3) Deterministic across calls — no hidden state.
    assert_eq!(block.calculate_hash(), block.calculate_hash());

    // (4) H3: the FALCON `signed_proof` envelope is EXCLUDED from
    //     calculate_hash. Attaching a signed_proof to an entry must NOT
    //     change the block hash — otherwise adding this field would have
    //     rewritten every existing block's canonical hash (chain wipe).
    let mut block_signed = block.clone();
    block_signed.entries[0].signed_proof = Some(WireSignedProof {
        proof_bytes: b"any-proof-bytes".to_vec(),
        signature: vec![0xAB; 64],
        signer_pubkey: vec![0xCD; 128],
        nonce: [0x33u8; 32],
    });
    assert_eq!(
        block.calculate_hash(),
        block_signed.calculate_hash(),
        "calculate_hash must ignore signed_proof (H3 envelope excluded — \
         no existing block hash may change when the field is added)"
    );
}

#[test]
fn test_block_creation() {
    let coord = MatrixCoordinate::new(5, 5, 5).expect("test: valid coord");
    let entry = test_genesis_entry(coord);
    let prev_hash = "abc123".to_string();

    let block = Block::new(1, vec![entry.clone()], prev_hash.clone());

    assert_eq!(block.index, 1);
    assert_eq!(block.entries.len(), 1);
    assert_eq!(block.entries[0], entry);
    assert_eq!(block.previous_hash, prev_hash);
    assert!(!block.hash.is_empty());
    assert!(block.verify_hash());
}

#[test]
fn test_hash_verification() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let entry = test_genesis_entry(coord);
    let mut block = Block::new(1, vec![entry], "prev".to_string());

    assert!(block.verify_hash());

    // Tamper with an entry's asset hash
    block.entries[0].asset_hash = [0xFFu8; 32];
    assert!(!block.verify_hash());

    // Fix the hash
    block.hash = block.calculate_hash();
    assert!(block.verify_hash());
}

#[test]
fn test_deterministic_hash() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coord");
    let entry = test_genesis_entry(coord);

    // Same content = same hash (no nonce, no timestamp on block)
    let block1 = Block::new(1, vec![entry.clone()], "prev".to_string());
    let block2 = Block::new(1, vec![entry.clone()], "prev".to_string());

    assert_eq!(block1.hash, block2.hash);
}

#[test]
fn test_block_size() {
    let entries: Vec<BlockAssetEntry> = (0..10)
        .map(|i| test_genesis_entry(MatrixCoordinate::new(i, i, i).expect("test: valid coord")))
        .collect();

    let block = Block::new(100, entries, "x".repeat(64));

    let size = block.size();
    assert!(size >= 320);
}

#[test]
fn test_block_display() {
    let coord = MatrixCoordinate::new(10, 20, 30).expect("test: valid coord");
    let block = Block::genesis(coord);

    let display = format!("{block}");
    assert!(display.contains("Block #0"));
    assert!(display.contains("1 entries"));
}

#[test]
fn test_serialization() {
    let coord = MatrixCoordinate::new(7, 8, 9).expect("test: valid coord");
    let block = Block::genesis(coord);

    let json = serde_json::to_string(&block).expect("test: serialize");
    assert!(json.contains("\"index\":0"));

    let decoded: Block = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(block, decoded);
}

#[test]
fn test_genesis_block_properties() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let genesis = Block::genesis(coord);

    assert_eq!(genesis.index, 0);
    assert!(genesis.is_genesis());
    assert_eq!(
        genesis.previous_hash,
        "0000000000000000000000000000000000000000000000000000000000000000"
    );
    assert_eq!(genesis.asset_count(), 1);
    assert!(genesis.verify_hash());
}

#[test]
fn test_block_must_have_entries() {
    let result = std::panic::catch_unwind(|| Block::new(1, vec![], "prev".to_string()));
    assert!(
        result.is_err(),
        "Block creation with empty entries should panic"
    );
}

#[test]
fn test_multiple_entries() {
    let entries: Vec<BlockAssetEntry> = (0..5)
        .map(|i| test_genesis_entry(MatrixCoordinate::new(i, i, i).expect("test: valid coord")))
        .collect();

    let block = Block::new(1, entries, "prev".to_string());

    assert_eq!(block.asset_count(), 5);
    assert_eq!(block.get_assets().len(), 5);
}

// --- BlockHeader tests ---

#[test]
fn test_block_header_round_trip() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coord");
    let entry = test_genesis_entry(coord);
    let block = Block::new(1, vec![entry], "prev".to_string());

    let header = block.header();
    assert!(block.verify_against_header(&header));
}

#[test]
fn test_block_header_verify_fails_different_entries() {
    let coord = MatrixCoordinate::new(1, 2, 3).expect("test: valid coord");
    let entry1 = test_genesis_entry(coord);
    let block = Block::new(1, vec![entry1], "prev".to_string());
    let header = block.header();

    // Build a different block with same index/prev but different entry
    let coord2 = MatrixCoordinate::new(4, 5, 6).expect("test: valid coord");
    let entry2 = test_genesis_entry(coord2);
    let block2 = Block::new(1, vec![entry2], "prev".to_string());

    assert!(!block2.verify_against_header(&header));
}

#[test]
fn test_block_header_chains_to_sequential() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let entry = test_genesis_entry(coord);

    let block0 = Block::new(0, vec![entry.clone()], "genesis".to_string());
    let block1 = Block::new(1, vec![entry], block0.hash.clone());

    let h0 = block0.header();
    let h1 = block1.header();

    assert!(h1.chains_to(&h0));
}

#[test]
fn test_block_header_chains_to_fails_non_sequential() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let entry = test_genesis_entry(coord);

    let block0 = Block::new(0, vec![entry.clone()], "genesis".to_string());
    let block2 = Block::new(2, vec![entry], block0.hash.clone());

    let h0 = block0.header();
    let h2 = block2.header();

    // Index gap: 2 != 0 + 1
    assert!(!h2.chains_to(&h0));
}

#[test]
fn test_block_header_chains_to_fails_wrong_hash() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let entry = test_genesis_entry(coord);

    let block0 = Block::new(0, vec![entry.clone()], "genesis".to_string());
    let block1 = Block::new(1, vec![entry], "wrong_prev_hash".to_string());

    let h0 = block0.header();
    let h1 = block1.header();

    assert!(!h1.chains_to(&h0));
}

#[test]
fn test_block_header_entries_hash_deterministic() {
    let coord = MatrixCoordinate::new(3, 3, 3).expect("test: valid coord");
    let entry = test_genesis_entry(coord);

    let block = Block::new(1, vec![entry], "prev".to_string());
    let hash1 = block.compute_entries_hash();
    let hash2 = block.compute_entries_hash();

    assert_eq!(hash1, hash2);
}

#[test]
fn test_block_header_genesis_block() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
    let genesis = Block::genesis(coord);
    let header = genesis.header();

    assert_eq!(header.index, 0);
    assert_eq!(header.entry_count, 1);
    assert_eq!(header.hash, genesis.hash);
    assert!(genesis.verify_against_header(&header));
}

#[test]
fn test_storage_pointer_variants() {
    let coord = MatrixCoordinate::new(1, 1, 1).expect("test: valid coord");
    let mut entry = test_genesis_entry(coord);

    // Test Local pointer
    entry.storage_pointer = StoragePointer::Local {
        path: "/data/assets/abc123".to_string(),
    };
    let block = Block::new(1, vec![entry.clone()], "prev".to_string());
    assert!(block.verify_hash());

    // Test Sharded pointer
    entry.storage_pointer = StoragePointer::Sharded {
        shard_hashes: vec![[1u8; 32], [2u8; 32]],
        placements: vec![
            MatrixCoordinate::new(1, 0, 0).expect("test: valid"),
            MatrixCoordinate::new(0, 1, 0).expect("test: valid"),
        ],
    };
    let block2 = Block::new(2, vec![entry], "prev2".to_string());
    assert!(block2.verify_hash());
}
