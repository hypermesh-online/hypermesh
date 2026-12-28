//! Whether a certificate comes from a member of the federation.

use pqcrypto_falcon::falcon1024;
use pqcrypto_traits::sign::{DetachedSignature, PublicKey};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use sha2::Sha256;
use std::time::SystemTime;
use tracing::{debug, warn};

use super::{FederationEventType, FederationManager, FederationTrustLevel};
use crate::errors::{Result as TrustChainResult, TrustChainError};

/// Result of validating a certificate issued by a federated peer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FederatedValidationResult {
    pub valid: bool,
    pub issuer_ca_id: String,
    pub trust_level: FederationTrustLevel,
    pub validation_time: SystemTime,
    pub details: String,
}

impl FederationManager {
    /// Check whether `cert_bytes` was signed by any trusted federated peer
    /// (Phase F.2 cross-CA validation).
    ///
    /// Returns `true` iff at least one peer with `Full` or `Conditional`
    /// trust holds a public key that successfully verifies the FALCON-1024
    /// signature embedded in `cert_bytes` (wire format
    /// `[4B sig_len LE][sig][cert body]`).
    ///
    /// Untrusted peers are skipped — their key material is retained for
    /// auditing but cannot validate certificates.  Returns `false` if no
    /// peer key matches, including when the cert body is malformed.
    pub async fn is_federation_signed(&self, cert_bytes: &[u8]) -> bool {
        let peers = self.peers.read().await;
        for peer in peers.values() {
            if matches!(peer.trust_level, FederationTrustLevel::Untrusted) {
                continue;
            }
            if peer.public_key.is_empty() {
                continue;
            }
            if Self::verify_falcon_signature(cert_bytes, &peer.public_key) {
                debug!(
                    "Cross-CA validation: cert signed by trusted peer '{}' ({:?})",
                    peer.ca_id, peer.trust_level
                );
                return true;
            }
        }
        false
    }

    /// Validate a certificate issued by a federated peer CA.
    ///
    /// Looks up the peer, rejects if `Untrusted`, then verifies the FALCON-1024
    /// signature using the peer's public key.
    pub async fn validate_federated_certificate(
        &self,
        cert_der: &[u8],
        issuer_ca_id: &str,
    ) -> TrustChainResult<FederatedValidationResult> {
        let peer = {
            let peers = self.peers.read().await;
            peers
                .get(issuer_ca_id)
                .cloned()
                .ok_or_else(|| TrustChainError::InvalidRequest {
                    reason: format!("Issuer CA '{issuer_ca_id}' is not a known federation peer"),
                })?
        };

        if peer.trust_level == FederationTrustLevel::Untrusted {
            warn!(
                "Rejecting certificate from untrusted peer '{}'",
                issuer_ca_id
            );
            self.record_event(
                FederationEventType::ValidationFailure,
                issuer_ca_id,
                "Rejected: untrusted".into(),
            )
            .await;
            return Ok(FederatedValidationResult {
                valid: false,
                issuer_ca_id: issuer_ca_id.to_string(),
                trust_level: FederationTrustLevel::Untrusted,
                validation_time: SystemTime::now(),
                details: "Certificate rejected: issuing CA is untrusted".into(),
            });
        }

        let valid = Self::verify_falcon_signature(cert_der, &peer.public_key);
        if valid {
            debug!(
                "Certificate from '{}' passed FALCON-1024 verification",
                issuer_ca_id
            );
            self.record_event(
                FederationEventType::ValidationSuccess,
                issuer_ca_id,
                "Signature verified".into(),
            )
            .await;
        } else {
            warn!(
                "Certificate from '{}' FAILED FALCON-1024 verification",
                issuer_ca_id
            );
            self.record_event(
                FederationEventType::ValidationFailure,
                issuer_ca_id,
                "Signature verification failed".into(),
            )
            .await;
            if self.policy.auto_demote_on_failure {
                if let Some(p) = self.peers.write().await.get_mut(issuer_ca_id) {
                    p.trust_level = FederationTrustLevel::Untrusted;
                }
                self.record_event(
                    FederationEventType::TrustLevelChanged,
                    issuer_ca_id,
                    "Auto-demoted to Untrusted".into(),
                )
                .await;
            }
        }

        Ok(FederatedValidationResult {
            valid,
            issuer_ca_id: issuer_ca_id.to_string(),
            trust_level: peer.trust_level.clone(),
            validation_time: SystemTime::now(),
            details: if valid {
                "FALCON-1024 verification succeeded".into()
            } else {
                "FALCON-1024 verification failed".into()
            },
        })
    }

    // -- Private helpers -----------------------------------------------------

    /// Verify FALCON-1024 signature. Wire format: `[4B sig_len LE][sig][cert body]`
    pub(super) fn verify_falcon_signature(signed_blob: &[u8], pub_key_bytes: &[u8]) -> bool {
        if signed_blob.len() < 4 {
            debug!("Signed blob too short for length prefix");
            return false;
        }
        let sig_len = u32::from_le_bytes([
            signed_blob[0],
            signed_blob[1],
            signed_blob[2],
            signed_blob[3],
        ]) as usize;
        let header_end = 4 + sig_len;
        if signed_blob.len() < header_end {
            debug!(
                "Signed blob too short: need {} bytes, have {}",
                header_end,
                signed_blob.len()
            );
            return false;
        }
        let (sig_bytes, cert_body) = (&signed_blob[4..header_end], &signed_blob[header_end..]);

        let public_key = match falcon1024::PublicKey::from_bytes(pub_key_bytes) {
            Ok(pk) => pk,
            Err(e) => {
                warn!("Failed to reconstruct FALCON-1024 public key: {}", e);
                return false;
            }
        };
        let signature = match falcon1024::DetachedSignature::from_bytes(sig_bytes) {
            Ok(sig) => sig,
            Err(e) => {
                debug!("Failed to reconstruct FALCON-1024 signature: {}", e);
                return false;
            }
        };
        let hash: [u8; 32] = Sha256::digest(cert_body).into();
        falcon1024::verify_detached_signature(&signature, &hash, &public_key).is_ok()
    }
}
