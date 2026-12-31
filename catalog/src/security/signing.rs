// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Package Signing and Verification Module
//!
//! A package is signed with the key that the publisher's certificate names ([`hypermesh_lib::sign`]).

use anyhow::{anyhow, Context, Result};
use hypermesh_lib::sign;
use serde::{Deserialize, Serialize};
use sha2::{Digest as ShaDigest, Sha256};
use std::sync::Arc;
use tracing::{debug, info, warn};
use x509_parser::prelude::*;

/// Convert x509_parser's ASN1Time to chrono DateTime<Utc>
fn asn1_time_to_chrono(asn1: &x509_parser::time::ASN1Time) -> chrono::DateTime<chrono::Utc> {
    let offset_dt = asn1.to_datetime();
    let unix_ts = offset_dt.unix_timestamp();
    chrono::DateTime::from_timestamp(unix_ts, 0).unwrap_or_else(chrono::Utc::now)
}

use super::trustchain::TrustChainIntegration;
use super::{CertificateValidity, PublisherIdentity, PublisherType};
use crate::assets::{AssetPackage, AssetPackageId};

/// Package signature with quantum-resistant algorithms
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageSignature {
    /// Signature algorithm used
    pub algorithm: SignatureAlgorithm,
    /// Signature bytes
    pub signature: Vec<u8>,
    /// Publisher certificate (DER encoded)
    pub certificate: Vec<u8>,
    /// Certificate chain
    pub certificate_chain: Vec<Vec<u8>>,
    /// Package hash that was signed
    pub package_hash: PackageHash,
    /// Signature timestamp
    pub signed_at: chrono::DateTime<chrono::Utc>,
    /// Signature metadata
    pub metadata: SignatureMetadata,
}

/// Signature algorithms supported
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SignatureAlgorithm {
    /// FALCON-1024 post-quantum signature
    Falcon1024,
}

/// Package hash information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageHash {
    /// Hash algorithm used
    pub algorithm: HashAlgorithm,
    /// Hash value
    pub hash: Vec<u8>,
    /// Content included in hash
    pub content_type: ContentHashType,
}

/// Hash algorithms - used only for package content digest
/// Actual signatures use FALCON at STOQ transport level
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum HashAlgorithm {
    /// BLAKE3 (primary, whitepaper-aligned)
    Blake3,
    /// SHA-256 (legacy, cert fingerprints only)
    Sha256,
}

/// Content included in hash
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ContentHashType {
    /// Full package content
    FullPackage,
    /// Only metadata
    MetadataOnly,
    /// Merkle tree root
    MerkleRoot,
}

/// Signature metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignatureMetadata {
    /// Signing tool version
    pub tool_version: String,
    /// Additional claims
    pub claims: std::collections::HashMap<String, String>,
    /// Signature format version
    pub format_version: u32,
}

/// Package signer for creating signatures using FALCON-1024
pub struct PackageSigner {
    /// TrustChain integration
    trustchain: Arc<TrustChainIntegration>,
}

impl PackageSigner {
    /// Create new package signer
    pub async fn new(trustchain: Arc<TrustChainIntegration>) -> Result<Self> {
        Ok(Self { trustchain })
    }

    /// Sign a package
    pub async fn sign_package(
        &self,
        package: &AssetPackage,
        certificate: &[u8],
        private_key: &[u8],
    ) -> Result<PackageSignature> {
        info!("Signing package {}", package.get_package_id());

        // Calculate package hash
        let package_hash = self.calculate_package_hash(package)?;

        let signature_bytes =
            sign::sign(private_key, &package_hash.hash).context("Failed to sign the package")?;

        // Validate certificate with TrustChain
        let validation = self
            .trustchain
            .validate_certificate(certificate)
            .await
            .context("Failed to validate signing certificate")?;

        if !validation.valid {
            return Err(anyhow!(
                "Signing certificate is not valid: {:?}",
                validation.errors
            ));
        }

        // Create signature object
        let signature = PackageSignature {
            algorithm: SignatureAlgorithm::Falcon1024,
            signature: signature_bytes,
            certificate: certificate.to_vec(),
            certificate_chain: vec![], // TODO: Include full chain
            package_hash,
            signed_at: chrono::Utc::now(),
            metadata: SignatureMetadata {
                tool_version: env!("CARGO_PKG_VERSION").to_string(),
                claims: std::collections::HashMap::new(),
                format_version: 1,
            },
        };

        info!("Successfully signed package {}", package.get_package_id());

        Ok(signature)
    }

