// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Post-Quantum Node Identity
//!
//! Each node has a dual-key identity:
//! - **FALCON-1024** keypair for signing (proves WHO created/sent something)
//! - **Kyber-1024** keypair for encryption (enables asset access control via KEM tokens)
//!
//! The node ID is derived as `BLAKE3(falcon_public_key)`.
//!
//! Keys are stored as raw DER bytes on disk and loaded on startup.
//!
//! This module implements [`hypermesh_lib::NodeSigner`] and [`hypermesh_lib::NodeEncryptor`]
//! so that STOQ and the asset pipeline can use the identity without depending
//! on TrustChain directly.

use anyhow::{anyhow, Result};
use hypermesh_lib::{NodeEncryptor, NodeSigner};
use pqcrypto_falcon::falcon1024;
use pqcrypto_kyber::kyber1024;
use pqcrypto_traits::kem::{
    Ciphertext as KemCiphertext, PublicKey as KemPublicKey, SecretKey as KemSecretKey, SharedSecret,
};
use pqcrypto_traits::sign::{DetachedSignature, PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tracing::info;

/// Persistent dual-key identity for a HyperMesh node.
///
/// Contains both FALCON-1024 (signing) and Kyber-1024 (encryption) keypairs:
/// - **FALCON**: Proves provenance — signs state proofs, handshake challenges, blocks
/// - **Kyber**: Enables access control — peers encrypt assets using this node's Kyber
///   pubkey, node decapsulates to recover shared secret, issues tokens to authorize
///   specific peers to decrypt
///
/// The node ID is `BLAKE3(falcon_public_key)`.
pub struct FalconIdentity {
    /// Raw FALCON-1024 public key bytes (signing/verification)
    pub public_key: Vec<u8>,
    /// Raw FALCON-1024 secret key bytes
    secret_key: Vec<u8>,
    /// Raw Kyber-1024 public key bytes (KEM encapsulation)
    pub kyber_public_key: Vec<u8>,
    /// Raw Kyber-1024 secret key bytes (KEM decapsulation)
    kyber_secret_key: Vec<u8>,
    /// BLAKE3 hex digest of FALCON public_key — used as node ID
    pub node_id: String,
}

impl FalconIdentity {
    /// Generate a fresh dual-key identity (FALCON-1024 + Kyber-1024).
    pub fn generate() -> Self {
        let (pk, sk) = falcon1024::keypair();
        let pk_bytes = pk.as_bytes().to_vec();
        let sk_bytes = sk.as_bytes().to_vec();

        let (kyber_pk, kyber_sk) = kyber1024::keypair();
        let kyber_pk_bytes = kyber_pk.as_bytes().to_vec();
        let kyber_sk_bytes = kyber_sk.as_bytes().to_vec();

        let node_id = blake3::hash(&pk_bytes).to_hex().to_string();
        Self {
            public_key: pk_bytes,
            secret_key: sk_bytes,
            kyber_public_key: kyber_pk_bytes,
            kyber_secret_key: kyber_sk_bytes,
            node_id,
        }
    }

    /// Load an existing identity from `data_dir`, or generate and persist a new one.
    ///
    /// Persists 4 key files: FALCON (signing) + Kyber (encryption).
    /// If FALCON keys exist but Kyber keys don't (upgrade path), generates
    /// Kyber keys and persists them alongside the existing FALCON keys.
    pub fn load_or_create(data_dir: &Path) -> Result<Self> {
        hypermesh_lib::private_dir(data_dir).map_err(|e| {
            anyhow!(
                "The folder with the node's keys, {}, cannot be closed to other users: {e}",
                data_dir.display()
            )
        })?;
        let pk_path = data_dir.join("falcon_pubkey.der");
        let sk_path = data_dir.join("falcon_secretkey.der");
        let kyber_pk_path = data_dir.join("kyber_pubkey.der");
        let kyber_sk_path = data_dir.join("kyber_secretkey.der");

        if pk_path.exists() && sk_path.exists() {
            let pk_bytes = std::fs::read(&pk_path)
                .map_err(|e| anyhow!("Failed to read FALCON public key: {e}"))?;
            let sk_bytes = std::fs::read(&sk_path)
                .map_err(|e| anyhow!("Failed to read FALCON secret key: {e}"))?;

            // Validate FALCON key sizes
            if pk_bytes.len() != falcon1024::public_key_bytes() {
                return Err(anyhow!(
                    "FALCON public key size mismatch: expected {}, got {}",
                    falcon1024::public_key_bytes(),
                    pk_bytes.len()
                ));
            }
            if sk_bytes.len() != falcon1024::secret_key_bytes() {
                return Err(anyhow!(
                    "FALCON secret key size mismatch: expected {}, got {}",
                    falcon1024::secret_key_bytes(),
                    sk_bytes.len()
                ));
            }

            // Load or generate Kyber keys (upgrade path for existing nodes)
            let (kyber_pk_bytes, kyber_sk_bytes) = if kyber_pk_path.exists()
                && kyber_sk_path.exists()
            {
                let kpk = std::fs::read(&kyber_pk_path)
                    .map_err(|e| anyhow!("Failed to read Kyber public key: {e}"))?;
                let ksk = std::fs::read(&kyber_sk_path)
                    .map_err(|e| anyhow!("Failed to read Kyber secret key: {e}"))?;

                if kpk.len() != kyber1024::public_key_bytes() {
                    return Err(anyhow!(
                        "Kyber public key size mismatch: expected {}, got {}",
                        kyber1024::public_key_bytes(),
                        kpk.len()
                    ));
                }
                if ksk.len() != kyber1024::secret_key_bytes() {
                    return Err(anyhow!(
                        "Kyber secret key size mismatch: expected {}, got {}",
                        kyber1024::secret_key_bytes(),
                        ksk.len()
                    ));
                }
                (kpk, ksk)
            } else {
                info!("Generating Kyber-1024 encryption keys (upgrade from FALCON-only identity)");
                let (kpk, ksk) = kyber1024::keypair();
                let kpk_bytes = kpk.as_bytes().to_vec();
                let ksk_bytes = ksk.as_bytes().to_vec();
                std::fs::write(&kyber_pk_path, &kpk_bytes)
                    .map_err(|e| anyhow!("Failed to write Kyber public key: {e}"))?;
                std::fs::write(&kyber_sk_path, &ksk_bytes)
                    .map_err(|e| anyhow!("Failed to write Kyber secret key: {e}"))?;
                (kpk_bytes, ksk_bytes)
            };

            let node_id = blake3::hash(&pk_bytes).to_hex().to_string();
            info!("Loaded dual-key identity from {}", data_dir.display());
            Ok(Self {
                public_key: pk_bytes,
                secret_key: sk_bytes,
                kyber_public_key: kyber_pk_bytes,
                kyber_secret_key: kyber_sk_bytes,
                node_id,
            })
        } else {
            let identity = Self::generate();
            std::fs::write(&pk_path, &identity.public_key)
                .map_err(|e| anyhow!("Failed to write FALCON public key: {e}"))?;
            std::fs::write(&sk_path, &identity.secret_key)
                .map_err(|e| anyhow!("Failed to write FALCON secret key: {e}"))?;
            std::fs::write(&kyber_pk_path, &identity.kyber_public_key)
                .map_err(|e| anyhow!("Failed to write Kyber public key: {e}"))?;
            std::fs::write(&kyber_sk_path, &identity.kyber_secret_key)
                .map_err(|e| anyhow!("Failed to write Kyber secret key: {e}"))?;
            info!("Generated new dual-key identity at {}", data_dir.display());
            Ok(identity)
        }
    }

    /// Return the raw FALCON secret key bytes.
    pub fn secret_key_bytes(&self) -> &[u8] {
        &self.secret_key
    }

    /// Return the raw Kyber secret key bytes.
    pub fn kyber_secret_key_bytes(&self) -> &[u8] {
        &self.kyber_secret_key
    }

    /// Rotate keys: generate new FALCON-1024 + Kyber-1024 keypair, sign the
    /// transition with the old FALCON key.
    ///
    /// Returns `(KeyRotationEntry, new_identity)`. The new identity's `node_id`
    /// will be `BLAKE3(new_falcon_pubkey)` -- the **caller** must override it
    /// to the genesis-derived node ID before persisting. The rotation entry
    /// records the cryptographic proof of authorized key change (§6.2.2).
    pub fn rotate_keys(
        &self,
        block_index: u64,
        reason: KeyRotationReason,
    ) -> Result<(KeyRotationEntry, FalconIdentity)> {
        let new_identity = FalconIdentity::generate();

        let old_pubkey_hash = *blake3::hash(&self.public_key).as_bytes();

        let entry = KeyRotationEntry {
            old_pubkey_hash,
            new_pubkey: new_identity.public_key.clone(),
            new_kyber_pubkey: new_identity.kyber_public_key.clone(),
            rotation_signature: Vec::new(), // placeholder, filled below
            block_index,
            reason,
        };

        let message = entry.rotation_message();
        let sk = falcon1024::SecretKey::from_bytes(&self.secret_key)
            .map_err(|e| anyhow!("Invalid old FALCON secret key: {e}"))?;
        let sig = falcon1024::detached_sign(&message, &sk);
        let entry = KeyRotationEntry {
            rotation_signature: sig.as_bytes().to_vec(),
            ..entry
        };

        Ok((entry, new_identity))
    }

    /// Verify a key rotation chain from genesis to current.
    ///
    /// Each entry must have a valid `rotation_signature` produced by the
    /// previous key. Returns `Ok(true)` if the entire chain is valid,
    /// `Ok(false)` if any signature or hash check fails.
    pub fn verify_rotation_chain(
        genesis_pubkey: &[u8],
        rotations: &[KeyRotationEntry],
    ) -> Result<bool> {
        let mut current_key = genesis_pubkey.to_vec();

        for (i, entry) in rotations.iter().enumerate() {
            // Verify old_pubkey_hash matches BLAKE3 of current key
            let expected_hash = *blake3::hash(&current_key).as_bytes();
            if entry.old_pubkey_hash != expected_hash {
                info!("Rotation chain entry {i}: old_pubkey_hash mismatch");
                return Ok(false);
            }

            let message = entry.rotation_message();
            let pk = falcon1024::PublicKey::from_bytes(&current_key)
                .map_err(|e| anyhow!("Invalid FALCON public key at rotation {i}: {e}"))?;
            let sig = falcon1024::DetachedSignature::from_bytes(&entry.rotation_signature)
                .map_err(|e| anyhow!("Invalid FALCON signature at rotation {i}: {e}"))?;

            if falcon1024::verify_detached_signature(&sig, &message, &pk).is_err() {
                info!("Rotation chain entry {i}: signature verification failed");
                return Ok(false);
            }

            current_key = entry.new_pubkey.clone();
        }

        Ok(true)
    }
}

/// Represents a key rotation event stored as a BlockAssetEntry.
///
/// Per §6.2.2: old key signs authorization of new key, recorded on-chain.
/// The node_id does NOT change -- it remains `BLAKE3(genesis_falcon_pubkey)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRotationEntry {
    /// BLAKE3 hash of the outgoing FALCON public key.
    pub old_pubkey_hash: [u8; 32],
    /// Full incoming FALCON-1024 public key (1793 bytes).
    pub new_pubkey: Vec<u8>,
    /// Full incoming Kyber-1024 public key (1568 bytes).
    pub new_kyber_pubkey: Vec<u8>,
    /// Old key signs `BLAKE3(old_pubkey_hash || new_pubkey || new_kyber_pubkey || block_index)`.
    pub rotation_signature: Vec<u8>,
    /// Block index at which this rotation was recorded.
    pub block_index: u64,
    /// Reason for the rotation.
    pub reason: KeyRotationReason,
}

