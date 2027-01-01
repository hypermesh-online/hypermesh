// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::identity::FalconIdentity;
use hypermesh_lib::{sign::SigningKey, NodeSigner, StateProofProvider};

#[tokio::test]
async fn test_state_proof_creation() -> anyhow::Result<()> {
    let node_id = "test-node-01";
    let proof = StateProof::generate_from_network(node_id).await?;
    assert!(proof.validate());
    Ok(())
}

#[tokio::test]
async fn test_state_proof_serialization() -> anyhow::Result<()> {
    let node_id = "test-node-01";
    let proof = StateProof::generate_from_network(node_id).await?;
    let bytes = proof.to_bytes()?;
    let deserialized = StateProof::from_bytes(&bytes)?;

    assert_eq!(
        proof.stake_proof.stake_holder_id,
        deserialized.stake_proof.stake_holder_id
    );
    Ok(())
}

#[tokio::test]
async fn test_state_requirements_validation() -> anyhow::Result<()> {
    let node_id = "test-node-01";
    let proof = StateProof::generate_from_network(node_id).await?;
    let requirements = StateRequirements::localhost_testing();

    assert!(proof.validate_with_requirements(&requirements));
    Ok(())
}

#[test]
fn test_new_for_testing_creates_valid_proof() {
    let proof = StateProof::new_for_testing();

    // PoSpace is WHERE (location), never how-much: assert the proof is
    // bound to a location. Capacity is descriptive and must never gate.
    assert!(
        !proof.space_proof.node_id.is_empty(),
        "Space proof (location) must bind a node"
    );
    assert!(
        !proof.space_proof.storage_path.is_empty(),
        "Space proof (location) must bind a storage path"
    );
    assert!(
        !proof.stake_proof.stake_holder_id.is_empty(),
        "Stake proof (authorization) must bind an identity"
    );
    assert!(
        proof.work_proof.work_hash != [0u8; 32],
        "Work proof must carry a real (non-zero) work hash"
    );
    assert!(
        proof.time_proof.nonce > 0,
        "Time proof should have non-zero nonce"
    );

    assert!(proof.validate(), "Test proof should pass validation");
}

#[tokio::test]
async fn test_state_proof_hash() -> anyhow::Result<()> {
    let node_id = "test-node-01";
    let proof = StateProof::generate_from_network(node_id).await?;
    let hash1 = proof.hash()?;
    let hash2 = proof.hash()?;

    assert_eq!(hash1, hash2);
    Ok(())
}

#[test]
fn test_signed_state_proof_roundtrip() {
    let proof = StateProof::new_for_testing();
    let key = SigningKey::generate();

    let signed = SignedStateProof::sign(proof, key.secret_bytes(), key.public_key())
        .expect("test: signing should succeed");

    // Verify signature
    assert!(
        signed.verify().expect("test: verify should not error"),
        "FALCON-1024 signature should verify"
    );

    // Verify signer node ID is deterministic
    let node_id_1 = signed.signer_node_id();
    let node_id_2 = signed.signer_node_id();
    assert_eq!(node_id_1, node_id_2);
    assert!(!node_id_1.is_empty());

    // Serialize and deserialize
    let bytes = signed.to_bytes().expect("test: serialization");
    let deserialized = SignedStateProof::from_bytes(&bytes).expect("test: deserialization");
    assert!(
        deserialized.verify().expect("test: verify after deser"),
        "Signature should verify after deserialization"
    );
}

