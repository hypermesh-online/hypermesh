// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_generate_identity() {
    let id = FalconIdentity::generate();
    assert_eq!(id.public_key.len(), falcon1024::public_key_bytes());
    assert_eq!(id.kyber_public_key.len(), kyber1024::public_key_bytes());
    assert!(!id.node_id.is_empty());
    assert_eq!(id.node_id.len(), 64); // BLAKE3 hex = 64 chars
}

#[test]
fn test_sign_verify_via_trait() {
    let id = FalconIdentity::generate();
    let message = b"test message for FALCON-1024 signing";
    let sig = NodeSigner::sign(&id, message).expect("test: signing");

    let valid = FalconIdentity::verify_signature(&id.public_key, message, &sig)
        .expect("test: verification");
    assert!(valid, "Signature should verify");

    let invalid = FalconIdentity::verify_signature(&id.public_key, b"tampered", &sig)
        .expect("test: verification");
    assert!(!invalid, "Tampered message should fail verification");
}

#[test]
fn test_load_or_create_persists() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let path = dir.path().join("identity");

    let id1 = FalconIdentity::load_or_create(&path).expect("test: create");
    let id2 = FalconIdentity::load_or_create(&path).expect("test: load");

    assert_eq!(id1.node_id, id2.node_id);
    assert_eq!(id1.public_key, id2.public_key);
    assert_eq!(id1.kyber_public_key, id2.kyber_public_key);
}

#[test]
fn test_node_id_is_blake3_of_pubkey() {
    let id = FalconIdentity::generate();
    let expected = blake3::hash(&id.public_key).to_hex().to_string();
    assert_eq!(id.node_id, expected);
}

#[test]
fn test_node_signer_trait_node_id() {
    let id = FalconIdentity::generate();
    assert_eq!(NodeSigner::node_id(&id), id.node_id.as_str());
}

#[test]
fn test_node_signer_trait_pubkey() {
    let id = FalconIdentity::generate();
    assert_eq!(NodeSigner::public_key_bytes(&id), id.public_key.as_slice());
}

#[test]
fn test_kyber_encapsulate_decapsulate() {
    let id = FalconIdentity::generate();

    // Encapsulate using the node's Kyber public key (what a peer would do)
    let pk =
        kyber1024::PublicKey::from_bytes(&id.kyber_public_key).expect("test: valid kyber pubkey");
    let (shared_secret_sender, kem_ciphertext) = kyber1024::encapsulate(&pk);

    // Decapsulate using the trait (what this node does to recover the secret)
    let shared_secret_receiver = id
        .decapsulate(kem_ciphertext.as_bytes())
        .expect("test: decapsulation");

    // Both sides must derive the same shared secret
    assert_eq!(
        shared_secret_sender.as_bytes(),
        shared_secret_receiver.as_slice()
    );
}

#[test]
fn test_node_encryptor_trait() {
    let id = FalconIdentity::generate();
    assert_eq!(
        NodeEncryptor::encryption_public_key(&id),
        id.kyber_public_key.as_slice()
    );
}

#[test]
fn test_key_rotation_creates_valid_entry() {
    let id = FalconIdentity::generate();
    let (entry, new_id) = id
        .rotate_keys(42, KeyRotationReason::Scheduled)
        .expect("test: rotate_keys");

    assert_eq!(
        entry.old_pubkey_hash,
        *blake3::hash(&id.public_key).as_bytes()
    );
    assert_eq!(entry.new_pubkey, new_id.public_key);
    assert_eq!(entry.new_kyber_pubkey, new_id.kyber_public_key);
    assert_eq!(entry.block_index, 42);
    assert_eq!(entry.reason, KeyRotationReason::Scheduled);
    assert!(!entry.rotation_signature.is_empty());
    // New identity has different keys
    assert_ne!(id.public_key, new_id.public_key);
    assert_ne!(id.kyber_public_key, new_id.kyber_public_key);
}

