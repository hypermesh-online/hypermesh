// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! FALCON Quantum-Resistant Cryptography for STOQ Transport
//!
//! FALCON-1024 signatures at the QUIC transport layer. The signing itself is
//! [`hypermesh_lib::sign`]'s.

use anyhow::{anyhow, Result};
use bytes::{BufMut, BytesMut};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

use hypermesh_lib::sign::{self, SigningKey};

/// FALCON signature algorithm parameters for STOQ transport
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FalconVariant {
    /// FALCON-1024 (NIST security level V)
    Falcon1024,
}

impl FalconVariant {
    /// Get the public key size in bytes
    pub fn public_key_size(&self) -> usize {
        sign::PUBLIC
    }

    /// Get the private key size in bytes
    pub fn private_key_size(&self) -> usize {
        sign::SECRET
    }

    /// Get the largest size of a signature in bytes
    pub fn signature_size(&self) -> usize {
        sign::SIGNATURE
    }

    /// Get the security level in bits
    pub fn security_level(&self) -> u32 {
        256
    }

    /// What stands for it on the wire. 0 was FALCON-512, which is no longer taken.
    pub(crate) fn wire(&self) -> u8 {
        1
    }

    pub(crate) fn from_wire(byte: u8) -> Result<Self> {
        match byte {
            1 => Ok(Self::Falcon1024),
            v => Err(anyhow!("Unknown FALCON variant: {v}")),
        }
    }
}

/// FALCON public key for verification
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FalconPublicKey {
    /// The public key variant
    pub variant: FalconVariant,
    /// Raw public key bytes
    pub key_data: Vec<u8>,
    /// Key generation timestamp
    pub created_at: u64,
    /// Optional key identifier
    pub key_id: Option<String>,
}

impl FalconPublicKey {
    /// Create a new FALCON public key
    pub fn new(variant: FalconVariant, key_data: Vec<u8>) -> Result<Self> {
        if key_data.len() != variant.public_key_size() {
            return Err(anyhow!(
                "Invalid public key size: expected {}, got {}",
                variant.public_key_size(),
                key_data.len()
            ));
        }

        Ok(Self {
            variant,
            key_data,
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            key_id: None,
        })
    }

    /// Set the key identifier
    pub fn with_key_id(mut self, key_id: String) -> Self {
        self.key_id = Some(key_id);
        self
    }

    /// Get the key fingerprint
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(&self.key_data);
        hasher.finalize().into()
    }
}

/// FALCON private key for signing
#[derive(Debug, Clone)]
pub struct FalconPrivateKey {
    /// The private key variant
    pub variant: FalconVariant,
    /// Raw private key bytes (sensitive data)
    key_data: Vec<u8>,
    /// Associated public key
    pub public_key: FalconPublicKey,
}

impl FalconPrivateKey {
    /// Create a new FALCON private key
    pub fn new(
        variant: FalconVariant,
        key_data: Vec<u8>,
        public_key: FalconPublicKey,
    ) -> Result<Self> {
        if key_data.len() != variant.private_key_size() {
            return Err(anyhow!(
                "Invalid private key size: expected {}, got {}",
                variant.private_key_size(),
                key_data.len()
            ));
        }

        Ok(Self {
            variant,
            key_data,
            public_key,
        })
    }

    /// Get reference to the private key data (use carefully)
    pub(crate) fn key_data(&self) -> &[u8] {
        &self.key_data
    }
}

/// FALCON digital signature
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FalconSignature {
    /// The signature variant used
    pub variant: FalconVariant,
    /// Raw signature bytes
    pub signature_data: Vec<u8>,
    /// Message hash that was signed
    pub message_hash: [u8; 32],
    /// Timestamp when signature was created
    pub signed_at: u64,
}

impl FalconSignature {
    /// Create a new FALCON signature
    pub fn new(
        variant: FalconVariant,
        signature_data: Vec<u8>,
        message_hash: [u8; 32],
    ) -> Result<Self> {
        if signature_data.len() > variant.signature_size() {
            return Err(anyhow!(
                "Invalid signature size: expected <= {}, got {}",
                variant.signature_size(),
                signature_data.len()
            ));
        }

        Ok(Self {
            variant,
            signature_data,
            message_hash,
            signed_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        })
    }
}

