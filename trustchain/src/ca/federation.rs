//! Cross-Network CA Federation -- enables TrustChain nodes to form a trust
//! network where each node's CA trusts certificates from federated peer CAs.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

use crate::ca::trust_provider::{PeerCertFingerprint, PeerTrustBand, TrustSignalProvider};
use crate::crypto::threshold::KeyShare;
use crate::errors::{Result as TrustChainResult, TrustChainError};
use crate::proof_of_state::{FourProofValidator, StateProof};
use crate::security::ByzantineDetector;

mod key_shares;
mod validation;
pub use validation::FederatedValidationResult;

/// Trust level assigned to a federated peer CA.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FederationTrustLevel {
    /// Fully trusted -- accept certificates without additional checks.
    Full,
    /// Conditionally trusted -- verify against CT log before accepting.
    Conditional,
    /// Untrusted -- reject all certificates from this CA.
    Untrusted,
}

/// A peer CA in the federation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FederatedCA {
    pub ca_id: String,
    pub name: String,
    /// FALCON-1024 public key bytes for certificate verification.
    pub public_key: Vec<u8>,
    /// Root certificate in DER format.
    pub root_certificate: Vec<u8>,
    pub trust_level: FederationTrustLevel,
    pub joined_at: SystemTime,
    pub last_sync: Option<SystemTime>,
    /// IPv6 endpoint for CT log sync.
    pub endpoint: String,
}

/// Policy controlling federation behaviour.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FederationPolicy {
    pub max_peers: usize,
    pub require_ct_proof: bool,
    pub auto_demote_on_failure: bool,
    pub max_sync_age: Duration,
}

impl Default for FederationPolicy {
    fn default() -> Self {
        Self {
            max_peers: 64,
            require_ct_proof: true,
            auto_demote_on_failure: true,
            max_sync_age: Duration::from_secs(86_400),
        }
    }
}

/// Summary of federation health.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FederationStatus {
    pub local_ca_id: String,
    pub total_peers: usize,
    pub trusted_peers: usize,
    pub conditional_peers: usize,
    pub untrusted_peers: usize,
    pub last_sync: Option<SystemTime>,
}

/// A recorded federation event.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FederationEvent {
    pub event_type: FederationEventType,
    pub ca_id: String,
    pub timestamp: SystemTime,
    pub details: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FederationEventType {
    PeerAdded,
    PeerRemoved,
    TrustLevelChanged,
    ValidationSuccess,
    ValidationFailure,
    SyncCompleted,
}

/// Manages federated peer CAs and cross-CA certificate validation.
pub struct FederationManager {
    local_ca_id: String,
    peers: Arc<RwLock<HashMap<String, FederatedCA>>>,
    policy: FederationPolicy,
    events: Arc<RwLock<Vec<FederationEvent>>>,
    /// Four-proof validator for bilateral PoS authentication of peers.
    state_proof_validator: Arc<tokio::sync::Mutex<FourProofValidator>>,
    /// Key shares held by this node from federated CA key splits.
    /// Keyed by CA fingerprint (SHA-256 of CA public key).
    held_key_shares: RwLock<HashMap<[u8; 32], KeyShare>>,
    /// Optional ngauge-driven trust-band provider (Phase F.1). When
    /// set, `add_peer` consults this after the PoS gate to cap the
    /// peer's trust level at the ngauge-derived band.
    ngauge_signals: RwLock<Option<Arc<dyn TrustSignalProvider>>>,
    /// Optional byzantine detector (Phase F.1). When set and the peer
    /// has any byzantine confidence above the detector's threshold,
    /// `add_peer` forces `Untrusted` regardless of PoS or ngauge state.
    byzantine_detector: RwLock<Option<Arc<ByzantineDetector>>>,
    /// Whether threshold-mode signing is enabled (Phase F.1). Set by
    /// the caller after key shares have been distributed.
    threshold_mode: RwLock<bool>,
}

impl FederationManager {
    pub fn new(local_ca_id: String, policy: FederationPolicy) -> Self {
        Self {
            local_ca_id,
            peers: Arc::new(RwLock::new(HashMap::new())),
            policy,
            events: Arc::new(RwLock::new(Vec::new())),
            state_proof_validator: Arc::new(tokio::sync::Mutex::new(FourProofValidator::new())),
            held_key_shares: RwLock::new(HashMap::new()),
            ngauge_signals: RwLock::new(None),
            byzantine_detector: RwLock::new(None),
            threshold_mode: RwLock::new(false),
        }
    }

    /// Attach (or replace) the ngauge trust-signal provider used by
    /// `add_peer` to cap the peer's trust level.  See
    /// [`crate::ca::trust_provider::TrustSignalProvider`].
    pub async fn set_trust_signal_provider(&self, provider: Arc<dyn TrustSignalProvider>) {
        *self.ngauge_signals.write().await = Some(provider);
    }

