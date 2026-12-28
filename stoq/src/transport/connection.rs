// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! STOQ Connection Management

use anyhow::{anyhow, Result};
use bytes::Bytes;
use parking_lot::Mutex;
use std::net::Ipv6Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::metrics::TransportMetrics;

/// Connection endpoint information
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// IPv6 address
    pub address: Ipv6Addr,
    /// Port number
    pub port: u16,
    /// Optional server name for SNI
    pub server_name: Option<String>,
}

impl Endpoint {
    /// Create a new endpoint
    pub fn new(address: Ipv6Addr, port: u16) -> Self {
        Self {
            address,
            port,
            server_name: None,
        }
    }

    /// Set server name for SNI
    pub fn with_server_name(mut self, name: String) -> Self {
        self.server_name = Some(name);
        self
    }

    /// Convert to socket address
    pub fn to_socket_addr(&self) -> std::net::SocketAddr {
        std::net::SocketAddr::from((self.address, self.port))
    }
}

/// Frame batch for syscall reduction optimization
pub struct FrameBatch {
    frames: Vec<Bytes>,
    max_size: usize,
    total_bytes: usize,
}

impl FrameBatch {
    pub fn new(max_size: usize) -> Self {
        Self {
            frames: Vec::with_capacity(max_size),
            max_size,
            total_bytes: 0,
        }
    }

    /// Add frame to batch (returns true if batch is full)
    pub fn add_frame(&mut self, frame: Bytes) -> bool {
        self.total_bytes += frame.len();
        self.frames.push(frame);
        self.frames.len() >= self.max_size
    }

    /// Flush all frames in batch
    pub fn flush(&mut self) -> Vec<Bytes> {
        let frames = std::mem::replace(&mut self.frames, Vec::with_capacity(self.max_size));
        self.total_bytes = 0;
        frames
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

/// Memory buffer pool for efficient buffer reuse (simplified for safety)
pub struct MemoryPool {
    buffer_size: usize,
    allocated_count: std::sync::atomic::AtomicUsize,
    max_buffers: usize,
}

impl MemoryPool {
    /// Create a new memory pool for efficient buffer management
    pub fn new(buffer_size: usize, max_buffers: usize) -> Self {
        Self {
            buffer_size,
            allocated_count: std::sync::atomic::AtomicUsize::new(0),
            max_buffers,
        }
    }

    /// Get a buffer from the pool (simplified for safety)
    pub fn get_buffer(&self) -> Option<bytes::BytesMut> {
        // Allocate new buffer if under limit
        if self.allocated_count.load(Ordering::Relaxed) < self.max_buffers {
            self.allocated_count.fetch_add(1, Ordering::Relaxed);
            return Some(bytes::BytesMut::with_capacity(self.buffer_size));
        }

        None
    }

    /// Return buffer to pool for reuse
    pub fn return_buffer(&self, mut buffer: bytes::BytesMut) {
        if buffer.capacity() >= self.buffer_size {
            // Clear buffer and drop safely - memory safety first
            buffer.clear();
            // Note: Actual zero-copy optimization requires careful lifetime management
            // For now, we prioritize safety by allowing normal deallocation
            // TODO: Implement proper shared buffer pool with Arc<Mutex<Vec<BytesMut>>>
        }
    }

    /// Get current pool statistics
    pub fn stats(&self) -> (usize, usize) {
        (0, self.allocated_count.load(Ordering::Relaxed)) // Pool size = 0 (no reuse)
    }
}

unsafe impl Send for MemoryPool {}
unsafe impl Sync for MemoryPool {}

/// PoS validation state for a connection.
///
/// Tracks whether bilateral Proof of State validation has completed
/// for this connection. Data exchange MUST NOT proceed until both
/// sides have validated each other's PoS tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosValidationState {
    /// PoS validation has not yet been performed
    Pending,
    /// PoS validation passed — connection is authenticated
    Validated,
    /// PoS validation failed — connection should be rejected
    Rejected,
    /// PoS validation is not required (Anonymous mode)
    NotRequired,
}

/// Active QUIC connection with adaptive network tiers optimizations
pub struct Connection {
    pub(crate) inner: quinn::Connection,
    endpoint: Endpoint,
    metrics: Arc<TransportMetrics>,
    memory_pool: Arc<MemoryPool>,
    frame_batch: Arc<Mutex<FrameBatch>>,
    last_activity: AtomicU64,
    idle_timeout: u64, // Connection-specific idle timeout
    /// Bilateral PoS validation state — gates data exchange
    pos_state: std::sync::atomic::AtomicU8,
    /// Last known local socket address for connection migration detection
    last_local_addr: parking_lot::Mutex<Option<std::net::SocketAddr>>,
}

impl PosValidationState {
    fn to_u8(self) -> u8 {
        match self {
            PosValidationState::Pending => 0,
            PosValidationState::Validated => 1,
            PosValidationState::Rejected => 2,
            PosValidationState::NotRequired => 3,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => PosValidationState::Validated,
            2 => PosValidationState::Rejected,
            3 => PosValidationState::NotRequired,
            _ => PosValidationState::Pending,
        }
    }
}

impl Connection {
    /// Create new connection with adaptive network tiers optimizations
    pub fn new_optimized(
        inner: quinn::Connection,
        endpoint: Endpoint,
        metrics: Arc<TransportMetrics>,
        memory_pool: Arc<MemoryPool>,
        frame_batch_size: usize,
        idle_timeout: u64,
    ) -> Self {
        Self {
            inner,
            endpoint,
            metrics,
            memory_pool,
            frame_batch: Arc::new(Mutex::new(FrameBatch::new(frame_batch_size))),
            last_activity: AtomicU64::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_else(|_| std::time::Duration::from_secs(0))
                    .as_secs(),
            ),
            idle_timeout,
            pos_state: std::sync::atomic::AtomicU8::new(PosValidationState::Pending.to_u8()),
            last_local_addr: parking_lot::Mutex::new(None),
        }
    }