impl KeyRotationEntry {
    /// Build the canonical message that is signed during rotation.
    ///
    /// Format: `old_pubkey_hash || new_pubkey || new_kyber_pubkey || block_index_le`
    pub fn rotation_message(&self) -> Vec<u8> {
        let mut msg =
            Vec::with_capacity(32 + self.new_pubkey.len() + self.new_kyber_pubkey.len() + 8);
        msg.extend_from_slice(&self.old_pubkey_hash);
        msg.extend_from_slice(&self.new_pubkey);
        msg.extend_from_slice(&self.new_kyber_pubkey);
        msg.extend_from_slice(&self.block_index.to_le_bytes());
        msg
    }
}

/// Reason for a key rotation event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum KeyRotationReason {
    /// Periodic scheduled rotation.
    Scheduled,
    /// Key compromise detected.
    Compromise,
    /// Cryptographic upgrade.
    Upgrade,
    /// Recovery from lost key material.
    Recovery,
}

impl NodeEncryptor for FalconIdentity {
    fn encryption_public_key(&self) -> &[u8] {
        &self.kyber_public_key
    }

    fn decapsulate(&self, kem_ciphertext: &[u8]) -> Result<Vec<u8>> {
        let sk = kyber1024::SecretKey::from_bytes(&self.kyber_secret_key)
            .map_err(|e| anyhow!("Invalid Kyber secret key: {e}"))?;
        let ct = kyber1024::Ciphertext::from_bytes(kem_ciphertext)
            .map_err(|e| anyhow!("Invalid Kyber KEM ciphertext: {e}"))?;
        let shared_secret = kyber1024::decapsulate(&ct, &sk);
        Ok(shared_secret.as_bytes().to_vec())
    }
}

