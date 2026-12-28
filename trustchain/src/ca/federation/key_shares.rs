//! The shares of a threshold key that this node holds.

use tracing::info;

use super::FederationManager;
use crate::crypto::threshold::KeyShare;
use crate::errors::{Result as TrustChainResult, TrustChainError};

impl FederationManager {
    // -- Key share management ------------------------------------------------

    /// Store a key share received from a federated CA.
    /// The share is validated against the CA's fingerprint before storage.
    pub async fn store_key_share(
        &self,
        ca_fingerprint: [u8; 32],
        share: KeyShare,
    ) -> TrustChainResult<()> {
        if share.key_fingerprint != ca_fingerprint {
            return Err(TrustChainError::InvalidRequest {
                reason: "Key share fingerprint mismatch: share fingerprint does not match CA fingerprint"
                    .to_string(),
            });
        }
        self.held_key_shares
            .write()
            .await
            .insert(ca_fingerprint, share);
        info!(
            "Stored key share for CA fingerprint {:02x}{:02x}..{:02x}{:02x}",
            ca_fingerprint[0], ca_fingerprint[1], ca_fingerprint[30], ca_fingerprint[31]
        );
        Ok(())
    }

    /// Retrieve our key share for a specific CA.
    pub async fn get_key_share(&self, ca_fingerprint: &[u8; 32]) -> Option<KeyShare> {
        self.held_key_shares
            .read()
            .await
            .get(ca_fingerprint)
            .cloned()
    }

    /// List all CA fingerprints for which we hold shares.
    pub async fn held_share_fingerprints(&self) -> Vec<[u8; 32]> {
        self.held_key_shares.read().await.keys().cloned().collect()
    }

    /// Remove a key share (e.g., on key refresh or CA decommission).
    pub async fn remove_key_share(&self, ca_fingerprint: &[u8; 32]) -> Option<KeyShare> {
        self.held_key_shares.write().await.remove(ca_fingerprint)
    }

    /// Collect key shares from federation peers for threshold signing.
    ///
    /// In alpha: this is LOCAL-ONLY (collects from held_key_shares).
    /// In production: would send TAG_CA_SIGN_REQUEST to peers via STOQ.
    pub async fn collect_shares_for_signing(
        &self,
        ca_fingerprint: &[u8; 32],
        threshold: u8,
    ) -> TrustChainResult<Vec<KeyShare>> {
        let mut shares = Vec::new();
        if let Some(share) = self.held_key_shares.read().await.get(ca_fingerprint) {
            shares.push(share.clone());
        }

        // In production: would query peers for their shares via STOQ.
        // For alpha: we can only collect locally held shares.

        if shares.len() < threshold as usize {
            return Err(TrustChainError::InvalidRequest {
                reason: format!(
                    "Insufficient shares: have {}, need {}. Remote collection not yet implemented.",
                    shares.len(),
                    threshold
                ),
            });
        }

        Ok(shares)
    }
}