    /// Update the last known local address for migration detection.
    pub fn update_local_addr(&self, addr: std::net::SocketAddr) {
        *self.last_local_addr.lock() = Some(addr);
    }

    /// Check if the connection's local address has changed, indicating
    /// a potential network migration (e.g., WiFi -> cellular).
    pub fn migration_eligible(&self) -> bool {
        let stored = *self.last_local_addr.lock();
        match stored {
            Some(last) => {
                let current = self.inner.local_ip();
                // If QUIC reports a local IP and it differs from last known, migration occurred
                match current {
                    Some(ip) => {
                        let last_ip = match last {
                            std::net::SocketAddr::V4(v4) => std::net::IpAddr::V4(*v4.ip()),
                            std::net::SocketAddr::V6(v6) => std::net::IpAddr::V6(*v6.ip()),
                        };
                        ip != last_ip
                    }
                    None => false,
                }
            }
            None => false, // No previous address recorded
        }
    }

    /// Set the PoS validation state for this connection.
    pub fn set_pos_state(&self, state: PosValidationState) {
        self.pos_state.store(state.to_u8(), Ordering::Release);
    }

    /// Get the current PoS validation state.
    pub fn pos_state(&self) -> PosValidationState {
        PosValidationState::from_u8(self.pos_state.load(Ordering::Acquire))
    }

    /// Check if this connection has passed PoS validation or is exempt.
    ///
    /// Returns `true` if data exchange is allowed (Validated or NotRequired).
    /// Returns `false` if still Pending or Rejected.
    pub fn is_pos_authenticated(&self) -> bool {
        matches!(
            self.pos_state(),
            PosValidationState::Validated | PosValidationState::NotRequired
        )
    }

    /// Get the connection ID
    pub fn id(&self) -> String {
        format!("{:?}", self.inner.stable_id())
    }

