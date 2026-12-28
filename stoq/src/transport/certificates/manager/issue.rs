// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Making this node's certificate, and replacing it in time.

use anyhow::{anyhow, Result};
use rcgen::generate_simple_self_signed;
use rustls::pki_types::PrivateKeyDer;
use sha2::{Digest, Sha256};
use std::net::Ipv6Addr;
use std::time::SystemTime;
use tracing::{debug, info};

use super::CertificateManager;
use crate::transport::certificates::types::{
    CertificateConfig, CertificateMode, StoqNodeCertificate,
};

impl CertificateManager {
    /// Check if certificate needs renewal and rotate if necessary
    pub async fn check_and_rotate_certificate(&self) -> Result<bool> {
        let needs_rotation = {
            let cert_guard = self.current_certificate.read().await;
            if let Some(cert) = cert_guard.as_ref() {
                cert.needs_renewal()
            } else {
                true
            }
        };

        if needs_rotation {
            info!("Certificate needs rotation, requesting new certificate");
            self.rotate_certificate().await?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Internal: Initialize certificate
    pub(super) async fn initialize_certificate(&self) -> Result<()> {
        match self.config.mode {
            CertificateMode::LocalhostTesting => {
                self.create_self_signed_certificate().await?;
            }
            CertificateMode::TrustChainProduction => {
                self.request_trustchain_certificate().await?;
            }
            CertificateMode::NetworkStrategy => {
                if let Some(ref strategy) = self.certificate_strategy {
                    if strategy.requires_certificate() {
                        if let Some(cert) = strategy.get_certificate().await? {
                            *self.current_certificate.write().await = Some(cert);
                            info!(
                                "Certificate obtained from {} strategy",
                                strategy.strategy_name()
                            );
                        }
                    } else {
                        info!(
                            "No certificate required for {} strategy",
                            strategy.strategy_name()
                        );
                    }
                } else {
                    return Err(anyhow!("No certificate strategy configured"));
                }
            }
        }
        Ok(())
    }

    /// Internal: Create self-signed certificate for localhost testing
    pub(super) async fn create_self_signed_certificate(&self) -> Result<()> {
        debug!("Creating self-signed certificate for localhost testing");

        let cert_key = generate_simple_self_signed(vec![self.config.common_name.clone()])?;
        let cert_der = cert_key.cert.der().clone();
        let private_key_der = PrivateKeyDer::try_from(cert_key.key_pair.serialize_der())
            .map_err(|e| anyhow!("Failed to serialize private key: {e}"))?;

        let fingerprint = self.calculate_fingerprint(cert_der.as_ref());
        let now = SystemTime::now();
        let expires_at = now + self.config.rotation_interval;

        let stoq_cert = StoqNodeCertificate {
            node_id: self.config.node_id.clone(),
            certificate: cert_der,
            private_key: private_key_der,
            issued_at: now,
            expires_at,
            fingerprint_sha256: fingerprint,
            metadata: None,
        };

        *self.current_certificate.write().await = Some(stoq_cert);
        info!("Self-signed certificate created successfully");
        Ok(())
    }

    /// Internal: Request certificate from TrustChain CA
    pub(super) async fn request_trustchain_certificate(&self) -> Result<()> {
        debug!("Requesting certificate from TrustChain CA");

        if let Some(client) = &self.trustchain_client {
            let metadata = self.generate_certificate_metadata().await?;
            let stoq_cert = client
                .request_certificate(
                    &self.config.common_name,
                    &self.config.ipv6_addresses,
                    Some(&metadata),
                )
                .await?;

            *self.current_certificate.write().await = Some(stoq_cert);
            info!("TrustChain certificate obtained successfully");
            Ok(())
        } else {
            Err(anyhow!("TrustChain client not available"))
        }
    }

    /// Generate application-specific metadata for certificate requests
    pub(super) async fn generate_certificate_metadata(&self) -> Result<Vec<u8>> {
        let mut hasher = Sha256::new();
        hasher.update(self.config.node_id.as_bytes());
        hasher.update(
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs()
                .to_be_bytes(),
        );
        Ok(hasher.finalize().to_vec())
    }

    /// Internal: Rotate certificate
    pub(super) async fn rotate_certificate(&self) -> Result<()> {
        info!("Rotating certificate");
        self.initialize_certificate().await?;
        self.persist_current_certificate().await;
        info!("Certificate rotation completed successfully");
        Ok(())
    }

    // -- Graceful degradation (Item 2.11) ------------------------------------

    /// Check certificate validity and fall back to Anonymous mode if expired.
    ///
    /// Returns `true` if the current certificate is still valid, `false` if
    /// it has expired and the manager switched to Anonymous ephemeral mode.
    pub async fn check_and_degrade_if_expired(&self) -> bool {
        let cert_guard = self.current_certificate.read().await;
        if let Some(cert) = cert_guard.as_ref() {
            if !cert.is_expired() {
                return true;
            }
            info!("Certificate expired, falling back to Anonymous ephemeral mode");
        } else {
            return true; // No cert means strategy mode (Anonymous), not an error
        }
        drop(cert_guard);

        // Clear the expired certificate and regenerate a self-signed fallback
        *self.current_certificate.write().await = None;
        if let Err(e) = self.create_self_signed_certificate().await {
            debug!("Fallback self-signed cert generation failed: {e}");
            return false;
        }
        true
    }

    /// Backward compatibility: generate_self_signed for tests
    #[deprecated(
        since = "0.1.0",
        note = "use CertificateManager::new with LocalhostTesting mode"
    )]
    pub async fn generate_self_signed() -> Result<Self> {
        let config = CertificateConfig::localhost_testing(
            "test-node".to_string(),
            "localhost".to_string(),
            vec![Ipv6Addr::LOCALHOST],
        );
        Self::new(config).await
    }

    /// Backward compatibility: new_self_signed for tests
    #[deprecated(
        since = "0.1.0",
        note = "use CertificateManager::new with LocalhostTesting mode"
    )]
    #[allow(deprecated)]
    pub async fn new_self_signed() -> Result<Self> {
        Self::generate_self_signed().await
    }
}