    /// Attach (or replace) the byzantine detector consulted by
    /// `add_peer`.  Peers flagged by the detector are forced to
    /// `Untrusted` regardless of PoS or ngauge state.
    pub async fn set_byzantine_detector(&self, detector: Arc<ByzantineDetector>) {
        *self.byzantine_detector.write().await = Some(detector);
    }

    /// Toggle threshold-signing mode.  When enabled, callers issuing
    /// new certificates should route through
    /// `crate::crypto::threshold_coordinator::ThresholdSignCoordinator`
    /// rather than calling `TrustChainCA::issue_certificate` locally.
    pub async fn set_threshold_mode(&self, enabled: bool) {
        *self.threshold_mode.write().await = enabled;
    }

    /// Whether threshold-mode signing has been enabled.
    pub async fn threshold_mode_enabled(&self) -> bool {
        *self.threshold_mode.read().await
    }

    /// Add a peer CA with bilateral Proof of State validation.
    ///
    /// The peer's state proof is validated through the four-proof system.
    /// If the proof is invalid, the peer is still added but forced to
    /// `Untrusted` trust level. Only peers with valid PoS may receive
    /// `Full` or `Conditional` trust.
    ///
    /// Fails if duplicate or at capacity.
    pub async fn add_peer(&self, peer: FederatedCA) -> TrustChainResult<()> {
        self.add_peer_with_proof(peer, None).await
    }

    /// Add a peer CA with an explicit state proof for bilateral PoS validation.
    ///
    /// When `state_proof` is `Some`, the proof is validated and the peer's
    /// trust level is only honoured when PoS passes. Otherwise the peer is
    /// demoted to `Untrusted`.
    ///
    /// When `state_proof` is `None`, the peer is accepted at `Untrusted`
    /// trust level regardless of the requested trust level.
    pub async fn add_peer_with_proof(
        &self,
        mut peer: FederatedCA,
        state_proof: Option<&StateProof>,
    ) -> TrustChainResult<()> {
        let mut peers = self.peers.write().await;
        if peers.contains_key(&peer.ca_id) {
            return Err(TrustChainError::InvalidRequest {
                reason: format!("Peer CA '{}' already exists", peer.ca_id),
            });
        }
        if peers.len() >= self.policy.max_peers {
            return Err(TrustChainError::InvalidRequest {
                reason: format!(
                    "Federation at capacity ({}/{})",
                    peers.len(),
                    self.policy.max_peers
                ),
            });
        }

        // Bilateral PoS gate: validate state proof before granting trust
        let pos_valid = match state_proof {
            Some(proof) => {
                let mut validator = self.state_proof_validator.lock().await;
                match validator.validate_state_proof(proof).await {
                    Ok(result) => result.is_valid(),
                    Err(e) => {
                        warn!(
                            "PoS validation error for peer '{}': {}, demoting to Untrusted",
                            peer.ca_id, e
                        );
                        false
                    }
                }
            }
            None => {
                debug!(
                    "No state proof provided for peer '{}', assigning Untrusted",
                    peer.ca_id
                );
                false
            }
        };

        // Enforce trust level based on PoS result
        if !pos_valid && peer.trust_level != FederationTrustLevel::Untrusted {
            warn!(
                "Peer '{}' requested {:?} trust but PoS validation failed, demoting to Untrusted",
                peer.ca_id, peer.trust_level
            );
            peer.trust_level = FederationTrustLevel::Untrusted;
        }

        // --- Phase F.1: byzantine override ---
        // If the byzantine detector has any record of this peer with
        // confidence above its threshold, force Untrusted regardless of
        // PoS or ngauge signals.  NGauge gating only applies when the
        // peer is *not* byzantine.
        let mut byzantine = false;
        if peer.trust_level != FederationTrustLevel::Untrusted {
            if let Some(detector) = self.byzantine_detector.read().await.as_ref().cloned() {
                if detector_flags_peer(&detector, &peer.ca_id).await {
                    warn!(
                        "Peer '{}' flagged by ByzantineDetector — forcing Untrusted",
                        peer.ca_id
                    );
                    peer.trust_level = FederationTrustLevel::Untrusted;
                    byzantine = true;
                }
            }
        }

        // --- Phase F.1: ngauge trust-band gating ---
        // Cap the peer's trust at the ngauge-derived band.  The band
        // is `Full` or `Conditional`; `Untrusted` is already settled
        // above by PoS / byzantine checks.
        if !byzantine && peer.trust_level != FederationTrustLevel::Untrusted {
            if let Some(provider) = self.ngauge_signals.read().await.as_ref().cloned() {
                if let Some(fp) = derive_peer_fingerprint(&peer.public_key) {
                    match provider.trust_band_for(&fp).await {
                        Some(PeerTrustBand::Full) => {
                            // No demotion; peer keeps requested level.
                        }
                        Some(PeerTrustBand::Conditional)
                            if peer.trust_level == FederationTrustLevel::Full =>
                        {
                            debug!("NGauge signals cap peer '{}' at Conditional", peer.ca_id);
                            peer.trust_level = FederationTrustLevel::Conditional;
                        }
                        Some(PeerTrustBand::Conditional) => {}
                        None => {
                            // No signals yet — leave PoS-derived level alone.
                        }
                    }
                }
            }
        }

        info!(
            "Adding federated peer CA '{}' ({}) with trust level {:?} (PoS valid: {})",
            peer.ca_id, peer.name, peer.trust_level, pos_valid
        );
        let (ca_id, name, trust) = (
            peer.ca_id.clone(),
            peer.name.clone(),
            format!("{:?}", peer.trust_level),
        );
        peers.insert(ca_id.clone(), peer);
        drop(peers);
        self.record_event(
            FederationEventType::PeerAdded,
            &ca_id,
            format!("Peer '{name}' added with trust {trust} (PoS valid: {pos_valid})"),
        )
        .await;
        Ok(())
    }

