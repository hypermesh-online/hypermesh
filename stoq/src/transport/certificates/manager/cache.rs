// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The certificate kept on disk between runs.

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tracing::{debug, info, warn};

use super::CertificateManager;
use crate::transport::certificates::types::StoqNodeCertificate;

impl CertificateManager {
    // -- Certificate persistence (Item 2.10) ----------------------------------

    /// Determine the filesystem cache directory for certificate persistence.
    ///
    /// `$STOQ_CERT_DIR/<node_id>` (tests, by `.cargo/config.toml`), or else
    /// `$HOME/.stoq/certs/<node_id>`, then `/tmp/stoq-certs/<node_id>`.
    /// Returns `None` if no directory could be created.
    pub(super) fn resolve_cache_dir(node_id: &str) -> Option<std::path::PathBuf> {
        let of_home = || std::env::var_os("HOME").map(|h| Path::new(&h).join(".stoq/certs"));
        let base = std::env::var_os("STOQ_CERT_DIR").map(PathBuf::from);
        let base = base
            .or_else(of_home)
            .unwrap_or_else(|| PathBuf::from("/tmp/stoq-certs"));
        let dir = base.join(node_id);
        hypermesh_lib::private_dir(&dir).ok()?;
        Some(dir)
    }

    /// Try to load a cached certificate from disk.
    ///
    /// Returns `true` if a valid (non-expired) certificate was loaded.
    pub(super) async fn try_load_cached_certificate(&self) -> bool {
        let cache_dir = match &self.cache_dir {
            Some(d) => d,
            None => return false,
        };

        let cert_path = cache_dir.join("cert.der");
        let key_path = cache_dir.join("key.der");
        let meta_path = cache_dir.join("meta.json");

        let cert_bytes = match std::fs::read(&cert_path) {
            Ok(b) => b,
            Err(_) => return false,
        };
        let key_bytes = match std::fs::read(&key_path) {
            Ok(b) => b,
            Err(_) => return false,
        };
        let meta_bytes = match std::fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => return false,
        };

        #[derive(serde::Deserialize)]
        struct CertMeta {
            node_id: String,
            expires_at_secs: u64,
            issued_at_secs: u64,
        }

        let meta: CertMeta = match serde_json::from_slice(&meta_bytes) {
            Ok(m) => m,
            Err(_) => return false,
        };

        let expires_at = std::time::UNIX_EPOCH + Duration::from_secs(meta.expires_at_secs);
        let issued_at = std::time::UNIX_EPOCH + Duration::from_secs(meta.issued_at_secs);

        // Only use cached cert if it still has at least 1 hour of validity
        if let Ok(remaining) = expires_at.duration_since(SystemTime::now()) {
            if remaining < Duration::from_secs(3600) {
                debug!("Cached certificate expires soon, will regenerate");
                return false;
            }
        } else {
            debug!("Cached certificate already expired");
            return false;
        }

        let cert_der = CertificateDer::from(cert_bytes.clone());
        let private_key = match PrivateKeyDer::try_from(key_bytes) {
            Ok(k) => k,
            Err(_) => return false,
        };
        let fingerprint = self.calculate_fingerprint(&cert_bytes);

        let stoq_cert = StoqNodeCertificate {
            node_id: meta.node_id,
            certificate: cert_der,
            private_key,
            issued_at,
            expires_at,
            fingerprint_sha256: fingerprint,
            metadata: None,
        };

        // Validate that cert and key are consistent before using them.
        // A mismatch (e.g. one file was regenerated but the other wasn't)
        // causes rustls to reject the pair with a KeyMismatch error later
        // in server_crypto_config(). Catch it here and auto-recover.
        // Use an explicit CryptoProvider so this works even before the
        // process-level default is installed.
        let validation_result = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())
        .and_then(|b| {
            b.with_no_client_auth()
                .with_single_cert(
                    vec![stoq_cert.certificate.clone()],
                    stoq_cert.private_key.clone_key(),
                )
                .map_err(|e| e.to_string())
        });
        if let Err(e) = validation_result {
            warn!(
                "Stale certificates detected ({}), regenerating. \
                 Cached files in {} will be replaced.",
                e,
                cache_dir.display()
            );
            // Remove stale files so the next call generates fresh ones
            let _ = std::fs::remove_file(&cert_path);
            let _ = std::fs::remove_file(&key_path);
            let _ = std::fs::remove_file(&meta_path);
            return false;
        }

        // Use try_write since this runs during async init before concurrent access
        match self.current_certificate.try_write() {
            Ok(mut guard) => {
                *guard = Some(stoq_cert);
                info!("Loaded cached certificate from {}", cert_path.display());
                true
            }
            Err(_) => {
                debug!("Could not acquire write lock for cached certificate");
                false
            }
        }
    }

    /// Persist the current certificate to disk for reuse across restarts.
    pub(super) async fn persist_current_certificate(&self) {
        let cache_dir = match &self.cache_dir {
            Some(d) => d,
            None => return,
        };

        let cert_guard = self.current_certificate.read().await;
        let cert = match cert_guard.as_ref() {
            Some(c) => c,
            None => return,
        };

        let cert_path = cache_dir.join("cert.der");
        let key_path = cache_dir.join("key.der");
        let meta_path = cache_dir.join("meta.json");

        let expires_secs = cert
            .expires_at
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let issued_secs = cert
            .issued_at
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let meta = serde_json::json!({
            "node_id": cert.node_id,
            "expires_at_secs": expires_secs,
            "issued_at_secs": issued_secs,
        });

        if let Err(e) = std::fs::write(&cert_path, cert.certificate.as_ref()) {
            debug!("Failed to persist certificate: {e}");
            return;
        }

        // Persist private key DER bytes
        let key_bytes: &[u8] = match &cert.private_key {
            PrivateKeyDer::Pkcs1(k) => k.secret_pkcs1_der(),
            PrivateKeyDer::Pkcs8(k) => k.secret_pkcs8_der(),
            PrivateKeyDer::Sec1(k) => k.secret_sec1_der(),
            _ => {
                debug!("Unsupported private key format for persistence");
                return;
            }
        };
        if let Err(e) = std::fs::write(&key_path, key_bytes) {
            debug!("Failed to persist private key: {e}");
            return;
        }

        if let Ok(json) = serde_json::to_string_pretty(&meta) {
            let _ = std::fs::write(&meta_path, json);
        }

        debug!("Persisted certificate to {}", cert_path.display());
    }
}
