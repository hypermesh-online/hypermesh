// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Proof of State - Bilateral Binary Authentication for TrustChain
//!
//! This module implements the four-proof Proof of State system for
//! TrustChain certificate operations and CT log validation.
//! Each proof is binary pass/fail. No voting, quorum, or leader election.

use anyhow::{anyhow, Result};
use pqcrypto_falcon::falcon1024;
use pqcrypto_traits::sign::{DetachedSignature, PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub mod asset_integration;
pub mod contextual_authority;
pub mod contextual_verifier;
pub mod hypermesh_client;
pub mod proof;
pub mod replay_table;
pub mod validation;
pub mod validator;
mod wire;

pub use asset_integration::*;
pub use contextual_authority::*;
pub use contextual_verifier::{prove, ProofGate};
pub use proof::*;
pub use replay_table::*;
pub use validation::*;
// Re-export validator types explicitly to avoid ambiguous glob with
// hypermesh_client::ValidationMetrics (different struct, same name).
pub use validator::{
    FourProofValidator, MaliciousNodeInfo, MisbehaviorDetector, MisbehaviorThresholds,
    ProofOfSpaceValidator, ProofOfStakeValidator, ProofOfTimeValidator, ProofOfWorkValidator,
    SecurityConfig, SecurityViolationType, StateAuthenticator, StorageNodeInfo, SuspiciousActivity,
    ValidationMetrics,
};
// Re-export hypermesh_client types explicitly, excluding ValidationMetrics
// (which collides with validator::ValidationMetrics — different struct).
pub use hypermesh_client::{
    ByzantineFaultToleranceStatus, CertificateType, FourProofValidationRequest,
    HyperMeshClientConfig, HyperMeshStateProofClient, PerformanceStatistics,
    ProofValidationResults, StateProofClientMetrics, StateProofValidationRequest,
    StateProofValidationResult, StateProofValidationService, StateProofValidationStatus,
    ValidationContext, ValidationDetails,
};

// The canonical four-proof composite and its validation bounds live in
// `hypermesh_lib`. TrustChain re-exports them so
// `trustchain::proof_of_state::StateProof` keeps resolving for every existing
// call site, and attaches the generation / crypto LOGIC via `StateProofOps`
// below. There is exactly ONE `StateProof` type in the workspace.
pub use hypermesh_lib::proof::{StateProof, StateRequirements};

/// TrustChain's generation + deep-validation logic for the canonical
/// [`StateProof`].
///
/// The TYPE lives in `hypermesh_lib` (single source of truth); the LOGIC that
/// needs hardware assessment, NTP and FALCON-1024 lives here. Implemented as an
/// extension trait because `StateProof` is a foreign type to this crate.
///
/// Pure-data operations (`new`, `validate`, `validate_with_requirements`,
/// `to_bytes`, `from_bytes`, `hash`, `new_for_testing`) remain inherent methods
/// on the lib type and need no import.
#[async_trait::async_trait]
pub trait StateProofOps: Sized {
    /// Generate a real state proof from live node/network state.
    async fn generate_from_network(node_id: &str) -> Result<Self>;

    /// Validate all four proofs, returning a detailed per-proof report.
    fn verify_all(&self) -> Result<validation::ProofValidation>;

    /// Comprehensive validation with detailed error reporting.
    async fn validate_comprehensive(&self) -> Result<bool>;

    /// Validate against a specific asset's proof requirements.
    fn validate_for_asset(
        &self,
        context: &asset_integration::AssetValidationContext,
    ) -> Result<validation::ProofValidation>;

    /// Validate against a WHEN-freshness bound, returning a detailed report.
    fn verify_with_requirements(
        &self,
        max_time_offset: Duration,
    ) -> Result<validation::ProofValidation>;
}

#[async_trait::async_trait]
impl StateProofOps for StateProof {
    async fn generate_from_network(node_id: &str) -> Result<Self> {
        Ok(Self {
            stake_proof: generate_stake_from_network(node_id).await?,
            time_proof: generate_time_with_ntp_sync().await?,
            space_proof: generate_space_from_system(node_id).await?,
            work_proof: generate_work_from_computation(node_id).await?,
            // S3.2: a freshly generated proof is not yet attached to an asset's
            // chain; the blockchain write chokepoint stamps the real lineage.
            prev_asset_entry: None,
            asset_seq: 0,
            // S3.3: mirror attestations are sealed by the asset's OWNER onto a
            // dedicated checkpoint entry, never by proof generation.
            mirror_seal: None,
        })
    }

    fn verify_all(&self) -> Result<validation::ProofValidation> {
        validation::verify_all_proofs(self)
    }

    async fn validate_comprehensive(&self) -> Result<bool> {
        let validation = self.verify_all()?;

        if !validation.all_valid {
            return Err(anyhow!(
                "State proof validation failed: {}",
                validation.error_summary()
            ));
        }

        Ok(true)
    }

    fn validate_for_asset(
        &self,
        context: &asset_integration::AssetValidationContext,
    ) -> Result<validation::ProofValidation> {
        asset_integration::validate_proof_for_asset(self, context)
    }

    fn verify_with_requirements(
        &self,
        max_time_offset: Duration,
    ) -> Result<validation::ProofValidation> {
        validation::verify_proof_with_requirements(self, max_time_offset)
    }
}

/// State proof validation result (binary pass/fail)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum StateProofResult {
    Valid {
        valid: bool,
        validation_timestamp: SystemTime,
        validation_duration: Duration,
    },
    Invalid {
        reason: String,
        failed_proofs: Vec<String>,
        validation_timestamp: SystemTime,
    },
    Pending {
        validation_id: String,
        estimated_completion: SystemTime,
    },
}

