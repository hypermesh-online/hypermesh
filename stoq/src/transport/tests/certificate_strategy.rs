// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[tokio::test]
async fn test_anonymous_strategy() -> Result<()> {
    let strategy = AnonymousCertificateStrategy::new();

    // Anonymous generates ephemeral certs for QUIC TLS
    let cert = strategy.get_certificate().await?;
    assert!(cert.is_some(), "anonymous should generate ephemeral cert");
    let cert = cert.expect("test: anonymous should produce cert");
    assert!(cert.node_id.starts_with("ephemeral-"));

    // Each call produces a unique cert
    let cert2 = strategy
        .get_certificate()
        .await?
        .expect("test: second cert");
    assert_ne!(cert.fingerprint_sha256, cert2.fingerprint_sha256);

    // Anonymous should accept all certificates
    let dummy_cert = create_dummy_cert();
    assert!(strategy.validate_certificate(&dummy_cert).await?);

    // Anonymous doesn't require persistent certificates
    assert!(!strategy.requires_certificate());

    assert_eq!(strategy.strategy_name(), "Anonymous");
    Ok(())
}

#[tokio::test]
async fn test_anonymous_tunnel_strategy() -> Result<()> {
    let strategy = AnonymousCertificateStrategy::for_tunnel("tun-abc".to_string(), 2);

    let cert = strategy.get_certificate().await?;
    assert!(cert.is_some());
    let cert = cert.expect("test: tunnel cert should exist");

    // Tunnel metadata should be embedded
    assert!(cert.node_id.starts_with("ephemeral-"));
    let meta = cert
        .metadata
        .as_ref()
        .expect("tunnel cert should have metadata");
    let meta_str = String::from_utf8_lossy(meta);
    assert!(meta_str.contains("tun-abc"));
    assert!(meta_str.contains("hop2"));

    Ok(())
}

#[tokio::test]
async fn test_authenticated_strategy_labels() -> Result<()> {
    let node_id = "test-node".to_string();
    let cn = "localhost".to_string();
    let addrs = vec![Ipv6Addr::LOCALHOST];

    // All three non-anonymous types create AuthenticatedCertificateStrategy
    let private = NetworkType::P2P.create_strategy(node_id.clone(), cn.clone(), addrs.clone())?;
    assert_eq!(private.strategy_name(), "Private");

    let federated = NetworkType::Federated {
        gateway_url: "gw.test.internal".to_string(),
    }
    .create_strategy(node_id.clone(), cn.clone(), addrs.clone())?;
    assert_eq!(federated.strategy_name(), "Federated");

    let public = NetworkType::Public.create_strategy(node_id.clone(), cn.clone(), addrs.clone())?;
    assert_eq!(public.strategy_name(), "Public");

    // Anonymous is distinct
    let anon = NetworkType::Anonymous.create_strategy(node_id, cn, addrs)?;
    assert_eq!(anon.strategy_name(), "Anonymous");

    Ok(())
}

#[test]
fn test_anonymous_identity_scope() {
    let strategy = AnonymousCertificateStrategy::new();
    let scope = strategy.identity_scope();
    assert_eq!(
        scope.blockchain_scope,
        hypermesh_lib::BlockchainScope::Device
    );
    assert!(!scope.tracked);
}

#[test]
fn test_authenticated_identity_scope() {
    let strategy = AuthenticatedCertificateStrategy::new(
        "quic://trust.hypermesh.online".to_string(),
        "test-node".to_string(),
        "localhost".to_string(),
        vec![Ipv6Addr::LOCALHOST],
        "Public".to_string(),
    );
    let scope = strategy.identity_scope();
    assert_eq!(
        scope.blockchain_scope,
        hypermesh_lib::BlockchainScope::Network
    );
    assert!(scope.tracked);
}

#[tokio::test]
async fn test_extract_node_id_from_certificate() -> Result<()> {
    let strategy = AnonymousCertificateStrategy::new();
    let cert = strategy
        .get_certificate()
        .await?
        .expect("test: anonymous cert should exist");

    // extract_node_id parses X.509 SPKI and BLAKE3-hashes it
    let node_id = cert.extract_node_id();
    assert!(node_id.is_some(), "should extract node_id from valid cert");

    // Two calls on the same cert must return the same NodeId
    let node_id2 = cert.extract_node_id();
    assert_eq!(node_id, node_id2);
    Ok(())
}

// Helper functions for tests
fn create_dummy_cert() -> StoqNodeCertificate {
    let cert_key = rcgen::generate_simple_self_signed(vec!["test".to_string()])
        .expect("test: generate self-signed cert");
    let cert_der = cert_key.cert.der().clone();
    let private_key_der = PrivateKeyDer::try_from(cert_key.key_pair.serialize_der())
        .expect("test: serialize private key");

    let fingerprint = {
        let mut hasher = Sha256::new();
        hasher.update(cert_der.as_ref());
        hasher.finalize().into()
    };

    StoqNodeCertificate {
        node_id: "test-node".to_string(),
        certificate: cert_der,
        private_key: private_key_der,
        issued_at: SystemTime::now(),
        expires_at: SystemTime::now() + Duration::from_secs(3600),
        fingerprint_sha256: fingerprint,
        metadata: None,
    }
}
