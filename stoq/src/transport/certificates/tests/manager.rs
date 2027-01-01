// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use std::time::SystemTime;

/// Helper to create a localhost testing manager
async fn test_manager() -> CertificateManager {
    let config = CertificateConfig::localhost_testing(
        "test-node-unit".to_string(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    CertificateManager::new(config)
        .await
        .expect("test: create CertificateManager")
}

/// Generate a self-signed DER certificate for test validation
fn test_self_signed_der() -> (Vec<u8>, Vec<u8>) {
    let cert_key = rcgen::generate_simple_self_signed(vec!["test.local".to_string()])
        .expect("test: generate self-signed");
    let cert_der = cert_key.cert.der().to_vec();
    let key_der = cert_key.key_pair.serialize_der();
    (cert_der, key_der)
}

// -- Item 2.9: Real X.509 parsing in validate_certificate_chain -----------

#[tokio::test]
async fn test_validate_certificate_chain_with_valid_der() {
    let mgr = test_manager().await;
    let (cert_der, _key_der) = test_self_signed_der();

    // In LocalhostTesting mode, all certs are accepted
    let result = mgr
        .validate_certificate_chain(&cert_der)
        .await
        .expect("test: validation should not error");
    assert!(
        result,
        "valid DER certificate should pass in localhost mode"
    );
}

#[tokio::test]
async fn test_validate_certificate_chain_with_garbage_bytes() {
    let mgr = test_manager().await;
    // Garbage bytes should still pass in LocalhostTesting mode
    let result = mgr
        .validate_certificate_chain(&[0xDE, 0xAD, 0xBE, 0xEF])
        .await
        .expect("test: validation should not error in localhost mode");
    assert!(result, "localhost testing mode accepts all certificates");
}

// -- Item 2.10: Certificate persistence to filesystem ---------------------

#[tokio::test]
async fn test_resolve_cache_dir_creates_directory() {
    let dir = CertificateManager::resolve_cache_dir("test-node-persist");
    assert!(dir.is_some(), "cache dir should resolve");
    let path = dir.expect("test: unwrap cache dir");
    assert!(path.exists(), "cache dir should exist on disk");
    // Cleanup
    let _ = std::fs::remove_dir_all(&path);
}

#[tokio::test]
async fn test_persist_and_reload_certificate() {
    // Create a manager that persists
    let node_id = format!("test-persist-{}", std::process::id());
    let config = CertificateConfig::localhost_testing(
        node_id.clone(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    let mgr = CertificateManager::new(config)
        .await
        .expect("test: create manager");

    // Verify certificate was persisted
    let cache_dir =
        CertificateManager::resolve_cache_dir(&node_id).expect("test: resolve cache dir");
    let cert_path = cache_dir.join("cert.der");
    let key_path = cache_dir.join("key.der");
    let meta_path = cache_dir.join("meta.json");
    assert!(cert_path.exists(), "cert.der should be persisted");
    assert!(key_path.exists(), "key.der should be persisted");
    assert!(meta_path.exists(), "meta.json should be persisted");

    // Get fingerprint from first manager
    let fp1 = mgr
        .get_certificate_fingerprint()
        .await
        .expect("test: get fingerprint");

    // Create a second manager with same node_id -- should load from cache
    let config2 = CertificateConfig::localhost_testing(
        node_id.clone(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    let mgr2 = CertificateManager::new(config2)
        .await
        .expect("test: create second manager");
    let fp2 = mgr2
        .get_certificate_fingerprint()
        .await
        .expect("test: get fingerprint from cached");

    assert_eq!(fp1, fp2, "second manager should load the same certificate");

    // Cleanup
    let _ = std::fs::remove_dir_all(&cache_dir);
}

// -- Item 2.11: Graceful degradation on certificate expiry ----------------

#[tokio::test]
async fn test_check_and_degrade_if_expired_valid_cert() {
    let mgr = test_manager().await;
    // Fresh cert should not be expired
    let valid = mgr.check_and_degrade_if_expired().await;
    assert!(valid, "fresh certificate should not trigger degradation");
}

#[tokio::test]
async fn test_check_and_degrade_no_cert() {
    let config = CertificateConfig::localhost_testing(
        "test-degrade-nocert".to_string(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    let mgr = CertificateManager::new(config)
        .await
        .expect("test: create manager");

    // Clear the certificate to simulate missing cert
    *mgr.current_certificate.write().await = None;

    // No cert means Anonymous mode, should return true
    let result = mgr.check_and_degrade_if_expired().await;
    assert!(result, "no cert should not be considered an error");
}

#[tokio::test]
async fn test_check_and_degrade_expired_cert() {
    let mgr = test_manager().await;

    // Manually set cert to expired
    {
        let mut guard = mgr.current_certificate.write().await;
        if let Some(cert) = guard.as_mut() {
            cert.expires_at = SystemTime::now() - Duration::from_secs(3600);
        }
    }

    // Should degrade and regenerate
    let result = mgr.check_and_degrade_if_expired().await;
    assert!(result, "degradation should recover with self-signed cert");

    // Should now have a new valid certificate
    let fp = mgr
        .get_certificate_fingerprint()
        .await
        .expect("test: should have new cert");
    assert!(!fp.is_empty(), "should have a new fingerprint");
}

// -- Item 2.12: Scope-based permission enforcement ------------------------

#[tokio::test]
async fn test_check_peer_permission_localhost_allows_all() {
    let mgr = test_manager().await;
    // In localhost mode, all operations are permitted regardless of cert content
    let allowed = mgr
        .check_peer_permission(&[0x00], "shard_fetch")
        .await
        .expect("test: permission check should not error");
    assert!(allowed, "localhost mode should allow all");
}

#[tokio::test]
async fn test_check_peer_permission_with_no_eku() {
    // NetworkStrategy mode to exercise real parsing
    let (cert_der, _key_der) = test_self_signed_der();

    // Create a NetworkStrategy manager with Anonymous strategy
    use super::super::certificate_strategy::AnonymousCertificateStrategy;
    let strategy = Arc::new(AnonymousCertificateStrategy::new());
    let mgr = CertificateManager::with_strategy(strategy)
        .await
        .expect("test: create strategy manager");

    // Self-signed cert with no EKU should allow all (backward compat)
    let allowed = mgr
        .check_peer_permission(&cert_der, "shard_fetch")
        .await
        .expect("test: permission check should not error");
    assert!(
        allowed,
        "cert without EKU should allow all for backward compat"
    );
}

#[tokio::test]
async fn test_check_peer_permission_invalid_der() {
    use super::super::certificate_strategy::AnonymousCertificateStrategy;
    let strategy = Arc::new(AnonymousCertificateStrategy::new());
    let mgr = CertificateManager::with_strategy(strategy)
        .await
        .expect("test: create strategy manager");

    // Garbage bytes should be denied
    let allowed = mgr
        .check_peer_permission(&[0xDE, 0xAD], "shard_send")
        .await
        .expect("test: permission check should not error");
    assert!(!allowed, "invalid DER should be denied");
}

// -- Stale certificate auto-recovery --------------------------------------

#[tokio::test]
async fn test_stale_cert_auto_recovery() {
    // Create a manager that persists a valid cert
    let node_id = format!("test-stale-{}", std::process::id());
    let config = CertificateConfig::localhost_testing(
        node_id.clone(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    let mgr = CertificateManager::new(config)
        .await
        .expect("test: create manager");

    let fp1 = mgr
        .get_certificate_fingerprint()
        .await
        .expect("test: get fingerprint");

    // Corrupt the key file to simulate a stale/mismatched key
    let cache_dir =
        CertificateManager::resolve_cache_dir(&node_id).expect("test: resolve cache dir");
    let key_path = cache_dir.join("key.der");

    // Write a valid but DIFFERENT key (from a different self-signed cert)
    let other = rcgen::generate_simple_self_signed(vec!["other.local".to_string()])
        .expect("test: generate other cert");
    std::fs::write(&key_path, other.key_pair.serialize_der()).expect("test: write mismatched key");

    // Create a second manager -- should detect mismatch, delete stale
    // files, and regenerate a fresh certificate
    let config2 = CertificateConfig::localhost_testing(
        node_id.clone(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
    );
    let mgr2 = CertificateManager::new(config2)
        .await
        .expect("test: second manager should recover from stale certs");

    let fp2 = mgr2
        .get_certificate_fingerprint()
        .await
        .expect("test: get fingerprint after recovery");

    // The fingerprints must differ because the stale cert was replaced
    assert_ne!(fp1, fp2, "recovered manager should have a new certificate");

    // Cleanup
    let _ = std::fs::remove_dir_all(&cache_dir);
}
