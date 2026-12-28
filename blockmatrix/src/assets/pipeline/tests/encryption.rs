// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_kyber_keypair_generation() {
    let encryptor = Encryptor::default();
    let kp = encryptor
        .generate_keypair()
        .expect("test: keypair generation");

    assert_eq!(
        kp.public_key.len(),
        kyber1024::public_key_bytes(),
        "public key size"
    );
    assert_eq!(
        kp.secret_key.len(),
        kyber1024::secret_key_bytes(),
        "secret key size"
    );
}

#[test]
fn test_kyber_encrypt_decrypt_roundtrip() {
    let encryptor = Encryptor::default();
    let kp = encryptor
        .generate_keypair()
        .expect("test: keypair generation");
    let data = b"Hello, World! This is a quantum-resistant test message.";

    let (encrypted, stats) = encryptor
        .encrypt(data, &kp.public_key)
        .expect("test: encryption");

    assert!(stats.quantum_resistant);
    assert_eq!(stats.original_size, data.len());
    assert!(
        stats.encrypted_size > data.len(),
        "ciphertext includes auth tag"
    );
    assert!(stats.throughput_mbps > 0.0);
    assert_eq!(encrypted.original_size, data.len());
    assert!(!encrypted.ciphertext_kem.is_empty());
    assert_eq!(encrypted.nonce.len(), 12);

    let decrypted = encryptor
        .decrypt(&encrypted, &kp.secret_key)
        .expect("test: decryption");
    assert_eq!(decrypted, data);
}

#[test]
fn test_wrong_secret_key_fails() {
    let encryptor = Encryptor::default();
    let kp1 = encryptor.generate_keypair().expect("test: keypair 1");
    let kp2 = encryptor.generate_keypair().expect("test: keypair 2");
    let data = b"Secret message";

    let (encrypted, _) = encryptor
        .encrypt(data, &kp1.public_key)
        .expect("test: encryption");

    let result = encryptor.decrypt(&encrypted, &kp2.secret_key);
    assert!(result.is_err(), "decryption with wrong key must fail");
}

#[test]
fn test_large_blob_encrypt_decrypt() {
    let encryptor = Encryptor::default();
    let kp = encryptor
        .generate_keypair()
        .expect("test: keypair generation");

    // 1 MB blob
    let data = vec![0xABu8; 1024 * 1024];

    let (encrypted, stats) = encryptor
        .encrypt(&data, &kp.public_key)
        .expect("test: large encryption");

    assert_eq!(stats.original_size, 1024 * 1024);
    assert!(stats.encrypted_size > 1024 * 1024);

    let decrypted = encryptor
        .decrypt(&encrypted, &kp.secret_key)
        .expect("test: large decryption");
    assert_eq!(decrypted, data);
}

#[test]
fn test_aes_fallback_encrypt_decrypt() {
    let config = EncryptionConfig {
        quantum_resistant: false,
        ..Default::default()
    };
    let encryptor = Encryptor::new(config);
    let key = encryptor
        .generate_aes_key()
        .expect("test: AES key generation");

    assert_eq!(key.key.len(), 32);
    assert_eq!(key.nonce.len(), 12);

    let data = b"Fallback AES-256-GCM test data";
    let (encrypted, stats) = encryptor
        .encrypt_aes(data, &key)
        .expect("test: AES encryption");

    assert!(!stats.quantum_resistant);
    assert!(encrypted.ciphertext.len() > data.len());

    let decrypted = encryptor
        .decrypt_aes(&encrypted, &key)
        .expect("test: AES decryption");
    assert_eq!(decrypted, data);
}

#[test]
fn test_encryption_stats_accuracy() {
    let encryptor = Encryptor::default();
    let kp = encryptor
        .generate_keypair()
        .expect("test: keypair generation");

    let data = vec![0u8; 100_000];
    let (_, stats) = encryptor
        .encrypt(&data, &kp.public_key)
        .expect("test: encryption");

    assert_eq!(stats.original_size, 100_000);
    assert!(stats.encrypted_size > 100_000, "auth tag adds bytes");
    assert!(stats.throughput_mbps > 0.0);
    assert!(stats.quantum_resistant);
}