    /// Remove a peer CA by ID.
    pub async fn remove_peer(&self, ca_id: &str) -> TrustChainResult<()> {
        let mut peers = self.peers.write().await;
        if peers.remove(ca_id).is_none() {
            return Err(TrustChainError::InvalidRequest {
                reason: format!("Peer CA '{ca_id}' not found"),
            });
        }
        drop(peers);
        info!("Removed federated peer CA '{}'", ca_id);
        self.record_event(
            FederationEventType::PeerRemoved,
            ca_id,
            format!("Peer '{ca_id}' removed"),
        )
        .await;
        Ok(())
    }

    pub async fn get_peer(&self, ca_id: &str) -> Option<FederatedCA> {
        self.peers.read().await.get(ca_id).cloned()
    }

    pub async fn list_peers(&self) -> Vec<FederatedCA> {
        self.peers.read().await.values().cloned().collect()
    }

    /// Update the trust level of an existing peer.
    pub async fn update_trust_level(
        &self,
        ca_id: &str,
        level: FederationTrustLevel,
    ) -> TrustChainResult<()> {
        let mut peers = self.peers.write().await;
        let peer = peers
            .get_mut(ca_id)
            .ok_or_else(|| TrustChainError::InvalidRequest {
                reason: format!("Peer CA '{ca_id}' not found"),
            })?;
        let old = peer.trust_level.clone();
        peer.trust_level = level.clone();
        drop(peers);
        info!("Updated trust for '{}': {:?} -> {:?}", ca_id, old, level);
        self.record_event(
            FederationEventType::TrustLevelChanged,
            ca_id,
            format!("{old:?} -> {level:?}"),
        )
        .await;
        Ok(())
    }

    /// Return a summary of the federation's current health.
    pub async fn get_federation_status(&self) -> FederationStatus {
        let peers = self.peers.read().await;
        let (mut trusted, mut conditional, mut untrusted) = (0, 0, 0);
        let mut latest_sync: Option<SystemTime> = None;
        for peer in peers.values() {
            match peer.trust_level {
                FederationTrustLevel::Full => trusted += 1,
                FederationTrustLevel::Conditional => conditional += 1,
                FederationTrustLevel::Untrusted => untrusted += 1,
            }
            if let Some(sync) = peer.last_sync {
                latest_sync = Some(latest_sync.map_or(sync, |prev: SystemTime| prev.max(sync)));
            }
        }
        FederationStatus {
            local_ca_id: self.local_ca_id.clone(),
            total_peers: peers.len(),
            trusted_peers: trusted,
            conditional_peers: conditional,
            untrusted_peers: untrusted,
            last_sync: latest_sync,
        }
    }

    pub async fn get_events(&self) -> Vec<FederationEvent> {
        self.events.read().await.clone()
    }

    async fn record_event(&self, event_type: FederationEventType, ca_id: &str, details: String) {
        self.events.write().await.push(FederationEvent {
            event_type,
            ca_id: ca_id.to_string(),
            timestamp: SystemTime::now(),
            details,
        });
    }
}

/// SHA-256 fingerprint of a peer's public key.  Returns `None` for
/// empty keys (e.g. the placeholder keys used in unit tests).
fn derive_peer_fingerprint(public_key: &[u8]) -> Option<PeerCertFingerprint> {
    if public_key.is_empty() {
        return None;
    }
    let digest: [u8; 32] = Sha256::digest(public_key).into();
    Some(digest)
}

/// Whether the byzantine detector has any record of this `ca_id`
/// indicating Byzantine behaviour.
///
/// We use the detection summary instead of forcing a state-proof
/// revalidation, because the federation manager doesn't always have a
/// fresh state proof at hand.  Any peer appearing in the suspicious-
/// nodes list with at least one failed verification is treated as
/// flagged.
async fn detector_flags_peer(detector: &ByzantineDetector, ca_id: &str) -> bool {
    match detector.get_detection_summary().await {
        Ok(summary) => summary
            .top_suspicious_nodes
            .iter()
            .any(|n| n.node_id == ca_id && n.failed_verifications > 0),
        Err(e) => {
            debug!("ByzantineDetector summary error: {e}");
            false
        }
    }
}

#[cfg(test)]
#[path = "tests/federation.rs"]
mod tests;
