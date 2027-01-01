// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What the log holds and hands out.

use serde::{Deserialize, Serialize};
use sha2::Digest;
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::proof_of_state::StateProof;

/// Certificate log entry
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    /// Entry sequence number
    pub sequence_number: u64,
    /// Certificate DER bytes
    pub certificate_der: Vec<u8>,
    /// Certificate fingerprint (SHA-256)
    pub fingerprint: [u8; 32],
    /// Timestamp when logged
    pub timestamp: SystemTime,
    /// Common name from certificate
    pub common_name: String,
    /// Issuer CA identifier
    pub issuer_ca_id: String,
    /// Associated state proof
    pub state_proof: StateProof,
    /// Entry ID (hash of entry data)
    pub entry_id: [u8; 32],
    /// Merkle tree leaf hash
    pub leaf_hash: [u8; 32],
}

impl LogEntry {
    pub fn hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.sequence_number.to_be_bytes());
        hasher.update(&self.certificate_der);
        hasher.update(self.fingerprint);
        // Use 0 if timestamp is before UNIX_EPOCH (should never happen in practice)
        let timestamp_secs = self
            .timestamp
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        hasher.update(timestamp_secs.to_be_bytes());
        hasher.update(self.common_name.as_bytes());
        hasher.update(self.issuer_ca_id.as_bytes());
        hasher.finalize().into()
    }
}

/// Signed Certificate Timestamp
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedCertificateTimestamp {
    /// SCT version
    pub version: u8,
    /// Log ID
    pub log_id: [u8; 32],
    /// Timestamp
    pub timestamp: SystemTime,
    /// SCT signature
    pub signature: Vec<u8>,
    /// Extensions
    pub extensions: Vec<u8>,
}

/// Certificate Transparency proof
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CTProof {
    /// Log ID
    pub log_id: String,
    /// Entry sequence number
    pub sequence_number: u64,
    /// Merkle tree inclusion proof
    pub inclusion_proof: Vec<[u8; 32]>,
    /// Tree size at time of proof
    pub tree_size: u64,
    /// Root hash
    pub root_hash: [u8; 32],
    /// SCT for the entry
    pub sct: SignedCertificateTimestamp,
}

/// CT log statistics
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CTLogStats {
    pub log_id: String,
    pub total_entries: u64,
    pub shard_count: u64,
    pub shard_stats: Vec<ShardStats>,
    pub fingerprint_tracker_enabled: bool,
    pub last_update: SystemTime,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShardStats {
    pub shard_id: String,
    pub entry_count: u64,
    pub tree_size: u64,
    pub root_hash: [u8; 32],
}
