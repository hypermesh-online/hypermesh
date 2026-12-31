// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! One stream of a connection: whole messages in and out.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use crate::transport::metrics::TransportMetrics;
use crate::transport::silence::stands_still;

/// Of one framed message. A handshake carries the sender's key and a proof that names it, and a key
/// that was changed as often as it may be takes 26 KB (`hypermesh_lib::sign`): 135 KB of text.
const LONGEST_MSG: usize = 160 * 1024;

/// What is given to the connection, or taken from it, at once. It is small, so that a slow line gets
/// one through within the patience of [`Stream::send_steadily`].
const PIECE: usize = 16 * 1024;
/// Bytes that a peer may send before they are read here, on all its streams together.
pub(crate) const UNREAD: u32 = 2 * 1024 * 1024;
/// And on one of them.
pub(crate) const UNREAD_OF_STREAM: u32 = 512 * 1024;
/// A node reads what a peer has to say one after the other. If what waits used up all of
/// [`UNREAD`], nothing more would come of the message that is being read, and both sides would wait
/// for good. So a node has no more than this waiting at a peer; the rest is for answers.
pub(crate) const WAITING: u32 = UNREAD / 2;
/// How long the end of a message may take, however steadily it moves.
const LAST: Duration = Duration::from_secs(120);

const TAKES_NOTHING: &str = "the peer takes nothing any more";

/// Bidirectional stream over a connection
pub struct Stream {
    connection: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    metrics: Arc<TransportMetrics>,
    /// For a stream that this side opened: its share of [`WAITING`], once it has a message.
    waiting: Option<Arc<Semaphore>>,
    turn: Option<OwnedSemaphorePermit>,
}

impl Stream {
    pub(crate) fn new(
        connection: quinn::Connection,
        (send, recv): (quinn::SendStream, quinn::RecvStream),
        metrics: Arc<TransportMetrics>,
        waiting: Option<Arc<Semaphore>>,
    ) -> Self {
        Self {
            connection,
            send,
            recv,
            metrics,
            waiting,
            turn: None,
        }
    }

    /// Wait until the peer has read enough of what it was sent before. The turn is over when the
    /// stream is dropped, which is after the answer.
    async fn wait_for_turn(&mut self, length: usize) -> Result<()> {
        if let Some(waiting) = &self.waiting {
            let unread = u32::try_from(length).unwrap_or(u32::MAX);
            let turn = waiting.clone();
            let turn = turn.acquire_many_owned(unread.min(UNREAD_OF_STREAM));
            self.turn = Some(turn.await?);
        }
        Ok(())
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
        self.wait_for_turn(data.len()).await?;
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
        self.wait_for_turn(bytes.len()).await?;
        self.send.write_all(&bytes).await?;
        self.send.finish()?;
        self.metrics.record_bytes_sent(bytes.len());
        Ok(())
    }

    /// Where the peer is.
    pub fn peer_address(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    /// Send a large message and return once the peer has all of it. If it takes nothing for as long
    /// as `patience`, the rest is given up: until then this side has it in memory.
    pub async fn send_steadily(&mut self, data: Bytes, patience: Duration) -> Result<()> {
        #[cfg(feature = "garble")]
        let data = Bytes::from(crate::garble::message(&data));
        let length = data.len();
        self.wait_for_turn(length).await?;
        let sent = self.send_pieces(data, patience).await;
        if sent.is_err() {
            let _ = self.send.reset(0_u32.into()); // Frees what is not acknowledged.
        }
        sent?;
        self.metrics.record_bytes_sent(length);
        Ok(())
    }

    async fn send_pieces(&mut self, mut data: Bytes, patience: Duration) -> Result<()> {
        while !data.is_empty() {
            let piece = data.split_to(data.len().min(PIECE));
            let taken = timeout(patience, self.send.write_chunk(piece)).await;
            taken.map_err(|_| anyhow!(TAKES_NOTHING))??;
        }
        self.send.finish()?;
        self.arrives(patience).await
    }

    /// Wait until the peer has all of a message that was sent. What was sent waits on this side
    /// first, on a slow line for long: only if nothing moves for `patience` has the peer stopped.
    pub async fn arrives(&mut self, patience: Duration) -> Result<()> {
        let acknowledged = tokio::select! {
            acknowledged = timeout(LAST, self.send.stopped()) => acknowledged.ok(),
            () = stands_still(&self.connection, patience) => None,
        };
        acknowledged.ok_or_else(|| anyhow!(TAKES_NOTHING))??;
        Ok(())
    }

    /// The next bytes of a message, or `None` after the last.
    pub async fn receive_piece(&mut self) -> Result<Option<Bytes>> {
        let piece = self.recv.read_chunk(PIECE, true).await?;
        let piece = piece.map(|piece| piece.bytes);
        self.metrics
            .record_bytes_received(piece.as_ref().map_or(0, Bytes::len));
        Ok(piece)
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
