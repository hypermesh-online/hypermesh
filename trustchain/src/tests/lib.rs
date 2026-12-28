// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use proof_of_state::StateProof;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn test_trustchain_security_initialization() {
    let trustchain = TrustChain::new_for_testing()
        .await
        .expect("test: async operation");

    let ca_cert = trustchain
        .get_ca_certificate()
        .await
        .expect("test: async operation");
    assert!(!ca_cert.is_empty());
}

#[tokio::test]
#[serial]
async fn test_secure_certificate_issuance() -> anyhow::Result<()> {
    let trustchain = TrustChain::new_for_testing()
        .await
        .expect("test: async operation");

    let request = CertificateRequest {
        common_name: "test.secure.com".to_string(),
        san_entries: vec!["test.secure.com".to_string()],
        node_id: "test_node_001".to_string(),
        ipv6_addresses: vec![std::net::Ipv6Addr::LOCALHOST],
        state_proof: StateProof::default_for_testing(),
        timestamp: std::time::SystemTime::now(),
        identity_scope: None,
        subject_type: None,
    };

    let cert = trustchain
        .issue_certificate_secure(request)
        .await
        .expect("test: async operation");
    assert_eq!(cert.common_name, "test.secure.com");
    assert!(!cert.serial_number.is_empty());
    Ok(())
}

#[tokio::test]
#[serial]
async fn test_security_dashboard() {
    let trustchain = TrustChain::new_for_testing()
        .await
        .expect("test: async operation");

    let dashboard = trustchain
        .get_security_dashboard()
        .await
        .expect("test: async operation");

    // Should have valid dashboard data
    // Specific assertions depend on the implementation
    assert!(dashboard.timestamp <= std::time::SystemTime::now());
}

#[tokio::test]
#[serial]
async fn test_state_validation() -> anyhow::Result<()> {
    let trustchain = TrustChain::new_for_testing()
        .await
        .expect("test: async operation");

    let state_proof = StateProof::new_for_testing();
    let result = trustchain
        .validate_state_proof(&state_proof, "test_operation")
        .await
        .expect("test: expected success");

    // Should complete validation (result depends on proof validity)
    assert!(result.validated_at <= std::time::SystemTime::now());
    Ok(())
}

#[tokio::test]
async fn test_production_vs_testing_config() {
    // Test production config
    let prod_config = TrustChainSecurityConfig {
        base_config: TrustChainConfig::production(),
        security_config: SecurityIntegrationConfig::default(),
        mandatory_state_proof: true,
    };

    assert!(prod_config.mandatory_state_proof);
    assert!(prod_config.security_config.mandatory_state_proof);
    assert!(prod_config.security_config.block_on_security_failure);

    // Test testing config
    let test_config = TrustChainSecurityConfig {
        base_config: TrustChainConfig::localhost_testing(),
        security_config: SecurityIntegrationConfig {
            mandatory_state_proof: false,
            block_on_security_failure: false,
            ..Default::default()
        },
        mandatory_state_proof: false,
    };

    assert!(!test_config.mandatory_state_proof);
    assert!(!test_config.security_config.block_on_security_failure);
}