impl StateProofResult {
    /// Check if the result is valid
    pub fn is_valid(&self) -> bool {
        matches!(self, StateProofResult::Valid { .. })
    }
}

/// State proof validation context
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StateProofContext {
    pub validator_id: String,
    pub network_id: String,
    pub requirements: StateRequirements,
}

impl StateProofContext {
    pub fn new(validator_id: String, network_id: String) -> Self {
        Self {
            validator_id,
            network_id,
            requirements: StateRequirements::default(),
        }
    }

    pub fn localhost_testing(validator_id: String) -> Self {
        Self {
            validator_id,
            network_id: "localhost".to_string(),
            requirements: StateRequirements::localhost_testing(),
        }
    }

    pub fn production(validator_id: String, network_id: String) -> Self {
        Self {
            validator_id,
            network_id,
            requirements: StateRequirements::production(),
        }
    }
}

// Wire format for FALCON-signed state proofs is canonical in hypermesh_lib.
// TrustChain re-exports it; `TrustChainProofProvider` produces/consumes it and
// `SignedStateProof` converts to/from it. The bilateral handshake binds
// `signer_pubkey` to the peer's authenticated identity key (F2 Sybil defense).
pub use hypermesh_lib::proof::WireSignedProof;

/// [`StateProofProvider`] implementation backed by TrustChain's `SignedStateProof`.
///
/// Wraps TrustChain's `StateProof` generation and validation so that
/// STOQ's bilateral handshake can use it via the trait from lib.
///
/// Holds an `Arc<dyn NodeSigner>` so that generated proofs are signed
/// with the node's FALCON-1024 identity key and received proofs have
/// their signatures cryptographically verified.
pub struct TrustChainProofProvider {
    node_id: String,
    signer: Arc<dyn hypermesh_lib::NodeSigner + Send + Sync>,
}

impl TrustChainProofProvider {
    pub fn new(node_id: String, signer: Arc<dyn hypermesh_lib::NodeSigner + Send + Sync>) -> Self {
        Self { node_id, signer }
    }
}

#[async_trait::async_trait]
impl hypermesh_lib::StateProofProvider for TrustChainProofProvider {
    async fn generate_proof(&self) -> anyhow::Result<Vec<u8>> {
        let proof = StateProof::generate_from_network(&self.node_id)
            .await
            .map_err(|e| anyhow!("PoS proof generation failed: {e}"))?;

        // Serialize the inner StateProof as JSON
        let proof_bytes = serde_json::to_vec(&proof)
            .map_err(|e| anyhow!("Failed to serialize state proof: {e}"))?;

        let wire = wire::seal(proof_bytes, self.signer.as_ref())?;
        serde_json::to_vec(&wire).map_err(|e| anyhow!("Failed to serialize WireSignedProof: {e}"))
    }

    async fn validate_proof(&self, incoming: &[u8]) -> anyhow::Result<bool> {
        // Try to deserialize as WireSignedProof (new signed format)
        match serde_json::from_slice::<WireSignedProof>(incoming) {
            Ok(wire) => {
                if !wire::is_sealed(&wire)? {
                    tracing::warn!("FALCON signature verification failed on WireSignedProof");
                    return Ok(false);
                }

                // Signature valid — now validate the inner StateProof
                let proof: StateProof = serde_json::from_slice(&wire.proof_bytes)
                    .map_err(|e| anyhow!("Failed to deserialize inner StateProof: {e}"))?;
                Ok(proof.validate())
            }
            Err(e) => {
                // F2 (zero-trust directive): the unsigned-proof fallback is
                // removed. Every proof MUST be a FALCON-signed WireSignedProof.
                // Accepting a raw bincode StateProof with no signature was a
                // downgrade path that let an attacker bypass authentication
                // entirely. On decode failure we REJECT — never fall back to a
                // structural-only check.
                Err(anyhow!(
                    "Rejecting proof: not a valid FALCON-signed WireSignedProof ({e})"
                ))
            }
        }
    }
}

