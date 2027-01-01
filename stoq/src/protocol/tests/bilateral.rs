use super::*;
use hypermesh_lib::sign::{Algorithm, SigningKey};

use crate::transport::{Connection, Endpoint, NetworkType, StoqTransport, TransportConfig};

/// A node that has nothing but its key.
struct TestSigner {
    node_id: String,
    key: SigningKey,
}

impl TestSigner {
    fn generate() -> Self {
        Self::with(SigningKey::generate())
    }

    fn with(key: SigningKey) -> Self {
        Self {
            node_id: NodeId::from_public_key(key.public_key()).to_hex(),
            key,
        }
    }
}

impl NodeSigner for TestSigner {
    fn node_id(&self) -> &str {
        &self.node_id
    }
    fn public_key_bytes(&self) -> &[u8] {
        self.key.public_key()
    }
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>> {
        Ok(self.key.sign(data)?)
    }
    fn verify_signature(pubkey: &[u8], data: &[u8], signature: &[u8]) -> Result<bool> {
        Ok(hypermesh_lib::sign::is_signed(pubkey, data, signature))
    }
}

/// Proofs that name the FALCON key they are signed with, as real ones do.
struct TestProofProvider(Vec<u8>);

#[async_trait::async_trait]
impl StateProofProvider for TestProofProvider {
    async fn generate_proof(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&hypermesh_lib::WireSignedProof {
            proof_bytes: vec![b' '; 2_000],
            signature: vec![0; hypermesh_lib::sign::SIGNATURE],
            signer_pubkey: self.0.clone(),
            nonce: [0; 32],
        })?)
    }
    async fn validate_proof(&self, proof_bytes: &[u8]) -> Result<bool> {
        Ok(!proof_bytes.is_empty())
    }
}

#[test]
fn test_identity_binding_valid() {
    let signer = TestSigner::generate();
    let result = verify_identity_binding(&signer.node_id, &hex::encode(signer.public_key_bytes()));
    assert!(result.is_ok());
}

#[test]
fn test_identity_binding_invalid() {
    let signer = TestSigner::generate();
    let result = verify_identity_binding(
        "0000000000000000000000000000000000000000000000000000000000000000",
        &hex::encode(signer.public_key_bytes()),
    );
    assert!(result.is_err());
}

#[test]
fn an_answer_holds_for_one_session_role_nonce_and_proof_only() {
    let signer = TestSigner::generate();
    let digest = challenge_digest(&[1; 32], Role::Initiator, &[2; 32], b"proof");
    let answer = signer.sign(&digest).expect("test: sign");
    let holds =
        |digest| verify_challenge_response(signer.public_key_bytes(), &digest, &answer).is_ok();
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
    initiate_as(TestSigner::generate(), connection).await
}

async fn initiate_as(signer: TestSigner, connection: Arc<Connection>) -> Result<HandshakeResult> {
    let proofs = TestProofProvider(signer.public_key_bytes().to_vec());
    initiate_handshake(&connection, &signer, &proofs, (1, 2, 3)).await
}

async fn respond(connection: Arc<Connection>) -> Result<HandshakeResult> {
    let signer = TestSigner::generate();
    let proofs = TestProofProvider(signer.public_key_bytes().to_vec());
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

#[tokio::test]
async fn a_node_that_changed_its_key_as_often_as_it_may_is_let_in() {
    let mut key = SigningKey::generate();
    let node_id = NodeId::from_public_key(key.public_key()).to_hex();
    while let Ok(next) = key.successor(Algorithm::Falcon1024) {
        key = next;
    }
    assert!(key.public_key().len() > 20_000);
    let (a, b) = (node().await, node().await);
    let (ours, theirs) = link(&a, &b).await;
    let signer = TestSigner::with(key);
    let (a, b) = tokio::join!(initiate_as(signer, ours), respond(theirs));
    a.expect("test: a");
    assert_eq!(b.expect("test: b").peer_node_id, node_id);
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
    assert!(refused.to_string().contains("answer to our challenge"));
    from_a.close();
    assert!(relaying.await.expect("test: relay").is_err());
    responding.abort();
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
    let key = SigningKey::generate();
    let public = hex::encode(key.public_key());
    let error = verify_identity_binding("123456789012345é", &public).unwrap_err();
    let expected_hash = blake3::hash(key.public_key()).to_hex().to_string();
    assert_eq!(
        error.to_string(),
        format!(
            "Identity binding failed: the key is of node {}, not of 123456789012345",
            &expected_hash[..16]
        )
    );
}

#[test]
fn test_identity_binding_ascii_and_boundary_diagnostics() {
    let key = SigningKey::generate();
    let public = hex::encode(key.public_key());
    let id = blake3::hash(key.public_key()).to_hex().to_string();
    let bound = verify_identity_binding(&id, &public).unwrap();
    assert_eq!(bound, key.public_key());
    for (declared, prefix) in [
        ("12345678901234567890", "1234567890123456"),
        ("12345678901234éz", "12345678901234é"),
        ("", ""),
        ("short", "short"),
    ] {
        let error = verify_identity_binding(declared, &public).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "Identity binding failed: the key is of node {}, not of {}",
                &id[..16],
                prefix
            )
        );
    }
}