    /// Calculate package hash for content integrity only
    /// Note: Actual signatures use FALCON-1024 at STOQ transport level
    fn calculate_package_hash(&self, package: &AssetPackage) -> Result<PackageHash> {
        // Serialize package for hashing
        let package_bytes = self.serialize_package_for_signing(package)?;

        // Use BLAKE3 for content digest (integrity checking only)
        // The actual cryptographic signature is done with FALCON-1024
        let hash = blake3::hash(&package_bytes);

        Ok(PackageHash {
            algorithm: HashAlgorithm::Blake3,
            hash: hash.as_bytes().to_vec(),
            content_type: ContentHashType::FullPackage,
        })
    }

    /// Serialize package for signing (deterministic)
    fn serialize_package_for_signing(&self, package: &AssetPackage) -> Result<Vec<u8>> {
        // Create a deterministic representation of the package
        #[derive(Serialize)]
        struct SignablePackage<'a> {
            id: AssetPackageId,
            name: &'a str,
            version: &'a str,
            description: &'a str,
            main_content: &'a str,
            file_count: usize,
            binary_count: usize,
            total_size: usize,
        }

        let signable = SignablePackage {
            id: package.get_package_id(),
            name: &package.metadata().name,
            version: &package.metadata().version,
            description: package.metadata().description.as_deref().unwrap_or(""),
            main_content: &package.content.main_content,
            file_count: package.content.file_contents.len(),
            binary_count: package.content.binary_contents.len(),
            total_size: package.calculate_size(),
        };

        // Use canonical JSON serialization
        serde_json::to_vec(&signable).context("Failed to serialize package for signing")
    }
}

/// Signature verifier for validating package signatures
pub struct SignatureVerifier {
    /// TrustChain integration
    trustchain: Arc<TrustChainIntegration>,
}

/// Signature verification result
#[derive(Debug, Clone)]
pub struct VerificationResult {
    /// Is signature valid
    pub valid: bool,
    /// Certificate validation status
    pub certificate_valid: bool,
    /// Publisher information from certificate
    pub publisher: Option<PublisherIdentity>,
    /// Verification errors
    pub errors: Vec<String>,
    /// Verification warnings
    pub warnings: Vec<String>,
}

impl SignatureVerifier {
    /// Create new signature verifier
    pub async fn new(trustchain: Arc<TrustChainIntegration>) -> Result<Self> {
        Ok(Self { trustchain })
    }

    /// Verify package signature
    pub async fn verify_package(&self, package: &AssetPackage) -> Result<VerificationResult> {
        let mut result = VerificationResult {
            valid: false,
            certificate_valid: false,
            publisher: None,
            errors: vec![],
            warnings: vec![],
        };

        // Get signature from package
        let signature = package
            .get_signature()
            .ok_or_else(|| anyhow!("Package is not signed"))?;

        debug!(
            "Verifying signature for package {} with algorithm {:?}",
            package.get_package_id(),
            signature.algorithm
        );

        // Validate certificate
        let cert_validation = self
            .trustchain
            .validate_certificate(&signature.certificate)
            .await
            .context("Failed to validate certificate")?;

        result.certificate_valid = cert_validation.valid;

        if !cert_validation.valid {
            result.errors.push(format!(
                "Certificate validation failed: {:?}",
                cert_validation.errors
            ));
            return Ok(result);
        }

        // Extract publisher information from certificate
        result.publisher = Some(self.extract_publisher_info(&signature.certificate)?);

        // Check certificate expiry
        if let Some(ref publisher) = result.publisher {
            let now = chrono::Utc::now();
            if now > publisher.cert_validity.not_after {
                result.errors.push("Certificate has expired".to_string());
                return Ok(result);
            }
            if now < publisher.cert_validity.not_before {
                result
                    .errors
                    .push("Certificate is not yet valid".to_string());
                return Ok(result);
            }
        }

        // Recalculate package hash
        let expected_hash = self.calculate_package_hash(package, &signature.package_hash)?;

        // Compare hashes
        if expected_hash != signature.package_hash.hash {
            result
                .errors
                .push("Package content has been modified after signing".to_string());
            return Ok(result);
        }

        let sig_valid = match signed_by_certificate(&signature) {
            Ok(()) => true,
            Err(e) => {
                result.errors.push(format!("{e:#}"));
                false
            }
        };

        result.valid = sig_valid && result.certificate_valid;

        if result.valid {
            info!(
                "Successfully verified signature for package {}",
                package.get_package_id()
            );
        } else {
            warn!(
                "Signature verification failed for package {}",
                package.get_package_id()
            );
        }

        Ok(result)
    }

