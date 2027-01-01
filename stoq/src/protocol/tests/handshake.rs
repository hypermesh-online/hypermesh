// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::transport_params;
use super::*;
use crate::transport::falcon::FalconVariant;

#[tokio::test]
async fn test_handshake_extension() -> Result<()> {
    // Create FALCON transport
    let mut falcon = FalconTransport::new(FalconVariant::Falcon1024);
    falcon.generate_local_keypair()?;
    let falcon = Arc::new(parking_lot::RwLock::new(falcon));

    // Create handshake extension
    let extension = StoqHandshakeExtension::new(
        Some(falcon.clone()),
        false, // Don't require FALCON
        false, // No hybrid mode
    );

    // Test adding signature
    let handshake_data = b"test handshake data";
    let sig = extension.add_falcon_signature(handshake_data)?;
    assert!(!sig.is_empty());

    // Test exporting public key
    let key = extension.export_public_key()?;
    assert!(key.is_some());

    // Test importing peer key
    extension.import_peer_key("peer1".to_string(), &key.expect("test: expected success"))?;

    Ok(())
}

#[test]
fn test_transport_params() {
    let params = StoqTransportParams::new()
        .with_stoq_extensions(true)
        .with_falcon(true)
        .with_max_shard_size(1400)
        .build();

    assert_eq!(params.len(), 3);
    assert_eq!(params[0].0, transport_params::STOQ_EXTENSIONS_ENABLED);
    assert_eq!(params[1].0, transport_params::FALCON_ENABLED);
    assert_eq!(params[2].0, transport_params::MAX_SHARD_SIZE);
}

// --- Cipher suite negotiation tests (R8) ---

#[test]
fn test_cipher_suite_public_forces_standard() {
    let local = CipherSuiteProposal::public();
    let peer = CipherSuiteProposal::private_or_anonymous();

    let result = local.negotiate(&peer);
    assert!(result.is_ok());
    assert_eq!(result.expect("test: negotiate"), CipherSuite::Standard);
}

#[test]
fn test_cipher_suite_both_private_selects_preference() {
    let local = CipherSuiteProposal {
        supported: vec![CipherSuite::MaxSecurity, CipherSuite::Standard],
        is_public: false,
    };
    let peer = CipherSuiteProposal::private_or_anonymous();

    let result = local.negotiate(&peer).expect("test: negotiate");
    // Local prefers MaxSecurity and peer supports it
    assert_eq!(result, CipherSuite::MaxSecurity);
}

#[test]
fn test_cipher_suite_no_overlap_fails() {
    let local = CipherSuiteProposal {
        supported: vec![CipherSuite::Lightweight],
        is_public: false,
    };
    let peer = CipherSuiteProposal {
        supported: vec![CipherSuite::MaxSecurity],
        is_public: false,
    };

    let result = local.negotiate(&peer);
    assert!(result.is_err());
}

#[test]
fn test_cipher_suite_public_without_standard_fails() {
    let local = CipherSuiteProposal {
        supported: vec![CipherSuite::Lightweight],
        is_public: true,
    };
    let peer = CipherSuiteProposal {
        supported: vec![CipherSuite::Lightweight],
        is_public: false,
    };

    let result = local.negotiate(&peer);
    assert!(result.is_err());
}

#[test]
fn test_cipher_suite_proposal_roundtrip() {
    let proposal = CipherSuiteProposal::private_or_anonymous();
    let bytes = proposal.to_bytes();
    let decoded = CipherSuiteProposal::from_bytes(&bytes).expect("test: proposal round-trip");

    assert_eq!(decoded.supported.len(), 3);
    assert!(!decoded.is_public);
}