/// FALCON cryptographic engine for STOQ transport
pub struct FalconEngine {
    /// Default variant to use
    variant: FalconVariant,
    /// Key cache for performance
    key_cache: HashMap<String, FalconPublicKey>,
}

impl FalconEngine {
    /// Create a new FALCON engine
    pub fn new(variant: FalconVariant) -> Self {
        Self {
            variant,
            key_cache: HashMap::new(),
        }
    }

    /// Generate a new FALCON key pair
    pub fn generate_keypair(&self) -> Result<(FalconPrivateKey, FalconPublicKey)> {
        let key = SigningKey::generate();
        let public_key_data = key.public_key().to_vec();
        let private_key_data = key.secret_bytes().to_vec();

        let public_key = FalconPublicKey::new(self.variant, public_key_data)?;
        let private_key =
            FalconPrivateKey::new(self.variant, private_key_data, public_key.clone())?;

        Ok((private_key, public_key))
    }

    /// Sign data with a FALCON private key
    pub fn sign(&self, private_key: &FalconPrivateKey, data: &[u8]) -> Result<FalconSignature> {
        // Hash the data
        let mut hasher = Sha256::new();
        hasher.update(data);
        let message_hash: [u8; 32] = hasher.finalize().into();

        let signature_data = sign::sign(private_key.key_data(), &message_hash)?;
        FalconSignature::new(private_key.variant, signature_data, message_hash)
    }

