use super::*;
use crate::transport::{Connection, Endpoint, NetworkType, StoqTransport, TransportConfig};

/// Minimal NodeSigner for testing (uses FALCON-1024).
struct TestSigner {
    node_id: String,
    pubkey: Vec<u8>,
    secret_key: Vec<u8>,
}

impl TestSigner {
    fn generate() -> Self {
        use pqcrypto_falcon::falcon1024;
        use pqcrypto_traits::sign::{PublicKey, SecretKey};
        let (pk, sk) = falcon1024::keypair();
        let pk_bytes = pk.as_bytes().to_vec();
        let node_id = blake3::hash(&pk_bytes).to_hex().to_string();
        Self {
            node_id,
            pubkey: pk_bytes,
            secret_key: sk.as_bytes().to_vec(),
        }
    }
}

impl NodeSigner for TestSigner {
    fn node_id(&self) -> &str {
        &self.node_id
    }
    fn public_key_bytes(&self) -> &[u8] {
        &self.pubkey
    }
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>> {
        use pqcrypto_falcon::falcon1024;
        use pqcrypto_traits::sign::{DetachedSignature, SecretKey};
        let sk = falcon1024::SecretKey::from_bytes(&self.secret_key)
            .map_err(|e| anyhow!("test: {e}"))?;
        let sig = falcon1024::detached_sign(data, &sk);
        Ok(sig.as_bytes().to_vec())
    }
    fn verify_signature(pubkey: &[u8], data: &[u8], signature: &[u8]) -> Result<bool> {
        use pqcrypto_falcon::falcon1024;
        use pqcrypto_traits::sign::{DetachedSignature, PublicKey};
        let pk = falcon1024::PublicKey::from_bytes(pubkey).map_err(|e| anyhow!("test: {e}"))?;
        let sig = falcon1024::DetachedSignature::from_bytes(signature)
            .map_err(|e| anyhow!("test: {e}"))?;
        Ok(falcon1024::verify_detached_signature(&sig, data, &pk).is_ok())
    }
}

/// Proofs that name the FALCON key they are signed with, as real ones do.
struct TestProofProvider(Vec<u8>);

#[async_trait::async_trait]
impl StateProofProvider for TestProofProvider {
    async fn generate_proof(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(
            &serde_json::json!({ "signer_pubkey": self.0 }),
        )?)
    }
    async fn validate_proof(&self, proof_bytes: &[u8]) -> Result<bool> {
        Ok(!proof_bytes.is_empty())
    }
}

#[test]
fn test_identity_binding_valid() {
    let signer = TestSigner::generate();
    let result = verify_identity_binding(&signer.node_id, &hex::encode(&signer.pubkey));
    assert!(result.is_ok());
}

#[test]
fn test_identity_binding_invalid() {
    let signer = TestSigner::generate();
    let result = verify_identity_binding(
        "0000000000000000000000000000000000000000000000000000000000000000",
        &hex::encode(&signer.pubkey),
    );
    assert!(result.is_err());
}

#[test]
fn an_answer_holds_for_one_session_role_nonce_and_proof_only() {
    let signer = TestSigner::generate();
    let digest = challenge_digest(&[1; 32], Role::Initiator, &[2; 32], b"proof");
    let answer = signer.sign(&digest).expect("test: sign");
    let holds = |digest| verify_challenge_response(&signer.pubkey, &digest, &answer).is_ok();
    assert!(holds(digest));
    for other in [
        challenge_digest(&[9; 32], Role::Initiator, &[2; 32], b"proof"),
        challenge_digest(&[1; 32], Role::Responder, &[2; 32], b"proof"),
        challenge_digest(&[1; 32], Role::Initiator, &[9; 32], b"proof"),
        challenge_digest(&[1; 32], Role::Initiator, &[2; 32], b"other"),
    ] {
        assert!(!holds(other));
    }
}

async fn node() -> StoqTransport {
    let config = TransportConfig {
        bind_address: std::net::Ipv6Addr::LOCALHOST,
        port: 0,
        enable_kernel_acceleration: false,
        ..TransportConfig::default()
    };
    let node = StoqTransport::new_for_network(config, NetworkType::Anonymous).await;
    node.expect("test: transport")
}

/// Connect `from` to `to`: both ends of the connection.
async fn link(from: &StoqTransport, to: &StoqTransport) -> (Arc<Connection>, Arc<Connection>) {
    let port = to.local_addr().expect("test: address").port();
    let endpoint = Endpoint::new(std::net::Ipv6Addr::LOCALHOST, port);
    let (dialled, accepted) = tokio::join!(from.connect(&endpoint), to.accept());
    (
        dialled.expect("test: dial"),
        accepted.expect("test: accept"),
    )
}

async fn initiate(connection: Arc<Connection>) -> Result<HandshakeResult> {
    let signer = TestSigner::generate();
    let proofs = TestProofProvider(signer.pubkey.clone());
    initiate_handshake(&connection, &signer, &proofs, (1, 2, 3)).await
}

async fn respond(connection: Arc<Connection>) -> Result<HandshakeResult> {
    let signer = TestSigner::generate();
    let proofs = TestProofProvider(signer.pubkey.clone());
    let mut stream = connection.accept_stream().await?;
    accept_handshake(&mut stream, &signer, &proofs, (4, 5, 6)).await
}