    /// Current best estimate of round-trip time to the peer.
    ///
    /// This is QUIC's continuously-measured RTT (from ACK timing), not a
    /// placeholder — it is a real proximity signal to this peer. It is the
    /// measurement NGauge's placement layer consumes to make matrix distance
    /// mean something physical (`ngauge::placement::LocalityProvider`), instead
    /// of clustering over the identity-derived (uniform-random) cell. RTT is a
    /// *proximity metric for placement only* — never a proof field and never an
    /// admission gate (VISION.md §6, §5.5).
    pub fn rtt(&self) -> std::time::Duration {
        self.inner.rtt()
    }

    /// Accept a bidirectional stream
    pub async fn accept_bi(&self) -> Result<(quinn::SendStream, quinn::RecvStream)> {
        self.update_activity();
        self.inner
            .accept_bi()
            .await
            .map_err(|e| anyhow!("Failed to accept bidirectional stream: {e}"))
    }

    /// Open a bidirectional stream
    pub async fn open_bi(&self) -> Result<(quinn::SendStream, quinn::RecvStream)> {
        self.update_activity();
        self.inner
            .open_bi()
            .await
            .map_err(|e| anyhow!("Failed to open bidirectional stream: {e}"))
    }

    /// Get the remote endpoint
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Open a new bidirectional stream
    pub async fn open_stream(&self) -> Result<Stream> {
        let (send, recv) = self.inner.open_bi().await?;
        Ok(Stream::new(
            self.inner.clone(),
            send,
            recv,
            self.metrics.clone(),
        ))
    }

    /// Accept an incoming bidirectional stream
    pub async fn accept_stream(&self) -> Result<Stream> {
        let (send, recv) = self.inner.accept_bi().await?;
        Ok(Stream::new(
            self.inner.clone(),
            send,
            recv,
            self.metrics.clone(),
        ))
    }

    /// Check if connection is still active
    pub fn is_active(&self) -> bool {
        // In Quinn 0.11+, we check the close reason instead
        self.inner.close_reason().is_none()
    }

    /// Close the connection gracefully
    pub fn close(&self) {
        self.inner.close(0u32.into(), b"closing");
    }

    /// Check if connection is healthy with configurable staleness threshold
    pub fn is_healthy(&self) -> bool {
        // First check if connection is active
        if !self.is_active() {
            return false;
        }

        // Check for staleness using configured idle timeout
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_else(|_| std::time::Duration::from_secs(0))
            .as_secs();
        let last_activity = self.last_activity.load(Ordering::Relaxed);
        let idle_duration = now.saturating_sub(last_activity);

        // Connection is healthy if active and used within configured timeout
        idle_duration < self.idle_timeout
    }

    /// Update last activity timestamp
    pub fn update_activity(&self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_else(|_| std::time::Duration::from_secs(0))
            .as_secs();
        self.last_activity.store(now, Ordering::Relaxed);
    }

    /// Get last activity timestamp for LRU tracking
    pub fn last_activity(&self) -> u64 {
        self.last_activity.load(Ordering::Relaxed)
    }
}

impl Clone for Connection {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            endpoint: self.endpoint.clone(),
            metrics: self.metrics.clone(),
            memory_pool: self.memory_pool.clone(),
            frame_batch: self.frame_batch.clone(),
            last_activity: AtomicU64::new(self.last_activity.load(Ordering::Relaxed)),
            idle_timeout: self.idle_timeout,
            pos_state: std::sync::atomic::AtomicU8::new(self.pos_state.load(Ordering::Relaxed)),
            last_local_addr: parking_lot::Mutex::new(*self.last_local_addr.lock()),
        }
    }
}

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
    /// Max message size is 64KB.
    pub async fn read_msg(&mut self) -> Result<Vec<u8>> {
        let mut len_buf = [0u8; 4];
        self.recv.read_exact(&mut len_buf).await?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len > 64 * 1024 {
            return Err(anyhow::anyhow!("Message too large: {len} bytes (max 64KB)"));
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
