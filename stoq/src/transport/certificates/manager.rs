// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Certificate manager with TrustChain integration

use anyhow::{anyhow, Result};
use dashmap::DashMap;
use sha2::{Digest, Sha256};
use std::net::Ipv6Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tracing::{debug, info};

use super::certificate_strategy::CertificateStrategy;
use super::trustchain_client::TrustChainClient;
use super::types::{AcceptAllVerifier, CertificateConfig, CertificateMode, StoqNodeCertificate};
use crate::protocol::STOQ_ALPN;
use crate::transport::pq_tls;

mod cache;
mod issue;
mod peer_check;

/// Certificate manager with TrustChain integration
pub struct CertificateManager {
    /// Configuration
    config: Arc<CertificateConfig>,
    /// Current certificate
    current_certificate: Arc<RwLock<Option<StoqNodeCertificate>>>,
    /// Certificate cache for validation
    certificate_cache: Arc<DashMap<String, StoqNodeCertificate>>,
    /// TrustChain client (for production mode)
    trustchain_client: Option<Arc<TrustChainClient>>,
    /// Network-aware certificate strategy
    certificate_strategy: Option<Arc<dyn CertificateStrategy>>,
    /// Filesystem cache directory for certificate persistence (Item 2.10)
    cache_dir: Option<std::path::PathBuf>,
}

impl CertificateManager {
    /// Create new certificate manager
    pub async fn new(config: CertificateConfig) -> Result<Self> {
        info!("Initializing STOQ certificate manager: {:?}", config.mode);

        let trustchain_client = match &config.mode {
            CertificateMode::TrustChainProduction => {
                if let Some(endpoint) = &config.trustchain_endpoint {
                    Some(Arc::new(TrustChainClient::new(
                        endpoint.clone(),
                        config.node_id.clone(),
                    )))
                } else {
                    return Err(anyhow!("TrustChain endpoint required for production mode"));
                }
            }
            CertificateMode::LocalhostTesting => None,
            CertificateMode::NetworkStrategy => None,
        };

        // Create certificate strategy if using network-aware mode
        let certificate_strategy = if config.mode == CertificateMode::NetworkStrategy {
            if let Some(ref network_type) = config.network_type {
                Some(network_type.create_strategy(
                    config.node_id.clone(),
                    config.common_name.clone(),
                    config.ipv6_addresses.clone(),
                )?)
            } else {
                return Err(anyhow!("NetworkType required for NetworkStrategy mode"));
            }
        } else {
            None
        };

        // Determine cache directory for certificate persistence (Item 2.10)
        let cache_dir = Self::resolve_cache_dir(&config.node_id);

        let manager = Self {
            config: Arc::new(config),
            current_certificate: Arc::new(RwLock::new(None)),
            certificate_cache: Arc::new(DashMap::new()),
            trustchain_client,
            certificate_strategy,
            cache_dir,
        };

        // Try loading a cached certificate from disk before generating a new one
        if !manager.try_load_cached_certificate().await {
            manager.initialize_certificate().await?;
            // Persist the newly issued certificate
            manager.persist_current_certificate().await;
        }

        info!("STOQ certificate manager initialized successfully");
        Ok(manager)
    }

    /// Create certificate manager with network strategy
    pub async fn with_strategy(strategy: Arc<dyn CertificateStrategy>) -> Result<Self> {
        info!(
            "Initializing STOQ certificate manager with strategy: {}",
            strategy.strategy_name()
        );

        let config = CertificateConfig {
            mode: CertificateMode::NetworkStrategy,
            node_id: "stoq-node".to_string(),
            ipv6_addresses: vec![Ipv6Addr::LOCALHOST],
            common_name: "stoq.local".to_string(),
            rotation_interval: Duration::from_secs(24 * 60 * 60),
            trustchain_endpoint: None,
            network_type: None,
        };

        let manager = Self {
            config: Arc::new(config),
            current_certificate: Arc::new(RwLock::new(None)),
            certificate_cache: Arc::new(DashMap::new()),
            trustchain_client: None,
            certificate_strategy: Some(strategy),
            cache_dir: None, // Strategy mode doesn't persist
        };

        if manager
            .certificate_strategy
            .as_ref()
            .is_none_or(|s| s.requires_certificate())
        {
            manager.initialize_certificate().await?;
        }

        info!("STOQ certificate manager initialized with strategy");
        Ok(manager)
    }

