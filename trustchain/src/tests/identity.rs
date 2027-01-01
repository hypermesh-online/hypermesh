// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_generate_identity() {
    let id = FalconIdentity::generate();
    assert_eq!(id.public_key.len(), sign::PUBLIC);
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
fn a_changed_key_is_kept_and_the_old_one_is_gone() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let folder = dir.path();
    assert!(FalconIdentity::change_key(folder, Algorithm::Falcon1024).is_err());
    let old = FalconIdentity::load_or_create(folder).expect("test: create");
    let old_secret = std::fs::read(folder.join(FIRST_SECRET)).expect("test: old secret");

    let new = FalconIdentity::change_key(folder, Algorithm::Falcon1024).expect("test: change");
    assert_eq!(new.node_id, old.node_id);
    assert_eq!(new.kyber_public_key, old.kyber_public_key);
    assert!(sign::follows(&new.public_key, &old.public_key));
    assert_ne!(new.secret_key_bytes(), old.secret_key_bytes());
    assert!(!folder.join(FIRST_SECRET).exists());
    let signature = NodeSigner::sign(&new, b"now").expect("test: sign");
    assert!(sign::is_signed(&new.public_key, b"now", &signature));
    let public = public_keys(folder).expect("test: public keys");
    assert_eq!(
        public,
        (new.public_key.clone(), new.kyber_public_key.clone())
    );

    // Stopped between the new key and the end of the old one.
    std::fs::write(folder.join(FIRST_SECRET), old_secret).expect("test: write");
    let again = FalconIdentity::load_or_create(folder).expect("test: load");
    assert_eq!(again.public_key, new.public_key);
    assert!(!folder.join(FIRST_SECRET).exists());

    let third = FalconIdentity::change_key(folder, Algorithm::Falcon1024).expect("test: change");
    let steps = sign::changes(&third.public_key);
    let entry = KeyRotationEntry::of(&steps[1], &third.kyber_public_key, 7);
    assert_eq!(
        entry.old_pubkey_hash,
        *blake3::hash(&new.public_key).as_bytes()
    );
    assert_eq!(entry.new_pubkey, third.public_key);
    assert_eq!(entry.reason, KeyRotationReason::Scheduled);
}

#[test]
fn a_damaged_key_is_an_error_and_not_a_new_node() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let folder = dir.path();
    FalconIdentity::load_or_create(folder).expect("test: create");
    let other = FalconIdentity::generate();
    std::fs::write(folder.join(FIRST_PUBLIC), &other.public_key).expect("test: write");
    assert!(FalconIdentity::load_or_create(folder).is_err());
    std::fs::write(folder.join(CHANGED), b"no key").expect("test: write");
    assert!(FalconIdentity::load_or_create(folder).is_err());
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
    std::fs::write(path.join("falcon_secretkey.der"), id1.secret_key_bytes())
        .expect("test: write sk");
    // Deliberately NOT writing kyber keys

    // load_or_create should generate Kyber keys on upgrade
    let id2 = FalconIdentity::load_or_create(&path).expect("test: upgrade");
    assert_eq!(id2.node_id, id1.node_id); // Same FALCON identity
    assert_eq!(id2.kyber_public_key.len(), kyber1024::public_key_bytes());

    // Subsequent load should return same Kyber keys
    let id3 = FalconIdentity::load_or_create(&path).expect("test: reload");
    assert_eq!(id3.kyber_public_key, id2.kyber_public_key);
}
