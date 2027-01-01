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
use super::unread::{self, Waiting};

mod stream;
pub use stream::Stream;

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
    /// Since when the peer leaves unanswered what wants an answer
    pub(super) unanswered: Arc<parking_lot::Mutex<Option<tokio::time::Instant>>>,
    /// Room for what waits to be read by the peer
    pub(super) waiting: Waiting,
    /// Bytes that the peer may send before they are read
    pub(super) lets_unread: u32,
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
            unanswered: Arc::default(),
            waiting: Waiting::default(),
            lets_unread: unread::MOST,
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
        let stream = self.inner.open_bi().await?;
        let (metrics, waiting) = (self.metrics.clone(), self.waiting.clone());
        let connection = self.inner.clone();
        Ok(Stream::new(connection, stream, metrics, Some(waiting)))
    }

    /// Accept an incoming bidirectional stream
    pub async fn accept_stream(&self) -> Result<Stream> {
        let stream = self.inner.accept_bi().await?;
        let (connection, metrics) = (self.inner.clone(), self.metrics.clone());
        Ok(Stream::new(connection, stream, metrics, None))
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
            unanswered: self.unanswered.clone(),
            waiting: self.waiting.clone(),
            lets_unread: self.lets_unread,
        }
    }
}
