// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What is checked in a certificate without asking anybody.

use anyhow::Result;
use std::time::SystemTime;
use tracing::{debug, info, warn};

use super::TrustChainClient;
use crate::transport::falcon;
use crate::transport::falcon::{verify_certificate_signature, FalconSignature, FalconVariant};

impl TrustChainClient {
    /// SECURITY: Validate certificate structure and basic constraints
    pub(super) fn validate_certificate_structure(&self, cert_der: &[u8]) -> Result<bool> {
        match x509_parser::parse_x509_certificate(cert_der) {
            Ok((_, cert)) => {
                if cert.tbs_certificate.subject.iter_common_name().count() == 0 {
                    return Ok(false);
                }
                if let Ok(Some(key_usage)) = cert.tbs_certificate.key_usage() {
                    if !key_usage.value.digital_signature() || !key_usage.value.key_encipherment() {
                        debug!("Certificate missing required key usage flags");
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Err(_) => {
                debug!("Failed to parse certificate DER structure");
                Ok(false)
            }
        }
    }

    /// SECURITY: Validate certificate expiration with time tolerance
    pub(super) fn validate_certificate_expiration(&self, cert_der: &[u8]) -> Result<bool> {
        match x509_parser::parse_x509_certificate(cert_der) {
            Ok((_, cert)) => {
                let now = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)?
                    .as_secs() as i64;

                let tolerance = 5 * 60; // 5-minute clock skew tolerance

                let not_before = cert.tbs_certificate.validity.not_before.timestamp();
                let not_after = cert.tbs_certificate.validity.not_after.timestamp();

                if now < (not_before - tolerance) {
                    debug!("Certificate not yet valid (clock skew considered)");
                    return Ok(false);
                }
                if now > (not_after + tolerance) {
                    debug!("Certificate expired (clock skew considered)");
                    return Ok(false);
                }
                Ok(true)
            }
            Err(_) => {
                debug!("Failed to parse certificate for expiration check");
                Ok(false)
            }
        }
    }

    /// Validate FALCON-1024 signature embedded in certificate metadata.
    ///
    /// Authenticated certificates carry a FALCON-1024 signature over the
    /// certificate DER in their metadata field. This method deserializes
    /// the metadata, reconstructs the FALCON public key and signature,
    /// and verifies the signature matches the certificate bytes.
    ///
    /// Returns `Ok(true)` if the signature is valid, `Ok(false)` if
    /// metadata is missing or signature verification fails.
    pub fn validate_falcon_certificate_signature(
        &self,
        cert_der: &[u8],
        metadata: Option<&[u8]>,
    ) -> Result<bool> {
        let meta_bytes = match metadata {
            Some(m) => m,
            None => {
                debug!("No metadata present — cannot verify FALCON signature");
                return Ok(false);
            }
        };

        let falcon_meta: FalconCertMetadata = match serde_json::from_slice(meta_bytes) {
            Ok(m) => m,
            Err(e) => {
                debug!("Failed to parse FALCON cert metadata: {e}");
                return Ok(false);
            }
        };

        // Reconstruct the public key
        let public_key =
            falcon::FalconPublicKey::new(FalconVariant::Falcon1024, falcon_meta.public_key)?;

        // Reconstruct the signature
        let signature = FalconSignature::new(
            FalconVariant::Falcon1024,
            falcon_meta.signature,
            falcon_meta.message_hash,
        )?;

        // Verify: FALCON signature over the certificate DER bytes
        let valid = verify_certificate_signature(cert_der, &signature, &public_key)?;

        if valid {
            info!("FALCON-1024 certificate signature verified successfully");
        } else {
            warn!("FALCON-1024 certificate signature verification FAILED");
        }

        Ok(valid)
    }

    /// SECURITY: Validate certificate cryptographic strength
    pub(super) fn validate_certificate_crypto_strength(&self, cert_der: &[u8]) -> Result<bool> {
        match x509_parser::parse_x509_certificate(cert_der) {
            Ok((_, cert)) => {
                let sig_alg = &cert.signature_algorithm.algorithm;

                if sig_alg == &x509_parser::oid_registry::OID_PKCS1_MD5WITHRSAENC
                    || sig_alg == &x509_parser::oid_registry::OID_PKCS1_SHA1WITHRSA
                {
                    debug!("Certificate uses weak signature algorithm");
                    return Ok(false);
                }

                let alg_oid = cert
                    .tbs_certificate
                    .subject_pki
                    .algorithm
                    .algorithm
                    .to_id_string();
                if alg_oid.contains("1.2.840.113549.1.1") {
                    debug!("RSA algorithm detected: {}", alg_oid);
                }

                Ok(true)
            }
            Err(_) => {
                debug!("Failed to parse certificate for crypto strength check");
                Ok(false)
            }
        }
    }
}

/// Metadata embedded in certificate's `metadata` field carrying
/// the FALCON-1024 signature over the certificate DER bytes.
///
/// Peers deserialize this from the `StoqNodeCertificate::metadata`
/// field and call [`TrustChainClient::validate_falcon_certificate_signature`]
/// to verify post-quantum authenticity.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FalconCertMetadata {
    /// Raw FALCON-1024 signature bytes
    pub signature: Vec<u8>,
    /// SHA-256 hash of the signed data (certificate DER)
    pub message_hash: [u8; 32],
    /// FALCON-1024 public key bytes for verification
    pub public_key: Vec<u8>,
    /// Timestamp when the signature was created
    pub signed_at: u64,
    /// Optional application-specific metadata from the original request
    pub app_metadata: Option<Vec<u8>>,
}