// ── Per-segment encryption tests ─────────────────────────────────────

#[test]
fn test_segment_encrypt_decrypt_roundtrip() {
    let encryptor = Encryptor::default();
    let master_key = [42u8; 32];
    let data = b"Hello, segment encryption! This tests per-segment AES-GCM.";

    let (encrypted, stats) = encryptor
        .encrypt_segment(data, &master_key, 0)
        .expect("test: encrypt segment");
    assert_ne!(encrypted, data);
    assert!(stats.quantum_resistant);

    let decrypted = encryptor
        .decrypt_segment(&encrypted, &master_key, 0)
        .expect("test: decrypt segment");
    assert_eq!(decrypted, data);
}

#[test]
fn test_segment_encrypt_different_indices_produce_different_ciphertext() {
    let encryptor = Encryptor::default();
    let master_key = [42u8; 32];
    let data = b"Same data, different segment indices";

    let (encrypted_0, _) = encryptor
        .encrypt_segment(data, &master_key, 0)
        .expect("test: encrypt seg 0");
    let (encrypted_1, _) = encryptor
        .encrypt_segment(data, &master_key, 1)
        .expect("test: encrypt seg 1");

    assert_ne!(
        encrypted_0, encrypted_1,
        "Different indices must produce different ciphertext"
    );
}

#[test]
fn test_segment_decrypt_wrong_index_fails() {
    let encryptor = Encryptor::default();
    let master_key = [42u8; 32];
    let data = b"Encrypted with index 0, decrypted with index 1";

    let (encrypted, _) = encryptor
        .encrypt_segment(data, &master_key, 0)
        .expect("test: encrypt");

    let result = encryptor.decrypt_segment(&encrypted, &master_key, 1);
    assert!(result.is_err(), "Wrong index must fail decryption");
}

#[test]
fn test_segment_encrypt_deterministic() {
    let encryptor = Encryptor::default();
    let master_key = [42u8; 32];
    let data = b"Deterministic encryption test";

    let (encrypted_1, _) = encryptor
        .encrypt_segment(data, &master_key, 5)
        .expect("test: encrypt 1");
    let (encrypted_2, _) = encryptor
        .encrypt_segment(data, &master_key, 5)
        .expect("test: encrypt 2");

    assert_eq!(
        encrypted_1, encrypted_2,
        "Same input+key+index must produce same ciphertext"
    );
}

#[test]
fn test_kyber_kem_to_segment_encryption_flow() {
    use crate::assets::pipeline::key_derivation::derive_master_key;

    let encryptor = Encryptor::default();

    // Generate Kyber keypair
    let _keypair = encryptor.generate_keypair().expect("test: keypair");

    // Simulate KEM: use a fixed shared secret for deterministic test
    let fake_shared_secret = [0xABu8; 32];
    let master_key = derive_master_key(&fake_shared_secret);

    // Encrypt 3 segments
    let data_0 = b"Segment zero data content here";
    let data_1 = b"Segment one has different data";
    let data_2 = b"Final segment with more content";

    let (enc_0, _) = encryptor
        .encrypt_segment(data_0, &master_key, 0)
        .expect("test: seg 0");
    let (enc_1, _) = encryptor
        .encrypt_segment(data_1, &master_key, 1)
        .expect("test: seg 1");
    let (enc_2, _) = encryptor
        .encrypt_segment(data_2, &master_key, 2)
        .expect("test: seg 2");

    // Decrypt in any order (random access)
    let dec_2 = encryptor
        .decrypt_segment(&enc_2, &master_key, 2)
        .expect("test: dec 2");
    let dec_0 = encryptor
        .decrypt_segment(&enc_0, &master_key, 0)
        .expect("test: dec 0");
    let dec_1 = encryptor
        .decrypt_segment(&enc_1, &master_key, 1)
        .expect("test: dec 1");

    assert_eq!(dec_0, data_0);
    assert_eq!(dec_1, data_1);
    assert_eq!(dec_2, data_2);
}
