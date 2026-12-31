// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! One stream of a connection: whole messages in and out.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use std::sync::Arc;

use crate::transport::metrics::TransportMetrics;

/// Of one framed message. A handshake carries the sender's key and a proof that names it, and a key
/// that was changed as often as it may be takes 26 KB (`hypermesh_lib::sign`): 135 KB of text.
const LONGEST_MSG: usize = 160 * 1024;

/// Bidirectional stream over a connection
pub struct Stream {
    connection: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    metrics: Arc<TransportMetrics>,
}

impl Stream {
    pub(crate) fn new(
        connection: quinn::Connection,
        send: quinn::SendStream,
        recv: quinn::RecvStream,
        metrics: Arc<TransportMetrics>,
    ) -> Self {
        Self {
            connection,
            send,
            recv,
            metrics,
        }
    }

    /// A value only the two ends of this TLS session can compute (RFC 5705).
    ///
    /// Signing it ties a signature to the session: someone who relays messages
    /// between two sessions holds two different values.
    pub fn channel_binding(&self) -> Result<[u8; 32]> {
        let mut binding = [0u8; 32];
        self.connection
            .export_keying_material(&mut binding, b"EXPORTER-STOQ-channel-binding", b"")
            .map_err(|_| anyhow!("this session has no channel binding"))?;
        Ok(binding)
    }

    /// Send data over the stream with zero-copy optimization
    pub async fn send(&mut self, data: &[u8]) -> Result<()> {
        #[cfg(feature = "garble")]
        let data = &crate::garble::message(data)[..];
        // Use zero-copy when possible
        if data.len() <= 1024 * 1024 {
            // 1MB threshold for zero-copy
            let bytes = Bytes::copy_from_slice(data);
            self.send.write_all(&bytes).await?;
        } else {
            // Large data - use streaming
            self.send.write_all(data).await?;
        }
        self.send.finish()?;
        self.metrics.record_bytes_sent(data.len());
        Ok(())
    }

    /// Send bytes directly for zero-copy operations
    pub async fn send_bytes(&mut self, bytes: Bytes) -> Result<()> {
        #[cfg(feature = "garble")]
        let bytes = Bytes::from(crate::garble::message(&bytes));
        self.send.write_all(&bytes).await?;
        self.send.finish()?;
        self.metrics.record_bytes_sent(bytes.len());
        Ok(())
    }

    /// Receive data from the stream, up to 64KB.
    ///
    /// Sufficient for handshakes and control messages from peers that are not
    /// authenticated yet. Use [`Self::receive_limited`] for larger messages.
    pub async fn receive(&mut self) -> Result<Bytes> {
        self.receive_limited(64 * 1024).await
    }

    /// Receive data from the stream, up to `max_bytes`.
    ///
    /// Errors when the peer sends more. The buffer grows with the bytes that
    /// arrive, so the limit bounds memory without reserving it.
    pub async fn receive_limited(&mut self, max_bytes: usize) -> Result<Bytes> {
        let data = self.recv.read_to_end(max_bytes).await?;
        self.metrics.record_bytes_received(data.len());
        Ok(data.into())
    }

    /// Write a length-prefixed message WITHOUT closing the stream.
    ///
    /// Format: 4-byte big-endian length + payload.
    /// Use this for multi-message protocols (e.g., bilateral handshake).
    pub async fn write_msg(&mut self, data: &[u8]) -> Result<()> {
        #[cfg(feature = "garble")]
        let data = &crate::garble::handshake(data)[..];
        let len = u32::try_from(data.len())
            .map_err(|_| anyhow::anyhow!("Message too large: {} bytes", data.len()))?;
        self.send.write_all(&len.to_be_bytes()).await?;
        self.send.write_all(data).await?;
        self.metrics.record_bytes_sent(4 + data.len());
        Ok(())
    }

    /// Read a length-prefixed message from the stream.
    ///
    /// Expects 4-byte big-endian length header followed by payload.
    /// At most [`LONGEST_MSG`] bytes.
    pub async fn read_msg(&mut self) -> Result<Vec<u8>> {
        let mut len_buf = [0u8; 4];
        self.recv.read_exact(&mut len_buf).await?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len > LONGEST_MSG {
            return Err(anyhow::anyhow!(
                "Message too large: {len} bytes (max {LONGEST_MSG})"
            ));
        }
        let mut buf = vec![0u8; len];
        self.recv.read_exact(&mut buf).await?;
        self.metrics.record_bytes_received(4 + len);
        Ok(buf)
    }

    /// Write a single raw byte to the stream without framing.
    ///
    /// Used for connection-type discriminators that must be sent before
    /// any length-prefixed messages.
    pub async fn write_discriminator(&mut self, byte: u8) -> Result<()> {
        self.send.write_all(&[byte]).await?;
        self.metrics.record_bytes_sent(1);
        Ok(())
    }

    /// Read a single raw byte from the stream without framing.
    ///
    /// Used for connection-type discriminators that arrive before
    /// any length-prefixed messages.
    pub async fn read_discriminator(&mut self) -> Result<u8> {
        let mut buf = [0u8; 1];
        self.recv.read_exact(&mut buf).await?;
        self.metrics.record_bytes_received(1);
        Ok(buf[0])
    }

    /// Close the write half of the stream after all messages are sent.
    pub fn finish_send(&mut self) -> Result<()> {
        self.send.finish()?;
        Ok(())
    }
}
