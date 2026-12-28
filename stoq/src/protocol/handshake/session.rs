// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The crypto session and the transport parameters of a connection.

use anyhow::{anyhow, Result};
use quinn::crypto::Session;
use std::sync::Arc;
use tracing::info;

use super::StoqHandshakeExtension;
use crate::protocol::transport_params;

/// STOQ-enhanced QUIC crypto session
pub struct StoqCryptoSession {
    /// Base crypto session (retained for future QUIC crypto trait integration)
    _inner: Box<dyn Session>,

    /// STOQ handshake extension
    extension: Arc<StoqHandshakeExtension>,

    /// Connection ID
    conn_id: String,
}

impl StoqCryptoSession {
    /// Create new STOQ crypto session
    pub fn new(
        inner: Box<dyn Session>,
        extension: Arc<StoqHandshakeExtension>,
        conn_id: String,
    ) -> Self {
        Self {
            _inner: inner,
            extension,
            conn_id,
        }
    }

    /// Process handshake with STOQ extensions
    pub fn process_handshake(&mut self, data: &[u8]) -> Result<()> {
        // Let base session process first
        // Note: This is simplified - actual integration would hook into quinn's crypto traits

        // Add FALCON verification if enabled
        if self.extension.falcon_transport.is_some() {
            // Extract peer ID from connection
            let peer_id = self.conn_id.clone(); // Simplified

            // Look for FALCON signature in handshake
            // In real implementation, this would parse TLS extensions
            if data.len() > 100 {
                // Simplified check
                let sig_start = data.len().saturating_sub(100);
                let potential_sig = &data[sig_start..];

                // Try to verify as FALCON signature
                if let Ok(valid) = self.extension.verify_falcon_signature(
                    &peer_id,
                    potential_sig,
                    &data[..sig_start],
                ) {
                    if valid {
                        info!("FALCON handshake verification succeeded for {}", peer_id);
                    } else if self.extension.require_falcon {
                        return Err(anyhow!("FALCON verification required but failed"));
                    }
                }
            }
        }

        Ok(())
    }
}

/// Transport parameters builder for STOQ
pub struct StoqTransportParams {
    params: Vec<(u64, Vec<u8>)>,
}

impl Default for StoqTransportParams {
    fn default() -> Self {
        Self::new()
    }
}

impl StoqTransportParams {
    /// Create new transport parameters
    pub fn new() -> Self {
        Self { params: Vec::new() }
    }

    /// Add STOQ extensions enabled flag
    pub fn with_stoq_extensions(mut self, enabled: bool) -> Self {
        self.params.push((
            transport_params::STOQ_EXTENSIONS_ENABLED,
            vec![if enabled { 1 } else { 0 }],
        ));
        self
    }

    /// Add FALCON enabled flag
    pub fn with_falcon(mut self, enabled: bool) -> Self {
        self.params.push((
            transport_params::FALCON_ENABLED,
            vec![if enabled { 1 } else { 0 }],
        ));
        self
    }

    /// Add FALCON public key
    pub fn with_falcon_key(mut self, key: Vec<u8>) -> Self {
        self.params.push((transport_params::FALCON_PUBLIC_KEY, key));
        self
    }

    /// Add maximum shard size
    pub fn with_max_shard_size(mut self, size: u32) -> Self {
        let mut buf = Vec::with_capacity(4);
        buf.extend_from_slice(&size.to_be_bytes());
        self.params.push((transport_params::MAX_SHARD_SIZE, buf));
        self
    }

    /// Build the parameters
    pub fn build(self) -> Vec<(u64, Vec<u8>)> {
        self.params
    }
}