    /// Extract publisher information from certificate
    fn extract_publisher_info(&self, cert_bytes: &[u8]) -> Result<PublisherIdentity> {
        let fingerprint = hex::encode(Sha256::digest(cert_bytes));

        match parse_x509_certificate(cert_bytes) {
            Ok((_remaining, cert)) => {
                // Extract subject common name (CN)
                let common_name = cert
                    .subject()
                    .iter_common_name()
                    .next()
                    .and_then(|cn| cn.as_str().ok())
                    .unwrap_or("unknown")
                    .to_string();

                // Extract organization (O)
                let organization = cert
                    .subject()
                    .iter_organization()
                    .next()
                    .and_then(|o| o.as_str().ok())
                    .map(|s| s.to_string());

                // Extract issuer common name
                let cert_issuer = cert
                    .issuer()
                    .iter_common_name()
                    .next()
                    .and_then(|cn| cn.as_str().ok())
                    .unwrap_or("unknown")
                    .to_string();

                // Extract validity dates (convert from x509 time to chrono)
                let not_before = asn1_time_to_chrono(&cert.validity().not_before);
                let not_after = asn1_time_to_chrono(&cert.validity().not_after);
                let now = chrono::Utc::now();
                let is_valid = now >= not_before && now <= not_after;
                let days_until_expiry = (not_after - now).num_days();

                // Determine publisher type from organization
                let publisher_type = match organization.as_deref() {
                    Some("HyperMesh") | Some("HyperMesh Foundation") => PublisherType::Official,
                    Some(_) => PublisherType::Organization,
                    None => PublisherType::Individual,
                };

                debug!(
                    "Extracted publisher info from X.509: CN={}, O={:?}, issuer={}",
                    common_name, organization, cert_issuer
                );

                let trustchain_id = format!("tc-{}", &fingerprint[..16.min(fingerprint.len())]);

                Ok(PublisherIdentity {
                    common_name,
                    organization,
                    cert_fingerprint: fingerprint,
                    cert_issuer,
                    cert_validity: CertificateValidity {
                        not_before,
                        not_after,
                        is_valid,
                        days_until_expiry: Some(days_until_expiry),
                    },
                    trustchain_id,
                    publisher_type,
                })
            }
            Err(e) => {
                warn!(
                    "Failed to parse X.509 certificate, using placeholder: {}",
                    e
                );
                Ok(PublisherIdentity {
                    common_name: "unknown-publisher".to_string(),
                    organization: None,
                    cert_fingerprint: fingerprint,
                    cert_issuer: "unknown".to_string(),
                    cert_validity: CertificateValidity {
                        not_before: chrono::Utc::now() - chrono::Duration::days(1),
                        not_after: chrono::Utc::now() + chrono::Duration::days(364),
                        is_valid: true,
                        days_until_expiry: Some(364),
                    },
                    trustchain_id: "unknown".to_string(),
                    publisher_type: PublisherType::Unknown,
                })
            }
        }
    }

    /// Calculate expected package hash for integrity verification
    fn calculate_package_hash(
        &self,
        package: &AssetPackage,
        hash_info: &PackageHash,
    ) -> Result<Vec<u8>> {
        // Serialize package
        let package_bytes = self.serialize_package_for_signing(package)?;

        // Calculate hash using same algorithm
        let hash = match hash_info.algorithm {
            HashAlgorithm::Blake3 => blake3::hash(&package_bytes).as_bytes().to_vec(),
            HashAlgorithm::Sha256 => {
                let mut hasher = Sha256::new();
                hasher.update(&package_bytes);
                hasher.finalize().to_vec()
            }
        };

        Ok(hash)
    }

    /// Serialize package for signing (must match signer's method)
    fn serialize_package_for_signing(&self, package: &AssetPackage) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct SignablePackage<'a> {
            id: AssetPackageId,
            name: &'a str,
            version: &'a str,
            description: &'a str,
            main_content: &'a str,
            file_count: usize,
            binary_count: usize,
            total_size: usize,
        }

        let signable = SignablePackage {
            id: package.get_package_id(),
            name: &package.metadata().name,
            version: &package.metadata().version,
            description: package.metadata().description.as_deref().unwrap_or(""),
            main_content: &package.content.main_content,
            file_count: package.content.file_contents.len(),
            binary_count: package.content.binary_contents.len(),
            total_size: package.calculate_size(),
        };

        serde_json::to_vec(&signable).context("Failed to serialize package for verification")
    }
}

/// Whether the package's hash is signed with the key in the certificate. Whether to trust that
/// certificate is another question.
fn signed_by_certificate(signature: &PackageSignature) -> Result<()> {
    let (_, certificate) =
        parse_x509_certificate(&signature.certificate).context("The certificate is unreadable")?;
    let key = &certificate.public_key().subject_public_key.data;
    sign::check(key, &signature.package_hash.hash, &signature.signature)
        .context("The package is not signed with the certificate's key")
}

#[cfg(test)]
#[path = "tests/signing.rs"]
mod tests;