#[test]
fn test_rotation_signature_verification() {
    let id = FalconIdentity::generate();
    let (entry, _new_id) = id
        .rotate_keys(100, KeyRotationReason::Upgrade)
        .expect("test: rotate_keys");

    // Manually verify the signature using the old pubkey
    let mut message = Vec::new();
    message.extend_from_slice(&entry.old_pubkey_hash);
    message.extend_from_slice(&entry.new_pubkey);
    message.extend_from_slice(&entry.new_kyber_pubkey);
    message.extend_from_slice(&100u64.to_le_bytes());

    let valid =
        FalconIdentity::verify_signature(&id.public_key, &message, &entry.rotation_signature)
            .expect("test: verify_signature");
    assert!(valid, "Rotation signature should verify with old pubkey");
}

#[test]
fn test_verify_rotation_chain_single() {
    let id = FalconIdentity::generate();
    let (entry, _new_id) = id
        .rotate_keys(1, KeyRotationReason::Scheduled)
        .expect("test: rotate_keys");

    let valid = FalconIdentity::verify_rotation_chain(&id.public_key, &[entry])
        .expect("test: verify_rotation_chain");
    assert!(valid, "Single-rotation chain should verify");
}

#[test]
fn test_verify_rotation_chain_multiple() {
    let id0 = FalconIdentity::generate();
    let (entry1, id1) = id0
        .rotate_keys(1, KeyRotationReason::Scheduled)
        .expect("test: rotate 1");
    let (entry2, id2) = id1
        .rotate_keys(5, KeyRotationReason::Upgrade)
        .expect("test: rotate 2");
    let (entry3, _id3) = id2
        .rotate_keys(10, KeyRotationReason::Scheduled)
        .expect("test: rotate 3");

    let valid = FalconIdentity::verify_rotation_chain(&id0.public_key, &[entry1, entry2, entry3])
        .expect("test: verify_rotation_chain");
    assert!(valid, "Three-rotation chain should verify");
}

#[test]
fn test_verify_rotation_chain_tampered() {
    let id0 = FalconIdentity::generate();
    let (entry1, id1) = id0
        .rotate_keys(1, KeyRotationReason::Scheduled)
        .expect("test: rotate 1");
    let (mut entry2, _id2) = id1
        .rotate_keys(5, KeyRotationReason::Upgrade)
        .expect("test: rotate 2");

    // Tamper with the second entry's new pubkey
    if let Some(byte) = entry2.new_pubkey.get_mut(0) {
        *byte ^= 0xFF;
    }

    let valid = FalconIdentity::verify_rotation_chain(&id0.public_key, &[entry1, entry2])
        .expect("test: verify_rotation_chain");
    assert!(!valid, "Tampered chain should fail verification");
}

#[test]
fn test_load_or_create_upgrades_falcon_only() {
    // Simulate an existing FALCON-only identity (no Kyber keys on disk)
    let dir = tempfile::tempdir().expect("test: tempdir");
    let path = dir.path().join("identity");

    // Create FALCON-only identity manually
    let id1 = FalconIdentity::generate();
    std::fs::create_dir_all(&path).expect("test: mkdir");
    std::fs::write(path.join("falcon_pubkey.der"), &id1.public_key).expect("test: write pk");
    std::fs::write(path.join("falcon_secretkey.der"), &id1.secret_key).expect("test: write sk");
    // Deliberately NOT writing kyber keys

    // load_or_create should generate Kyber keys on upgrade
    let id2 = FalconIdentity::load_or_create(&path).expect("test: upgrade");
    assert_eq!(id2.node_id, id1.node_id); // Same FALCON identity
    assert_eq!(id2.kyber_public_key.len(), kyber1024::public_key_bytes());

    // Subsequent load should return same Kyber keys
    let id3 = FalconIdentity::load_or_create(&path).expect("test: reload");
    assert_eq!(id3.kyber_public_key, id2.kyber_public_key);
}