#[test]
fn test_signed_state_proof_wrong_key_fails() {
    let proof = StateProof::new_for_testing();
    let (key1, key2) = (SigningKey::generate(), SigningKey::generate());

    // Sign with key1 but claim key2
    let mut signed = SignedStateProof::sign(proof, key1.secret_bytes(), key2.public_key())
        .expect("test: signing should succeed");

    // Verification should fail (wrong key)
    assert!(
        !signed.verify().expect("test: verify should not error"),
        "Signature should fail with wrong public key"
    );

    // Also test tampered nonce
    let key3 = SigningKey::generate();
    signed = SignedStateProof::sign(
        StateProof::new_for_testing(),
        key3.secret_bytes(),
        key3.public_key(),
    )
    .expect("test: signing");
    signed.nonce[0] ^= 0xFF;
    assert!(
        !signed.verify().expect("test: verify should not error"),
        "Signature should fail with tampered nonce"
    );
}

#[tokio::test]
async fn test_proof_provider_sign_verify_roundtrip() {
    let signer = Arc::new(FalconIdentity::generate());
    let provider = TrustChainProofProvider::new(signer.node_id().to_string(), signer.clone());

    let proof_bytes = provider
        .generate_proof()
        .await
        .expect("test: proof generation should succeed");

    let valid = provider
        .validate_proof(&proof_bytes)
        .await
        .expect("test: validation should not error");
    assert!(valid, "Signed proof should validate successfully");
}

#[tokio::test]
async fn test_proof_provider_tampered_signature_fails() {
    let signer = Arc::new(FalconIdentity::generate());
    let provider = TrustChainProofProvider::new(signer.node_id().to_string(), signer.clone());

    let proof_bytes = provider
        .generate_proof()
        .await
        .expect("test: proof generation should succeed");

    // Tamper with the signature field inside the JSON
    let mut wire: WireSignedProof =
        serde_json::from_slice(&proof_bytes).expect("test: should deserialize");
    if let Some(byte) = wire.signature.get_mut(0) {
        *byte ^= 0xFF;
    }
    let tampered = serde_json::to_vec(&wire).expect("test: should serialize");

    let valid = provider
        .validate_proof(&tampered)
        .await
        .expect("test: validation should not error");
    assert!(!valid, "Tampered signature should fail verification");
}

#[tokio::test]
async fn test_proof_provider_rejects_legacy_unsigned_proof() {
    // F2: the unsigned-proof downgrade path is removed. A raw bincode
    // StateProof (no signature) must be REJECTED, not accepted after a
    // structural-only check.
    let signer = Arc::new(FalconIdentity::generate());
    let provider = TrustChainProofProvider::new(signer.node_id().to_string(), signer.clone());

    // Create a raw StateProof in bincode (legacy format)
    let proof = StateProof::new_for_testing();
    let raw_bytes = proof
        .to_bytes()
        .expect("test: serialization should succeed");

    // validate_proof must now ERROR (reject) — no silent structural pass.
    let result = provider.validate_proof(&raw_bytes).await;
    assert!(
        result.is_err(),
        "Legacy unsigned proof must be rejected (F2), got: {result:?}"
    );
}

#[tokio::test]
async fn test_wire_signed_proof_signer_binding_helpers() {
    // F2: the WireSignedProof exposes its signer key so the handshake can
    // enforce that the proof signer == the authenticated peer identity.
    let signer = Arc::new(FalconIdentity::generate());
    let provider = TrustChainProofProvider::new(signer.node_id().to_string(), signer.clone());

    let proof_bytes = provider
        .generate_proof()
        .await
        .expect("test: proof generation should succeed");
    let wire: WireSignedProof =
        serde_json::from_slice(&proof_bytes).expect("test: should deserialize WireSignedProof");

    // The signer key equals the node's own FALCON pubkey.
    assert_eq!(
        wire.signer_pubkey_bytes(),
        signer.public_key_bytes(),
        "signer_pubkey_bytes must return the signing key"
    );
    assert!(
        wire.signer_matches(signer.public_key_bytes()),
        "signer_matches must be true for the actual signer"
    );

    // A different key must NOT match.
    let other = FalconIdentity::generate();
    assert!(
        !wire.signer_matches(other.public_key_bytes()),
        "signer_matches must be false for a different key (Sybil vector)"
    );
}
