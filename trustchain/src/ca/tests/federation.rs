use pqcrypto_traits::sign::PublicKey;
use pqcrypto_traits::sign::DetachedSignature;
use super::*;
use pqcrypto_falcon::falcon1024;

fn test_policy() -> FederationPolicy {
    FederationPolicy {
        max_peers: 5,
        require_ct_proof: false,
        auto_demote_on_failure: true,
        max_sync_age: Duration::from_secs(3600),
    }
}

fn make_peer(id: &str, trust: FederationTrustLevel) -> FederatedCA {
    FederatedCA {
        ca_id: id.to_string(),
        name: format!("Peer {id}"),
        public_key: vec![0u8; 32],
        root_certificate: vec![1u8; 64],
        trust_level: trust,
        joined_at: SystemTime::now(),
        last_sync: None,
        endpoint: "[::1]:8443".to_string(),
    }
}

/// Helper: create a test state proof that passes FourProofValidator.
fn test_state_proof() -> StateProof {
    StateProof::default_for_testing()
}

#[tokio::test]
async fn test_add_and_list_peers() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    // Without PoS proof, all peers are demoted to Untrusted — still stored
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Full))
        .await
        .expect("test: add alpha");
    mgr.add_peer(make_peer("beta", FederationTrustLevel::Conditional))
        .await
        .expect("test: add beta");
    mgr.add_peer(make_peer("gamma", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add gamma");
    assert_eq!(mgr.list_peers().await.len(), 3);
}

#[tokio::test]
async fn test_add_peer_without_proof_demotes_to_untrusted() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Full))
        .await
        .expect("test: add");
    let peer = mgr.get_peer("alpha").await.expect("test: peer exists");
    assert_eq!(
        peer.trust_level,
        FederationTrustLevel::Untrusted,
        "Peer without PoS proof should be demoted to Untrusted"
    );
}

#[tokio::test]
async fn test_add_peer_with_valid_proof_keeps_trust() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let proof = test_state_proof();
    mgr.add_peer_with_proof(make_peer("alpha", FederationTrustLevel::Full), Some(&proof))
        .await
        .expect("test: add with proof");
    let peer = mgr.get_peer("alpha").await.expect("test: peer exists");
    assert_eq!(
        peer.trust_level,
        FederationTrustLevel::Full,
        "Peer with valid PoS proof should keep requested trust level"
    );
}

#[tokio::test]
async fn test_remove_peer() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add");
    assert!(mgr.get_peer("alpha").await.is_some());
    mgr.remove_peer("alpha").await.expect("test: remove");
    assert!(mgr.get_peer("alpha").await.is_none());
}

#[tokio::test]
async fn test_duplicate_peer_rejected() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Full))
        .await
        .expect("test: first add");
    assert!(mgr
        .add_peer(make_peer("alpha", FederationTrustLevel::Full))
        .await
        .is_err());
}

#[tokio::test]
async fn test_update_trust_level() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add");
    mgr.update_trust_level("alpha", FederationTrustLevel::Conditional)
        .await
        .expect("test: update");
    let peer = mgr.get_peer("alpha").await.expect("test: peer exists");
    assert_eq!(peer.trust_level, FederationTrustLevel::Conditional);
}

#[tokio::test]
async fn test_validate_trusted_cert() {
    let (pk, sk) = falcon1024::keypair();
    let cert_body = b"test-certificate-body";
    let hash: [u8; 32] = Sha256::digest(cert_body).into();
    let sig = falcon1024::detached_sign(&hash, &sk);
    let sig_bytes = sig.as_bytes();
    // Wire format: [4-byte sig_len LE][signature][cert_body]
    let mut blob = (sig_bytes.len() as u32).to_le_bytes().to_vec();
    blob.extend_from_slice(sig_bytes);
    blob.extend_from_slice(cert_body);

    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let mut peer = make_peer("signer-ca", FederationTrustLevel::Full);
    peer.public_key = pk.as_bytes().to_vec();
    // Use add_peer_with_proof to preserve Full trust level
    let proof = test_state_proof();
    mgr.add_peer_with_proof(peer, Some(&proof))
        .await
        .expect("test: add peer");

    let result = mgr
        .validate_federated_certificate(&blob, "signer-ca")
        .await
        .expect("test: validate");
    assert!(result.valid, "certificate should be valid");
    assert_eq!(result.trust_level, FederationTrustLevel::Full);
}

#[tokio::test]
async fn test_validate_untrusted_cert_rejected() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("bad-ca", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add");
    let result = mgr
        .validate_federated_certificate(b"any-cert-data", "bad-ca")
        .await
        .expect("test: validate");
    assert!(!result.valid);
    assert_eq!(result.trust_level, FederationTrustLevel::Untrusted);
}

#[tokio::test]
async fn test_max_peers_enforced() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    for i in 0..5 {
        mgr.add_peer(make_peer(&format!("p{i}"), FederationTrustLevel::Untrusted))
            .await
            .expect("test: add");
    }
    assert!(mgr
        .add_peer(make_peer("overflow", FederationTrustLevel::Untrusted))
        .await
        .is_err());
}