impl NodeSigner for FalconIdentity {
    // rotation_chain() returns empty (default) — rotation history is on the
    // blockchain, not in the identity struct. A higher-level wrapper (in
    // blockmatrix) should implement NodeSigner by querying the chain for
    // KeyRotationEntry items and serializing them as JSON strings.

    fn node_id(&self) -> &str {
        &self.node_id
    }

    fn public_key_bytes(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>> {
        let sk = falcon1024::SecretKey::from_bytes(&self.secret_key)
            .map_err(|e| anyhow!("Invalid FALCON secret key: {e}"))?;
        let sig = falcon1024::detached_sign(data, &sk);
        Ok(sig.as_bytes().to_vec())
    }

    fn verify_signature(pubkey: &[u8], data: &[u8], signature: &[u8]) -> Result<bool> {
        let pk = falcon1024::PublicKey::from_bytes(pubkey)
            .map_err(|e| anyhow!("Invalid FALCON public key: {e}"))?;
        let sig = falcon1024::DetachedSignature::from_bytes(signature)
            .map_err(|e| anyhow!("Invalid FALCON signature: {e}"))?;
        Ok(falcon1024::verify_detached_signature(&sig, data, &pk).is_ok())
    }
}

#[cfg(test)]
#[path = "tests/identity.rs"]
mod tests;