#[tokio::test]
async fn two_nodes_authenticate_each_other() {
    let (a, b) = (node().await, node().await);
    let (ours, theirs) = link(&a, &b).await;
    let (a, b) = tokio::join!(initiate(ours), respond(theirs));
    assert_eq!(a.expect("test: a").peer_coordinate, (4, 5, 6));
    assert_eq!(b.expect("test: b").peer_coordinate, (1, 2, 3));
}

/// Someone who terminates TLS on both sides passes every message on unchanged.
#[tokio::test]
async fn a_relayed_handshake_is_refused() {
    let (a, b, relay) = (node().await, node().await, node().await);
    let (from_a, relay_a) = link(&a, &relay).await;
    let (relay_b, to_b) = link(&relay, &b).await;
    let relaying = tokio::spawn(async move {
        let mut a = relay_a.accept_stream().await?;
        let mut b = relay_b.open_stream().await?;
        b.write_msg(&a.read_msg().await?).await?;
        a.write_msg(&b.read_msg().await?).await?;
        b.write_msg(&a.read_msg().await?).await
    });
    let responding = tokio::spawn(respond(to_b));
    let refused = initiate(from_a.clone()).await.expect_err("test: relayed");
    assert!(refused.to_string().contains("challenge-response"));
    from_a.close();
    assert!(relaying.await.expect("test: relay").is_err());
    responding.abort();
}

#[test]
fn test_handshake_result_has_empty_rotation_chain() {
    // Default TestSigner uses the default rotation_chain() which returns empty
    let signer = TestSigner::generate();
    let chain = signer.rotation_chain();
    assert!(chain.is_empty(), "Default rotation chain should be empty");
}

#[test]
fn test_msg1_serializes_without_rotation_chain() {
    let msg = Msg1 {
        node_id: "abc".to_string(),
        falcon_pubkey: "def".to_string(),
        nonce: "012".to_string(),
        coordinate: (1, 2, 3),
        protocol_version: STOQ_PROTOCOL_VERSION.to_string(),
        rotation_chain: Vec::new(),
    };
    let json = serde_json::to_string(&msg).expect("test: serialize Msg1");
    // skip_serializing_if = "Vec::is_empty" should omit the field
    assert!(
        !json.contains("rotation_chain"),
        "Empty rotation_chain should be omitted from JSON"
    );
}

#[test]
fn test_msg1_deserializes_without_rotation_chain() {
    // Simulate a message from an older node that doesn't include rotation_chain
    let json = r#"{"node_id":"abc","falcon_pubkey":"def","nonce":"012","coordinate":[1,2,3]}"#;
    let msg: Msg1 = serde_json::from_str(json).expect("test: deserialize Msg1");
    assert!(
        msg.rotation_chain.is_empty(),
        "Missing field should default to empty"
    );
}

#[test]
fn test_msg2_roundtrips_with_rotation_chain() {
    let chain = vec!["entry1".to_string(), "entry2".to_string()];
    let msg = Msg2 {
        node_id: "n".to_string(),
        falcon_pubkey: "fp".to_string(),
        nonce: "nn".to_string(),
        coordinate: (0, 0, 0),
        proof_bytes: "pb".to_string(),
        signature: "sig".to_string(),
        protocol_version: STOQ_PROTOCOL_VERSION.to_string(),
        rotation_chain: chain.clone(),
    };
    let json = serde_json::to_string(&msg).expect("test: serialize Msg2");
    assert!(
        json.contains("rotation_chain"),
        "Non-empty chain should be serialized"
    );
    let back: Msg2 = serde_json::from_str(&json).expect("test: deserialize Msg2");
    assert_eq!(back.rotation_chain, chain);
}

// -- P6 protocol-version negotiation tests -----------------------------

#[test]
fn only_the_same_major_version_is_compatible() {
    for (version, compatible) in [
        (STOQ_PROTOCOL_VERSION, true),
        ("2.4.2", true),
        ("2.0.0-rc1", true),
        ("1.0.0", false),
        ("3.0.0", false),
        ("", false),
    ] {
        assert_eq!(peer_version_compatible(version), compatible, "{version:?}");
    }
}

#[test]
fn a_peer_that_states_no_version_is_told_about_the_version() {
    let json = r#"{"node_id":"abc","falcon_pubkey":"def","nonce":"012","coordinate":[1,2,3]}"#;
    let msg: Msg1 = serde_json::from_str(json).expect("test: deserialize Msg1");
    let refused = check_peer_version(&msg.protocol_version).expect_err("test: too old");
    assert!(refused.to_string().contains("version mismatch"));
}

#[test]
fn test_identity_binding_unicode_split_at_byte_16() {
    let error = verify_identity_binding("123456789012345é", "00").unwrap_err();
    let expected_hash = blake3::hash(&[0]).to_hex().to_string();
    assert_eq!(
        error.to_string(),
        format!(
            "Identity binding failed: BLAKE3(pubkey)={} != declared node_id=123456789012345",
            &expected_hash[..16]
        )
    );
}

#[test]
fn test_identity_binding_ascii_and_boundary_diagnostics() {
    let key = [0];
    let id = blake3::hash(&key).to_hex().to_string();
    assert_eq!(verify_identity_binding(&id, "00").unwrap(), key);
    for (declared, prefix) in [
        ("12345678901234567890", "1234567890123456"),
        ("12345678901234éz", "12345678901234é"),
        ("", ""),
        ("short", "short"),
    ] {
        let error = verify_identity_binding(declared, "00").unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "Identity binding failed: BLAKE3(pubkey)={} != declared node_id={}",
                &id[..16],
                prefix
            )
        );
    }
}
