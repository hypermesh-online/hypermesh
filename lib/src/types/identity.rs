// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Who acts, in which scope, and what signs and encrypts for it.

use serde::{Deserialize, Serialize};
use std::fmt;

use super::privacy::BlockchainScope;
use super::{NodeId, WorkloadType};

/// How this identity is scoped and traced.
#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct IdentityScope {
    /// Blockchain scope: Device (local only) or Network (distributed)
    pub blockchain_scope: BlockchainScope,
    /// Whether this identity is traceable (Anonymous = false, Private/Public = true)
    pub tracked: bool,
}

impl IdentityScope {
    /// Anonymous device scope: local chain, untracked.
    pub fn anonymous_device() -> Self {
        Self {
            blockchain_scope: BlockchainScope::Device,
            tracked: false,
        }
    }

    /// Private network scope: synced chain, tracked.
    pub fn private_network() -> Self {
        Self {
            blockchain_scope: BlockchainScope::Network,
            tracked: true,
        }
    }

    /// Public network scope: synced chain, tracked.
    pub fn public_network() -> Self {
        Self {
            blockchain_scope: BlockchainScope::Network,
            tracked: true,
        }
    }
}

impl fmt::Display for IdentityScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tracking = if self.tracked { "tracked" } else { "untracked" };
        write!(f, "{}:{}", self.blockchain_scope, tracking)
    }
}

/// A fully-qualified identity with scope awareness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScopedIdentity {
    /// The cryptographic node identity
    pub node_id: NodeId,
    /// What kind of workload this identity represents
    pub workload_type: WorkloadType,
    /// How this identity is scoped
    pub scope: IdentityScope,
    /// Optional human-readable label (not authoritative)
    pub label: Option<String>,
}

impl ScopedIdentity {
    /// Create a Node workload identity with the given scope.
    pub fn new_node(node_id: NodeId, scope: IdentityScope) -> Self {
        Self {
            node_id,
            workload_type: WorkloadType::Node,
            scope,
            label: None,
        }
    }

    /// Create a Node workload identity with a label.
    pub fn new_node_with_label(
        node_id: NodeId,
        scope: IdentityScope,
        label: impl Into<String>,
    ) -> Self {
        Self {
            node_id,
            workload_type: WorkloadType::Node,
            scope,
            label: Some(label.into()),
        }
    }
}

impl fmt::Display for ScopedIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}[{}@{}]", self.workload_type, self.node_id, self.scope)?;
        if let Some(ref label) = self.label {
            write!(f, " \"{}\"", label)?;
        }
        Ok(())
    }
}

// ===========================================================================
// Identity and Proof Traits (API boundaries between crates)
// ===========================================================================

/// Trait for signing data with a node's FALCON-1024 identity key.
///
/// Implemented by TrustChain's FalconIdentity, consumed by STOQ's bilateral
/// handshake protocol. This trait lives in lib so STOQ can accept any signer
/// without depending on TrustChain (which would create a circular dependency).
pub trait NodeSigner: Send + Sync {
    /// The node's unique identifier (BLAKE3 hex of FALCON-1024 public key).
    fn node_id(&self) -> &str;

    /// Raw FALCON-1024 public key bytes for identity verification.
    fn public_key_bytes(&self) -> &[u8];

    /// Sign arbitrary data with the node's FALCON-1024 secret key.
    fn sign(&self, data: &[u8]) -> anyhow::Result<Vec<u8>>;

    /// Verify a FALCON-1024 signature against a public key.
    fn verify_signature(pubkey: &[u8], data: &[u8], signature: &[u8]) -> anyhow::Result<bool>
    where
        Self: Sized;

    /// Return serialized key rotation entries, empty if no rotations.
    ///
    /// Nodes that have rotated keys include their rotation chain so peers
    /// can verify identity continuity from genesis pubkey to current pubkey.
    /// Default returns empty -- nodes that haven't rotated don't send anything.
    fn rotation_chain(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Trait for Kyber-1024 KEM encryption operations on a node's identity.
///
/// Each node has a persistent Kyber-1024 keypair alongside its FALCON-1024
/// signing keypair. Together they form the node's dual-key identity:
/// - FALCON pubkey proves provenance (WHO created/sent something)
/// - Kyber pubkey enables access control (encrypt FOR this node, issue tokens to authorize decryption)
///
/// Implemented by TrustChain's `NodeIdentityKeys`, consumed by the asset pipeline
/// and handshake protocol.
pub trait NodeEncryptor: Send + Sync {
    /// Raw Kyber-1024 public key bytes for KEM encapsulation.
    fn encryption_public_key(&self) -> &[u8];

    /// Decapsulate a KEM ciphertext to recover the shared secret.
    ///
    /// Used when someone has encrypted an asset for this node — the node
    /// decapsulates to get the AES key, then can issue tokens (re-encrypted
    /// shared secrets) to authorize specific peers to decrypt.
    fn decapsulate(&self, kem_ciphertext: &[u8]) -> anyhow::Result<Vec<u8>>;
}

/// Trait for providing and validating Proof of State data during handshakes.
///
/// Implemented by BlockMatrix (which has blockchain state), consumed by STOQ
/// (which performs the bilateral handshake at protocol layer). STOQ sees proofs
/// as opaque bytes — it never imports BlockMatrix or TrustChain types directly.
#[async_trait::async_trait]
pub trait StateProofProvider: Send + Sync {
    /// Generate serialized state proof bytes for this node.
    ///
    /// The proof contains all four sub-proofs (PoSpace, PoStake, PoWork, PoTime)
    /// serialized into a single byte vector.
    async fn generate_proof(&self) -> anyhow::Result<Vec<u8>>;

    /// Validate serialized state proof bytes received from a peer.
    ///
    /// Returns true if all four sub-proofs pass validation.
    async fn validate_proof(&self, proof_bytes: &[u8]) -> anyhow::Result<bool>;
}
