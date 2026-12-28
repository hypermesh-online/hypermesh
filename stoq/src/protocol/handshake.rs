// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! STOQ QUIC Handshake Integration with FALCON Quantum-Resistant Cryptography
//!
//! This module integrates FALCON signatures into the QUIC handshake process
//! for quantum-resistant authentication at the transport layer.

use anyhow::{anyhow, Result};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use std::sync::Arc;
use tracing::{debug, info, warn};

use super::pos_validator::{PosToken, PosTokenValidator, ValidationResult};
use crate::transport::falcon::{FalconPublicKey, FalconTransport};

mod cipher_suite;
mod session;
pub use cipher_suite::{CipherSuite, CipherSuiteProposal};
pub use session::{StoqCryptoSession, StoqTransportParams};

/// STOQ handshake extension for QUIC
pub struct StoqHandshakeExtension {
    /// FALCON transport for quantum-resistant crypto
    falcon_transport: Option<Arc<parking_lot::RwLock<FalconTransport>>>,

    /// Cached peer public keys
    peer_keys: Arc<dashmap::DashMap<String, FalconPublicKey>>,

    /// Whether to require FALCON authentication
    require_falcon: bool,

    /// Whether to use hybrid mode (FALCON + traditional)
    hybrid_mode: bool,

    /// PoS token validator
    pos_validator: Arc<PosTokenValidator>,
}

impl StoqHandshakeExtension {
    /// Create new handshake extension
    pub fn new(
        falcon_transport: Option<Arc<parking_lot::RwLock<FalconTransport>>>,
        require_falcon: bool,
        hybrid_mode: bool,
    ) -> Self {
        // Create PoS validator with 5-minute cache TTL
        let pos_validator = Arc::new(PosTokenValidator::new(std::time::Duration::from_secs(300)));

        Self {
            falcon_transport,
            peer_keys: Arc::new(dashmap::DashMap::new()),
            require_falcon,
            hybrid_mode,
            pos_validator,
        }
    }

    /// Add FALCON signature to handshake
    pub fn add_falcon_signature(&self, handshake_data: &[u8]) -> Result<Vec<u8>> {
        if let Some(falcon) = &self.falcon_transport {
            let falcon_guard = falcon.read();
            let signature = falcon_guard.sign_handshake_data(handshake_data)?;
            let exported = falcon_guard.export_signature(&signature);

            debug!(
                "Added FALCON signature to handshake: {} bytes",
                exported.len()
            );
            Ok(exported)
        } else if self.require_falcon {
            Err(anyhow!("FALCON required but not available"))
        } else {
            Ok(Vec::new())
        }
    }

    /// Verify FALCON signature in handshake
    pub fn verify_falcon_signature(
        &self,
        peer_id: &str,
        signature_data: &[u8],
        handshake_data: &[u8],
    ) -> Result<bool> {
        if let Some(falcon) = &self.falcon_transport {
            let falcon_guard = falcon.read();
            let signature = falcon_guard.import_signature(signature_data)?;

            // Check if we have the peer's public key
            if let Some(peer_key) = self.peer_keys.get(peer_id) {
                let engine = crate::transport::falcon::FalconEngine::new(peer_key.variant);
                let valid = engine.verify(&peer_key, &signature, handshake_data)?;

                if valid {
                    info!("FALCON signature verified for peer: {}", peer_id);
                } else {
                    warn!("FALCON signature verification failed for peer: {}", peer_id);
                }

                Ok(valid)
            } else {
                warn!("No public key for peer: {}", peer_id);
                Ok(false)
            }
        } else if self.require_falcon {
            Err(anyhow!("FALCON required but not available"))
        } else {
            Ok(true) // Pass if FALCON not required
        }
    }