    /// Verify a FALCON signature
    pub fn verify(
        &self,
        public_key: &FalconPublicKey,
        signature: &FalconSignature,
        data: &[u8],
    ) -> Result<bool> {
        // Verify signature variant matches key variant
        if public_key.variant != signature.variant {
            return Ok(false);
        }

        // Hash the data and verify it matches the signature
        let mut hasher = Sha256::new();
        hasher.update(data);
        let computed_hash: [u8; 32] = hasher.finalize().into();

        if computed_hash != signature.message_hash {
            return Ok(false);
        }

        let (key, signed) = (&public_key.key_data, &signature.signature_data);
        match sign::check(key, &computed_hash, signed) {
            Ok(()) => Ok(true),
            Err(sign::SignatureError::Wrong) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Cache a public key for performance
    pub fn cache_public_key(&mut self, key_id: String, public_key: FalconPublicKey) {
        self.key_cache.insert(key_id, public_key);
    }

    /// Get a cached public key
    pub fn get_cached_public_key(&self, key_id: &str) -> Option<&FalconPublicKey> {
        self.key_cache.get(key_id)
    }

    /// Clear the key cache
    pub fn clear_cache(&mut self) {
        self.key_cache.clear();
    }
}

impl Default for FalconEngine {
    fn default() -> Self {
        Self::new(FalconVariant::Falcon1024)
    }
}

/// Sign arbitrary certificate data with a FALCON-1024 private key.
///
/// Thin wrapper around [`FalconEngine::sign`] for use by TrustChain
/// certificate issuance — signs the DER-encoded certificate bytes so
/// the receiver can verify the issuer used a post-quantum key.
pub fn sign_certificate_data(
    data: &[u8],
    private_key: &FalconPrivateKey,
) -> Result<FalconSignature> {
    let engine = FalconEngine::new(private_key.variant);
    engine.sign(private_key, data)
}

/// Verify a FALCON signature over certificate data.
///
/// Returns `true` if the signature is valid for the given data and public key.
pub fn verify_certificate_signature(
    data: &[u8],
    signature: &FalconSignature,
    public_key: &FalconPublicKey,
) -> Result<bool> {
    let engine = FalconEngine::new(public_key.variant);
    engine.verify(public_key, signature, data)
}

/// FALCON transport integration for QUIC handshake
pub struct FalconTransport {
    /// FALCON cryptographic engine
    engine: FalconEngine,
    /// Local private key for signing
    private_key: Option<FalconPrivateKey>,
    /// Local public key
    public_key: Option<FalconPublicKey>,
    /// Trusted public keys for verification
    trusted_keys: HashMap<String, FalconPublicKey>,
}

impl FalconTransport {
    /// Create a new FALCON transport
    pub fn new(variant: FalconVariant) -> Self {
        Self {
            engine: FalconEngine::new(variant),
            private_key: None,
            public_key: None,
            trusted_keys: HashMap::new(),
        }
    }

    /// Generate and set local key pair
    pub fn generate_local_keypair(&mut self) -> Result<()> {
        let (private_key, public_key) = self.engine.generate_keypair()?;
        self.private_key = Some(private_key);
        self.public_key = Some(public_key);
        Ok(())
    }

    /// Set local key pair
    pub fn set_local_keypair(
        &mut self,
        private_key: FalconPrivateKey,
        public_key: FalconPublicKey,
    ) {
        self.private_key = Some(private_key);
        self.public_key = Some(public_key);
    }

    /// Add a trusted public key
    pub fn add_trusted_key(&mut self, key_id: String, public_key: FalconPublicKey) {
        self.trusted_keys.insert(key_id.clone(), public_key.clone());
        self.engine.cache_public_key(key_id, public_key);
    }

    /// Sign QUIC handshake data
    pub fn sign_handshake_data(&self, data: &[u8]) -> Result<FalconSignature> {
        let private_key = self
            .private_key
            .as_ref()
            .ok_or_else(|| anyhow!("No private key available for signing"))?;
        self.engine.sign(private_key, data)
    }

    /// Verify QUIC handshake signature
    pub fn verify_handshake_signature(
        &self,
        key_id: &str,
        signature: &FalconSignature,
        data: &[u8],
    ) -> Result<bool> {
        let public_key = self
            .trusted_keys
            .get(key_id)
            .ok_or_else(|| anyhow!("Unknown public key: {key_id}"))?;
        self.engine.verify(public_key, signature, data)
    }

    /// Get local public key
    pub fn get_local_public_key(&self) -> Option<&FalconPublicKey> {
        self.public_key.as_ref()
    }

    /// Export FALCON signature for QUIC wire format
    pub fn export_signature(&self, signature: &FalconSignature) -> Vec<u8> {
        let mut buffer = BytesMut::new();

        // Write variant (1 byte)
        buffer.put_u8(signature.variant.wire());

        // Write signature length (2 bytes)
        buffer.put_u16(signature.signature_data.len() as u16);

        // Write signature data
        buffer.put_slice(&signature.signature_data);

        // Write message hash (32 bytes)
        buffer.put_slice(&signature.message_hash);

        // Write timestamp (8 bytes)
        buffer.put_u64(signature.signed_at);

        buffer.freeze().to_vec()
    }

    /// Import FALCON signature from QUIC wire format
    pub fn import_signature(&self, data: &[u8]) -> Result<FalconSignature> {
        if data.len() < 43 {
            // Minimum: 1 (variant) + 2 (length) + 32 (hash) + 8 (timestamp)
            return Err(anyhow!("Signature data too short: {} bytes", data.len()));
        }

        let variant = FalconVariant::from_wire(data[0])?;

        let sig_len = u16::from_be_bytes([data[1], data[2]]) as usize;

        if data.len() < 3 + sig_len + 40 {
            // 3 (header) + sig_len + 32 (hash) + 8 (timestamp)
            return Err(anyhow!("Signature data truncated"));
        }

        let signature_data = data[3..3 + sig_len].to_vec();
        let message_hash: [u8; 32] = data[3 + sig_len..3 + sig_len + 32]
            .try_into()
            .map_err(|_| anyhow!("Invalid message hash"))?;
        let signed_at = u64::from_be_bytes(
            data[3 + sig_len + 32..3 + sig_len + 40]
                .try_into()
                .map_err(|_| anyhow!("Invalid timestamp"))?,
        );

        Ok(FalconSignature {
            variant,
            signature_data,
            message_hash,
            signed_at,
        })
    }
}

#[cfg(test)]
#[path = "tests/falcon.rs"]
mod tests;
