// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[tokio::test]
async fn test_post_quantum_crypto_initialization() {
    let pqc = PostQuantumCrypto::new().expect("test: creation");

    // Verify quantum resistance validation
    assert!(pqc
        .validate_quantum_resistance(&PQCAlgorithm::Falcon1024)
        .expect("test: expected success"));
    assert!(pqc
        .validate_quantum_resistance(&PQCAlgorithm::Kyber1024)
        .expect("test: expected success"));
}

#[tokio::test]
async fn test_falcon_keypair_generation() {
    let pqc = PostQuantumCrypto::new().expect("test: creation");

    let ca_keypair = pqc
        .generate_ca_keypair("test-ca")
        .await
        .expect("test: async operation");
    assert_eq!(ca_keypair.key_usage, KeyUsage::CertificateAuthority);
    assert_eq!(ca_keypair.ca_id, Some("test-ca".to_string()));

    let asset_keypair = pqc
        .generate_asset_keypair()
        .await
        .expect("test: async operation");
    assert_eq!(asset_keypair.key_usage, KeyUsage::AssetAuthentication);
}

#[tokio::test]
async fn test_falcon_sign_verify() {
    let pqc = PostQuantumCrypto::new().expect("test: creation");
    let keypair = pqc
        .generate_ca_keypair("test-ca")
        .await
        .expect("test: async operation");

    let test_data = b"Hello, Post-Quantum World!";
    let signature = pqc
        .sign_with_falcon(test_data, &keypair.private_key)
        .await
        .expect("test: expected success");

    let is_valid = pqc
        .verify_falcon_signature(test_data, &signature, &keypair.public_key)
        .await
        .expect("test: expected success");

    assert!(is_valid);

    // Test with tampered data
    let tampered_data = b"Hello, Tampered World!";
    let is_invalid = pqc
        .verify_falcon_signature(tampered_data, &signature, &keypair.public_key)
        .await
        .expect("test: expected success");

    assert!(!is_invalid);
}

#[tokio::test]
async fn test_kyber_encrypt_decrypt() {
    let pqc = PostQuantumCrypto::new().expect("test: creation");
    let keypair = pqc
        .generate_encryption_keypair()
        .await
        .expect("test: async operation");

    let test_data = b"Secret quantum-resistant message";
    let ciphertext = pqc
        .encrypt_with_kyber(test_data, &keypair.public_key)
        .await
        .expect("test: expected success");

    let decrypted = pqc
        .decrypt_with_kyber(&ciphertext, &keypair.private_key)
        .await
        .expect("test: expected success");

    assert_eq!(test_data, decrypted.as_slice());
}

#[tokio::test]
async fn test_algorithm_info() {
    let pqc = PostQuantumCrypto::new().expect("test: creation");

    let falcon_info = pqc.get_algorithm_info(&PQCAlgorithm::Falcon1024);
    assert!(falcon_info.contains("FALCON-1024"));
    assert!(falcon_info.contains("Lattice-based"));

    let kyber_info = pqc.get_algorithm_info(&PQCAlgorithm::Kyber1024);
    assert!(kyber_info.contains("Kyber-1024"));
    assert!(kyber_info.contains("NIST PQC"));
}