    /// Get server crypto configuration for QUIC
    pub async fn server_crypto_config(&self) -> Result<rustls::ServerConfig> {
        if self.config.mode == CertificateMode::NetworkStrategy {
            if let Some(ref strategy) = self.certificate_strategy {
                if !strategy.requires_certificate() {
                    // Use the strategy's ephemeral cert (tunnel-aware for Anonymous).
                    let ephemeral = strategy.get_certificate().await?.ok_or_else(|| {
                        anyhow!("Anonymous strategy failed to generate ephemeral cert")
                    })?;

                    let fp = ephemeral.fingerprint();

                    let mut server_config =
                        pq_tls::server()?.with_no_client_auth().with_single_cert(
                            vec![ephemeral.certificate],
                            ephemeral.private_key.clone_key(),
                        )?;

                    server_config.alpn_protocols = vec![STOQ_ALPN.to_vec(), b"h3".to_vec()];

                    debug!("Server crypto config created with ephemeral cert: {}", fp);
                    return Ok(server_config);
                }
            }
        }

        let cert_guard = self.current_certificate.read().await;
        let cert = cert_guard
            .as_ref()
            .ok_or_else(|| anyhow!("No certificate available"))?;

        let mut server_config = pq_tls::server()?
            .with_no_client_auth()
            .with_single_cert(vec![cert.certificate.clone()], cert.private_key.clone_key())?;

        server_config.alpn_protocols = vec![STOQ_ALPN.to_vec(), b"h3".to_vec()];

        debug!(
            "Server crypto config created with certificate: {} and ALPN protocols: {:?}",
            cert.fingerprint(),
            server_config.alpn_protocols
        );
        Ok(server_config)
    }

    /// Get client crypto configuration for QUIC
    pub async fn client_crypto_config(&self) -> Result<rustls::ClientConfig> {
        let mut config = match self.config.mode {
            CertificateMode::LocalhostTesting => pq_tls::client()?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAllVerifier))
                .with_no_client_auth(),
            CertificateMode::TrustChainProduction => {
                // Alpha: Accept TrustChain CA's self-signed cert during bootstrap.
                // TODO: Pin the CA root cert after initial enrollment.
                pq_tls::client()?
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(AcceptAllVerifier))
                    .with_no_client_auth()
            }
            CertificateMode::NetworkStrategy => {
                if let Some(ref strategy) = self.certificate_strategy {
                    match strategy.strategy_name() {
                        // Accept all certs for self-signed strategies.
                        // Note: NetworkType::P2P produces strategy_name "Private",
                        // NetworkType::Federated produces "Federated".
                        // All non-Public strategies use self-signed certs.
                        "Anonymous" | "P2P" | "Private" | "Federated" => pq_tls::client()?
                            .dangerous()
                            .with_custom_certificate_verifier(Arc::new(AcceptAllVerifier))
                            .with_no_client_auth(),
                        _ => {
                            let mut root_store = rustls::RootCertStore::empty();
                            root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                            pq_tls::client()?
                                .with_root_certificates(root_store)
                                .with_no_client_auth()
                        }
                    }
                } else {
                    pq_tls::client()?
                        .dangerous()
                        .with_custom_certificate_verifier(Arc::new(AcceptAllVerifier))
                        .with_no_client_auth()
                }
            }
        };

        config.alpn_protocols = vec![STOQ_ALPN.to_vec(), b"h3".to_vec()];

        debug!(
            "Client crypto config created with ALPN protocols: {:?}",
            config.alpn_protocols
        );
        Ok(config)
    }

    /// Get current certificate fingerprint
    pub async fn get_certificate_fingerprint(&self) -> Result<String> {
        if self.config.mode == CertificateMode::NetworkStrategy {
            if let Some(ref strategy) = self.certificate_strategy {
                if !strategy.requires_certificate() {
                    return Ok(
                        "0000000000000000000000000000000000000000000000000000000000000000"
                            .to_string(),
                    );
                }
            }
        }

        let cert_guard = self.current_certificate.read().await;
        let cert = cert_guard
            .as_ref()
            .ok_or_else(|| anyhow!("No certificate available"))?;
        Ok(cert.fingerprint())
    }

    /// Replace the current certificate with a CA-issued one.
    ///
    /// Called after a successful bilateral PoS handshake when the node
    /// receives a TrustChain CA-signed certificate to replace its
    /// self-signed bootstrap cert. The new cert is persisted to disk
    /// so all future STOQ connections use it.
    ///
    /// Note: existing QUIC connections continue with the old cert (QUIC
    /// cannot hot-swap certs). Only new connections pick up the replacement.
    pub async fn update_certificate(&self, cert: StoqNodeCertificate) -> Result<()> {
        info!(
            "Updating certificate: node_id={}, fingerprint={}",
            cert.node_id,
            cert.fingerprint()
        );
        *self.current_certificate.write().await = Some(cert);
        self.persist_current_certificate().await;
        info!("Certificate updated and persisted successfully");
        Ok(())
    }

    /// Internal: Calculate certificate fingerprint
    fn calculate_fingerprint(&self, cert_der: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(cert_der);
        hasher.finalize().into()
    }
}

#[cfg(test)]
#[path = "tests/manager.rs"]
mod tests;
