// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::config::CTConfig;
use tempfile::TempDir;

async fn create_test_ct() -> (CertificateTransparency, TempDir) {
    let temp_dir = TempDir::new().expect("test: temp dir creation");
    let mut config = CTConfig::testing(); // Use testing config with port 0
    config.storage_path = temp_dir
        .path()
        .to_str()
        .expect("test: expected success")
        .to_string();

    let ct = CertificateTransparency::new(config)
        .await
        .expect("test: async operation");
    (ct, temp_dir)
}

#[tokio::test]
async fn test_certificate_logging() {
    let (ct, _temp_dir) = create_test_ct().await;

    let test_cert = b"test certificate data";
    let sct = ct
        .log_certificate(test_cert)
        .await
        .expect("test: async operation");

    assert_eq!(sct.version, 1);
    assert!(!sct.signature.is_empty());
}

#[tokio::test]
async fn test_certificate_verification() {
    let (ct, _temp_dir) = create_test_ct().await;

    let test_cert = b"test certificate data";
    ct.log_certificate(test_cert)
        .await
        .expect("test: async operation");

    let is_verified = ct
        .verify_certificate_in_logs(test_cert)
        .await
        .expect("test: async operation");
    assert!(is_verified);

    let not_logged_cert = b"not logged certificate";
    let is_not_verified = ct
        .verify_certificate_in_logs(not_logged_cert)
        .await
        .expect("test: expected success");
    assert!(!is_not_verified);
}

#[tokio::test]
async fn test_inclusion_proof() {
    let (ct, _temp_dir) = create_test_ct().await;

    let test_cert = b"test certificate for inclusion proof";
    ct.log_certificate(test_cert)
        .await
        .expect("test: async operation");

    let proof = ct
        .get_inclusion_proof(test_cert)
        .await
        .expect("test: async operation");
    assert_eq!(proof.log_id, ct.log_id);
    assert_eq!(proof.sequence_number, 0); // First entry
}

#[tokio::test]
async fn test_log_stats() {
    let (ct, _temp_dir) = create_test_ct().await;

    let test_cert = b"test certificate for stats";
    ct.log_certificate(test_cert)
        .await
        .expect("test: async operation");

    let stats = ct.get_log_stats().await.expect("test: async operation");
    assert_eq!(stats.total_entries, 1);
    assert_eq!(stats.shard_count, 1);
}

#[tokio::test]
async fn test_get_entries_range() {
    let (ct, _temp_dir) = create_test_ct().await;

    // Log multiple certificates
    for i in 0..5 {
        let cert_data = format!("test certificate {i}");
        ct.log_certificate(cert_data.as_bytes())
            .await
            .expect("test: async operation");
    }

    let entries = ct.get_entries(0, 3).await.expect("test: async operation");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].sequence_number, 0);
    assert_eq!(entries[2].sequence_number, 2);
}
