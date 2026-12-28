// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Which cipher suites a node offers, and which one two nodes take.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Cipher Suite Negotiation (R8)
// ---------------------------------------------------------------------------

/// Cipher suites supported by STOQ.
///
/// R8 policy: Standard suite is mandatory on Public networks. Private and
/// Anonymous networks may negotiate alternative suites by mutual agreement.
/// Standard is the default for ALL networks unless both peers agree otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CipherSuite {
    /// Standard suite: FALCON-1024 + Kyber-1024 KEM + AES-256-GCM.
    /// Mandatory on Public networks. Default for all networks.
    #[default]
    Standard,
    /// Lightweight suite: FALCON-512 + Kyber-768 + ChaCha20-Poly1305.
    /// Allowed on Private/Anonymous only, by mutual agreement.
    Lightweight,
    /// Maximum security suite: FALCON-1024 + Kyber-1024 + AES-256-GCM + double-ratchet.
    /// Available on any network type.
    MaxSecurity,
}

impl std::fmt::Display for CipherSuite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CipherSuite::Standard => write!(f, "FALCON1024-KYBER1024-AES256GCM"),
            CipherSuite::Lightweight => write!(f, "FALCON512-KYBER768-CHACHA20POLY1305"),
            CipherSuite::MaxSecurity => write!(f, "FALCON1024-KYBER1024-AES256GCM-DR"),
        }
    }
}

/// Cipher suite negotiation proposal sent during STOQ handshake.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CipherSuiteProposal {
    /// Suites the proposer supports, in preference order.
    pub supported: Vec<CipherSuite>,
    /// Whether the proposer is on a Public network (forces Standard).
    pub is_public: bool,
}

impl CipherSuiteProposal {
    /// Create a proposal for a Public network.
    /// Only Standard is allowed per R8.
    pub fn public() -> Self {
        Self {
            supported: vec![CipherSuite::Standard],
            is_public: true,
        }
    }

    /// Create a proposal for a Private or Anonymous network.
    /// All suites are available, Standard is preferred.
    pub fn private_or_anonymous() -> Self {
        Self {
            supported: vec![
                CipherSuite::Standard,
                CipherSuite::MaxSecurity,
                CipherSuite::Lightweight,
            ],
            is_public: false,
        }
    }

    /// Negotiate with a peer's proposal.
    ///
    /// Returns the best mutually-supported cipher suite. If either peer is
    /// Public, only Standard is acceptable (R8). Otherwise, the first suite
    /// in the local preference list that the peer also supports is chosen.
    pub fn negotiate(&self, peer: &CipherSuiteProposal) -> Result<CipherSuite> {
        // R8: if either side is Public, Standard is mandatory
        if self.is_public || peer.is_public {
            if self.supported.contains(&CipherSuite::Standard)
                && peer.supported.contains(&CipherSuite::Standard)
            {
                return Ok(CipherSuite::Standard);
            }
            return Err(anyhow!(
                "R8 violation: Public network requires Standard cipher suite"
            ));
        }

        // Find first mutually supported suite (local preference order)
        for suite in &self.supported {
            if peer.supported.contains(suite) {
                return Ok(*suite);
            }
        }

        Err(anyhow!("No mutually supported cipher suite"))
    }

    /// Serialize the proposal for transport parameter exchange.
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Deserialize a proposal from transport parameter bytes.
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        serde_json::from_slice(data).map_err(|e| anyhow!("failed to parse cipher proposal: {e}"))
    }
}
