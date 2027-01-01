// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What two nodes tell each other right after the bilateral PoS handshake,
//! on the same stream: which network they are on, the Kyber key others must
//! use to encrypt to them, and how much of what is sent may wait there.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tracing::{debug, warn};

use crate::identity::FalconIdentity;
use hypermesh_lib::NodeSigner;

/// How long to wait for a peer that may be too old to send metadata.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Every field defaults, so that nodes of different ages understand each other.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct PeerMetadata {
    /// Nodes with the same network id sync with each other.
    #[serde(default)]
    pub network_id: String,
    #[serde(default)]
    pub encryption_key: Option<SignedEncryptionKey>,
    /// Bytes that the other side may send before they are read
    /// ([`stoq::Connection::may_leave_unread`]).
    #[serde(default)]
    pub lets_unread: u32,
}

impl PeerMetadata {
    pub(crate) async fn send(&self, stream: &mut stoq::Stream) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|e| anyhow!("encode peer metadata: {e}"))?;
        stream.write_msg(&bytes).await
    }

    /// Read the peer's metadata, or the defaults if it sends none.
    pub(crate) async fn read(stream: &mut stoq::Stream) -> Self {
        match tokio::time::timeout(READ_TIMEOUT, stream.read_msg()).await {
            Ok(Ok(bytes)) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                warn!("Unreadable peer metadata: {e}");
                Self::default()
            }),
            Ok(Err(e)) => {
                warn!("Peer sent no metadata: {e}");
                Self::default()
            }
            Err(_) => {
                debug!("Timed out waiting for peer metadata");
                Self::default()
            }
        }
    }
}

/// A node's Kyber-1024 public key, signed by its FALCON-1024 identity.
///
/// The handshake proves the FALCON identity; this signature extends that proof
/// to the encryption key, so nobody can hand out their own key for the node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedEncryptionKey {
    kyber_pubkey: String,
    signature: String,
}

impl SignedEncryptionKey {
    pub fn issue(identity: &FalconIdentity) -> Result<Self> {
        let digest = Self::digest(&identity.node_id, &identity.kyber_public_key);
        Ok(Self {
            kyber_pubkey: hex::encode(&identity.kyber_public_key),
            signature: hex::encode(NodeSigner::sign(identity, &digest)?),
        })
    }

    /// The key, if `falcon_pubkey` signed it for `node_id`.
    pub(crate) fn verify(&self, node_id: &str, falcon_pubkey: &[u8]) -> Option<Vec<u8>> {
        let key = hex::decode(&self.kyber_pubkey).ok()?;
        let signature = hex::decode(&self.signature).ok()?;
        let digest = Self::digest(node_id, &key);
        FalconIdentity::verify_signature(falcon_pubkey, &digest, &signature)
            .unwrap_or(false)
            .then_some(key)
    }

    fn digest(node_id: &str, kyber_pubkey: &[u8]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new_derive_key("HYPERMESH-ENCRYPTION-KEY-V1");
        hasher.update(node_id.as_bytes());
        hasher.update(kyber_pubkey);
        *hasher.finalize().as_bytes()
    }
}

#[cfg(test)]
#[path = "tests/peer_metadata.rs"]
mod tests;