    /// Export local FALCON public key for transport parameters
    pub fn export_public_key(&self) -> Result<Option<Vec<u8>>> {
        if let Some(falcon) = &self.falcon_transport {
            let falcon_guard = falcon.read();
            if let Some(public_key) = falcon_guard.get_local_public_key() {
                let mut buf = BytesMut::new();

                // Export key format
                buf.put_u8(match public_key.variant {
                    crate::transport::falcon::FalconVariant::Falcon512 => 0,
                    crate::transport::falcon::FalconVariant::Falcon1024 => 1,
                });
                buf.put_u32(public_key.key_data.len() as u32);
                buf.put_slice(&public_key.key_data);
                buf.put_u64(public_key.created_at);

                // Optional key ID
                if let Some(ref key_id) = public_key.key_id {
                    buf.put_u8(1); // Has key ID
                    buf.put_u32(key_id.len() as u32);
                    buf.put_slice(key_id.as_bytes());
                } else {
                    buf.put_u8(0); // No key ID
                }

                Ok(Some(buf.freeze().to_vec()))
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        }
    }

    /// Import peer's FALCON public key from transport parameters
    pub fn import_peer_key(&self, peer_id: String, key_data: &[u8]) -> Result<()> {
        if key_data.len() < 14 {
            // Minimum size
            return Err(anyhow!("Public key data too short"));
        }

        let mut buf = Bytes::copy_from_slice(key_data);

        let variant = match buf.get_u8() {
            0 => crate::transport::falcon::FalconVariant::Falcon512,
            1 => crate::transport::falcon::FalconVariant::Falcon1024,
            v => return Err(anyhow!("Unknown FALCON variant: {v}")),
        };

        let key_len = buf.get_u32() as usize;
        if buf.len() < key_len + 9 {
            // key_len + 8 (timestamp) + 1 (key_id flag)
            return Err(anyhow!("Public key truncated"));
        }

        let key_bytes = buf.split_to(key_len).to_vec();
        let created_at = buf.get_u64();

        let mut public_key = FalconPublicKey::new(variant, key_bytes)?;
        public_key.created_at = created_at;

        // Read optional key ID
        if buf.has_remaining() && buf.get_u8() == 1 && buf.remaining() >= 4 {
            let id_len = buf.get_u32() as usize;
            if buf.len() >= id_len {
                let key_id = String::from_utf8_lossy(&buf.split_to(id_len)).to_string();
                public_key = public_key.with_key_id(key_id);
            }
        }

        self.peer_keys.insert(peer_id.clone(), public_key);
        debug!("Imported FALCON public key for peer: {}", peer_id);

        Ok(())
    }

    /// Create handshake authenticator combining traditional TLS and FALCON
    pub fn create_hybrid_authenticator(&self, tls_data: &[u8]) -> Result<Vec<u8>> {
        let mut auth = BytesMut::new();

        // Add traditional TLS data
        auth.put_u32(tls_data.len() as u32);
        auth.put_slice(tls_data);

        // Add FALCON signature if available
        if let Ok(falcon_sig) = self.add_falcon_signature(tls_data) {
            auth.put_u8(1); // Has FALCON
            auth.put_u32(falcon_sig.len() as u32);
            auth.put_slice(&falcon_sig);
        } else {
            auth.put_u8(0); // No FALCON
        }

        Ok(auth.freeze().to_vec())
    }

    /// Validate PoS token during handshake
    pub fn validate_pos_token(&self, token: &PosToken) -> Result<ValidationResult> {
        // Perform validation
        let result = self.pos_validator.validate_token(token)?;

        // Log validation result
        if result.is_valid {
            debug!(
                "PoS token validated successfully in {:?}",
                result.validation_time
            );
        } else {
            warn!(
                "PoS token validation failed: {:?} (took {:?})",
                result.errors, result.validation_time
            );
        }

        // Target <1ms validation overhead
        if result.validation_time > std::time::Duration::from_millis(1) {
            debug!(
                "PoS validation took longer than 1ms: {:?}",
                result.validation_time
            );
        }

        Ok(result)
    }

    /// Add PoS token validation to handshake flow.
    ///
    /// Returns `Ok(true)` when the handshake passes all checks, `Ok(false)` when
    /// a validation check fails gracefully (caller should reject the connection),
    /// and `Err` only on internal/unexpected failures.
    pub fn process_handshake_with_pos(
        &self,
        handshake_data: &[u8],
        pos_token: Option<&PosToken>,
    ) -> Result<bool> {
        // 1. Validate PoS token if provided
        if let Some(token) = pos_token {
            let validation_result = self.validate_pos_token(token)?;

            if !validation_result.is_valid {
                warn!(
                    "PoS token validation failed during handshake: {:?}",
                    validation_result.errors
                );
                return Ok(false);
            }
        }

        // 2. Verify FALCON signature if required
        if self.require_falcon {
            if let Some(falcon) = &self.falcon_transport {
                let falcon_guard = falcon.read();

                // Sign the handshake data and verify the round-trip to confirm
                // the local FALCON key is operational
                let signature = falcon_guard.sign_handshake_data(handshake_data)?;
                if let Some(pubkey) = falcon_guard.get_local_public_key() {
                    let engine = crate::transport::falcon::FalconEngine::new(pubkey.variant);
                    let valid = engine.verify(pubkey, &signature, handshake_data)?;
                    if !valid {
                        warn!("FALCON self-verification failed during handshake");
                        return Ok(false);
                    }
                    debug!("FALCON handshake verification succeeded");
                } else {
                    warn!("FALCON required but no local public key available");
                    return Ok(false);
                }
            } else {
                warn!("FALCON required but transport not configured");
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Get PoS validation metrics
    pub fn get_pos_metrics(&self) -> super::pos_validator::ValidationStats {
        self.pos_validator.get_metrics()
    }

    /// Verify hybrid authenticator
    pub fn verify_hybrid_authenticator(
        &self,
        peer_id: &str,
        auth_data: &[u8],
        expected_tls: &[u8],
    ) -> Result<bool> {
        if auth_data.len() < 5 {
            return Err(anyhow!("Authenticator too short"));
        }

        let mut buf = Bytes::copy_from_slice(auth_data);

        // Verify TLS data
        let tls_len = buf.get_u32() as usize;
        if buf.len() < tls_len + 1 {
            return Err(anyhow!("TLS data truncated"));
        }

        let tls_data = buf.split_to(tls_len);
        if tls_data != expected_tls {
            return Ok(false); // TLS mismatch
        }

        // Check for FALCON signature
        let has_falcon = buf.get_u8() == 1;
        if has_falcon {
            if buf.remaining() < 4 {
                return Err(anyhow!("FALCON signature header truncated"));
            }

            let falcon_len = buf.get_u32() as usize;
            if buf.len() < falcon_len {
                return Err(anyhow!("FALCON signature truncated"));
            }

            let falcon_sig = buf.split_to(falcon_len);
            let valid = self.verify_falcon_signature(peer_id, &falcon_sig, &tls_data)?;

            if self.hybrid_mode {
                // In hybrid mode, both must be valid
                Ok(valid)
            } else {
                // In non-hybrid mode, FALCON is optional enhancement
                Ok(true)
            }
        } else if self.require_falcon {
            Ok(false) // FALCON required but not present
        } else {
            Ok(true) // FALCON not required
        }
    }
}

#[cfg(test)]
#[path = "tests/handshake.rs"]
mod tests;