#[tokio::test]
async fn test_federation_status() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let proof = test_state_proof();
    // Use add_peer_with_proof to preserve requested trust levels
    mgr.add_peer_with_proof(make_peer("a", FederationTrustLevel::Full), Some(&proof))
        .await
        .expect("test: add a");
    mgr.add_peer_with_proof(make_peer("b", FederationTrustLevel::Full), Some(&proof))
        .await
        .expect("test: add b");
    mgr.add_peer_with_proof(
        make_peer("c", FederationTrustLevel::Conditional),
        Some(&proof),
    )
    .await
    .expect("test: add c");
    mgr.add_peer(make_peer("d", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add d");
    let status = mgr.get_federation_status().await;
    assert_eq!(status.local_ca_id, "local-ca");
    assert_eq!(status.total_peers, 4);
    assert_eq!(status.trusted_peers, 2);
    assert_eq!(status.conditional_peers, 1);
    assert_eq!(status.untrusted_peers, 1);
}

#[tokio::test]
async fn test_federation_events_logged() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    mgr.add_peer(make_peer("alpha", FederationTrustLevel::Untrusted))
        .await
        .expect("test: add");
    mgr.update_trust_level("alpha", FederationTrustLevel::Conditional)
        .await
        .expect("test: update");
    mgr.remove_peer("alpha").await.expect("test: remove");
    let events = mgr.get_events().await;
    assert!(
        events.len() >= 3,
        "expected >= 3 events, got {}",
        events.len()
    );
    assert!(matches!(
        events[0].event_type,
        FederationEventType::PeerAdded
    ));
    assert!(matches!(
        events[1].event_type,
        FederationEventType::TrustLevelChanged
    ));
    assert!(matches!(
        events[2].event_type,
        FederationEventType::PeerRemoved
    ));
}

// -- Key share management tests ------------------------------------------

fn make_key_share(fingerprint: [u8; 32], index: u8) -> KeyShare {
    use crate::crypto::threshold::SecretShare;
    KeyShare {
        share: SecretShare {
            index,
            data: vec![1, 2, 3, 4],
        },
        key_fingerprint: fingerprint,
        created_at: SystemTime::now(),
    }
}

#[tokio::test]
async fn test_store_key_share() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fingerprint = [0xAA; 32];
    let share = make_key_share(fingerprint, 1);
    mgr.store_key_share(fingerprint, share)
        .await
        .expect("test: store should succeed");
    assert!(mgr.get_key_share(&fingerprint).await.is_some());
}

#[tokio::test]
async fn test_store_key_share_fingerprint_mismatch() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fingerprint = [0xAA; 32];
    let wrong_fp = [0xBB; 32];
    let share = make_key_share(wrong_fp, 1);
    let result = mgr.store_key_share(fingerprint, share).await;
    assert!(result.is_err(), "mismatched fingerprint should be rejected");
}

#[tokio::test]
async fn test_held_share_fingerprints() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fp1 = [0x01; 32];
    let fp2 = [0x02; 32];
    let fp3 = [0x03; 32];
    mgr.store_key_share(fp1, make_key_share(fp1, 1))
        .await
        .expect("test: store fp1");
    mgr.store_key_share(fp2, make_key_share(fp2, 2))
        .await
        .expect("test: store fp2");
    mgr.store_key_share(fp3, make_key_share(fp3, 3))
        .await
        .expect("test: store fp3");
    let fps = mgr.held_share_fingerprints().await;
    assert_eq!(fps.len(), 3, "should hold 3 distinct shares");
}

#[tokio::test]
async fn test_remove_key_share() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fingerprint = [0xDD; 32];
    mgr.store_key_share(fingerprint, make_key_share(fingerprint, 1))
        .await
        .expect("test: store");
    assert!(mgr.get_key_share(&fingerprint).await.is_some());
    let removed = mgr.remove_key_share(&fingerprint).await;
    assert!(removed.is_some(), "should return removed share");
    assert!(
        mgr.get_key_share(&fingerprint).await.is_none(),
        "share should be gone after removal"
    );
}

#[tokio::test]
async fn test_collect_shares_insufficient() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fingerprint = [0xEE; 32];
    mgr.store_key_share(fingerprint, make_key_share(fingerprint, 1))
        .await
        .expect("test: store one share");
    let result = mgr.collect_shares_for_signing(&fingerprint, 3).await;
    assert!(result.is_err(), "should fail: have 1 share but need 3");
}

#[tokio::test]
async fn test_collect_shares_sufficient() {
    let mgr = FederationManager::new("local-ca".into(), test_policy());
    let fingerprint = [0xFF; 32];
    mgr.store_key_share(fingerprint, make_key_share(fingerprint, 1))
        .await
        .expect("test: store");
    let shares = mgr
        .collect_shares_for_signing(&fingerprint, 1)
        .await
        .expect("test: collect with threshold=1 should succeed");
    assert_eq!(shares.len(), 1);
}