/// A state proof signed with FALCON-1024 for bilateral authentication.
///
/// Wraps a `StateProof` with a post-quantum FALCON-1024 detached signature,
/// the signer's public key, and a replay-prevention nonce.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedStateProof {
    /// The underlying four-proof state proof
    pub proof: StateProof,
    /// FALCON-1024 detached signature over BLAKE3(proof_bytes || nonce)
    pub signature: Vec<u8>,
    /// Signer's FALCON-1024 public key
    pub signer_pubkey: Vec<u8>,
    /// Random nonce to prevent replay attacks
    pub nonce: [u8; 32],
}

impl SignedStateProof {
    /// Create a signed state proof using FALCON-1024 keys.
    pub fn sign(proof: StateProof, secret_key: &[u8], public_key: &[u8]) -> Result<Self> {
        use rand::RngCore;
        let mut nonce = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut nonce);

        let proof_bytes = proof.to_bytes()?;
        let mut message_input = Vec::with_capacity(proof_bytes.len() + 32);
        message_input.extend_from_slice(&proof_bytes);
        message_input.extend_from_slice(&nonce);
        let message_hash = blake3::hash(&message_input);

        let sk = falcon1024::SecretKey::from_bytes(secret_key)
            .map_err(|e| anyhow!("Invalid FALCON-1024 secret key: {e}"))?;
        let sig = falcon1024::detached_sign(message_hash.as_bytes(), &sk);

        Ok(Self {
            proof,
            signature: sig.as_bytes().to_vec(),
            signer_pubkey: public_key.to_vec(),
            nonce,
        })
    }

    /// Verify the FALCON-1024 signature on this proof.
    pub fn verify(&self) -> Result<bool> {
        let proof_bytes = self.proof.to_bytes()?;
        let mut message_input = Vec::with_capacity(proof_bytes.len() + 32);
        message_input.extend_from_slice(&proof_bytes);
        message_input.extend_from_slice(&self.nonce);
        let message_hash = blake3::hash(&message_input);

        let pk = falcon1024::PublicKey::from_bytes(&self.signer_pubkey)
            .map_err(|e| anyhow!("Invalid FALCON-1024 public key: {e}"))?;
        let sig = falcon1024::DetachedSignature::from_bytes(&self.signature)
            .map_err(|e| anyhow!("Invalid FALCON-1024 signature: {e}"))?;

        Ok(falcon1024::verify_detached_signature(&sig, message_hash.as_bytes(), &pk).is_ok())
    }

    /// Derive the signer's node ID (BLAKE3 hex of public key).
    pub fn signer_node_id(&self) -> String {
        blake3::hash(&self.signer_pubkey).to_hex().to_string()
    }

    /// Serialize for network transmission (JSON).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| anyhow!("Failed to serialize SignedStateProof: {e}"))
    }

    /// Deserialize from network transmission (JSON).
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        serde_json::from_slice(data)
            .map_err(|e| anyhow!("Failed to deserialize SignedStateProof: {e}"))
    }
}

impl From<SignedStateProof> for WireSignedProof {
    /// Convert an in-memory `SignedStateProof` to wire format.
    fn from(signed: SignedStateProof) -> Self {
        let proof_bytes = signed.proof.to_bytes().unwrap_or_default();
        Self {
            proof_bytes,
            signature: signed.signature,
            signer_pubkey: signed.signer_pubkey,
            nonce: signed.nonce,
        }
    }
}

impl TryFrom<WireSignedProof> for SignedStateProof {
    type Error = anyhow::Error;

    /// Convert a wire-format proof to the in-memory deserialized form.
    fn try_from(wire: WireSignedProof) -> Result<Self> {
        let proof = StateProof::from_bytes(&wire.proof_bytes).or_else(|_| {
            serde_json::from_slice::<StateProof>(&wire.proof_bytes)
                .map_err(|e| anyhow!("Failed to deserialize proof_bytes: {e}"))
        })?;
        Ok(Self {
            proof,
            signature: wire.signature,
            signer_pubkey: wire.signer_pubkey,
            nonce: wire.nonce,
        })
    }
}

#[cfg(test)]
#[path = "tests/proof_of_state.rs"]
mod tests;
