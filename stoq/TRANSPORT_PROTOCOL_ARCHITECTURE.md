# STOQ Transport/Protocol Architecture

## Overview

STOQ's transport and protocol layers implement a sophisticated QUIC-based transport system with FALCON-1024 signatures, PoS token validation, and intelligent protocol extensions. The QUIC tunnel's key exchange is classical today: every transport constructor installs the rustls `ring` provider, which has no X25519MLKEM768 group. The workspace enables rustls `aws_lc_rs` + `prefer-post-quantum`, but no code selects that provider. This document describes the architectural design decisions and error handling patterns.

## Error Handling Architecture

### Typed Error Hierarchy

STOQ defines a structured error type system (`stoq/src/errors.rs`, `stoq/src/error_utils.rs`) for better debugging and error recovery. The transport and protocol code still returns `anyhow::Result`; nothing outside those two files constructs these types yet:

```rust
StoqError
├── Transport(TransportError)     // Connection, stream, endpoint errors
├── Protocol(ProtocolError)       // PoS validation, frames, sharding
├── Network(NetworkError)         // Isolation, tunnels, privacy tiers
├── Security(SecurityError)       // Crypto, certificates, validation
└── Api(ApiError)                 // Handler, serialization, requests
```

### Transport Errors (Connection Lifecycle)

**Structured Context**: Every transport error includes specific context for debugging:

```rust
TransportError::ConnectionFailed {
    remote: String,          // "[::1]:9292"
    reason: String,          // "connection timeout"
}

TransportError::StreamError {
    stream_id: Option<u64>,  // 42 (if known)
    operation: String,       // "read" or "write"
    reason: String,          // "stream reset by peer"
}
```

**Error Construction Patterns**:

```rust
use stoq::error_utils::transport;

// Explicit context (the helpers return a StoqError value)
return Err(transport::connection_failed("[::1]:9292", "timeout after 30s"));

// Builder pattern for complex errors
return Err(TransportErrorBuilder::new()
    .remote("[::1]:9292")
    .stream_id(42)
    .operation("read")
    .stream_error("connection reset"));
```

### Protocol Errors (PoS Validation, Frames, Sharding)

**Proof of State Validation**: Detailed error reporting for four-proof validation:

```rust
ProtocolError::ValidationFailed {
    token_id: Vec<u8>,       // Token identifier for debugging
    errors: Vec<String>,     // ["Invalid Proof of Space", "Token has expired"]
}

ProtocolError::InvalidProof {
    proof_type: ProofType,   // Space | Stake | Work | Time
    reason: String,          // "identity not bound to issuer key"
}
```

**Frame Processing Errors**:

```rust
ProtocolError::FrameDecodeFailed {
    frame_type: Option<u64>,  // 0xfe000001 (STOQ_TOKEN)
    reason: String,           // "insufficient data: expected 48 bytes"
}

ProtocolError::ShardReassemblyFailed {
    shard_id: u32,            // 123
    reason: String,           // "missing shard 3 of 10"
}
```

**Security**: Replay attack detection with evidence:

```rust
ProtocolError::TokenReplayDetected {
    token_hash: [u8; 32],    // Hash of replayed token
}
```

### QUIC Error Translation

`From` impls in `errors.rs` translate QUIC errors into structured types with error codes:

```rust
quinn::ConnectionError -> TransportError::QuicError {
    error_code: Some(0x02),  // TransportError
    reason: "connection reset"
}

quinn::ConnectError -> TransportError::ConnectionFailed {
    remote: "invalid-address",
    reason: "IPv4 not supported"
}
```

## Protocol Layer Design

### Four-Proof PoS Token Validation

**Location**: `stoq/src/protocol/pos_validator.rs`

Every PoS token requires validation of ALL four proofs:

1. **ProofOfSpace (WHERE)**: Storage location and matrix position (capacity is descriptive, never a gate)
2. **ProofOfStake (WHO)**: Authorization: the identity bound to the issuer key (no stake amount)
3. **ProofOfWork (WHAT/HOW)**: Hash of the work done (no difficulty target)
4. **ProofOfTime (WHEN)**: Timestamp, sequence ordering, chain continuity

**Validation Pipeline**:

```rust
PosTokenValidator::validate_token(&token)
    ├── Return the cached result for a known token id
    ├── Check token expiry (expires_at)
    ├── Check the four proofs are structurally valid (no magnitude is compared)
    ├── Check the PoStake identity is bound to the issuer key
    ├── Check transport bindings (matrix position set, chain continuity past genesis)
    └── Verify FALCON-1024 signature (TrustChain client if set, otherwise locally)
```

**Caching**: 5-minute TTL validation cache prevents redundant validation:
- Cache key: Token ID
- Cache hit: Return cached result
- Cache miss: Full validation → Cache result
- Metrics: cache_hits, cache_misses, avg_validation_time_us

### STOQ Custom Frames

**Location**: `stoq/src/protocol/frames.rs`

STOQ defines 6 custom QUIC frame types (private use range 0xfe000000+):

| Frame Type | ID | Purpose |
|------------|----|----|
| STOQ_TOKEN | 0xfe000001 | PoS token for packet validation |
| STOQ_SHARD | 0xfe000002 | Shard metadata for reassembly |
| STOQ_HOP | 0xfe000003 | Routing hop information |
| STOQ_SEED | 0xfe000004 | Distribution seed nodes |
| FALCON_SIG | 0xfe000005 | Quantum-resistant signature |
| FALCON_KEY | 0xfe000006 | Public key exchange |

**Frame Encoding**: Zero-copy varint encoding with proper error handling:

```rust
StoqFrame::encode() -> Result<Bytes>
    ├── Encode frame type (varint)
    ├── Encode frame-specific data
    └── Return frozen bytes (zero-copy)

StoqFrame::decode(bytes) -> Result<StoqFrame>
    ├── Decode frame type (varint)
    ├── Match frame type → decode specific frame
    └── Unknown frames → StoqFrame::Unknown (forward compat)
```

**Error Handling**: Frames that fail to decode don't crash:

```rust
// Instead of: frames::StoqFrame::decode(data).unwrap()
match frames::StoqFrame::decode(data) {
    Ok(frame) => process_frame(frame),
    Err(e) => protocol::frame_decode_failed(frame_type, e.to_string())
}
```

### Shard Reassembly

**Location**: `stoq/src/protocol/handler_ops.rs` (StoqProtocolHandler)

**Reassembly State Machine**:

```
Shard Received
    ├── Check shard_id exists in storage
    ├── Create ShardStorage if new
    ├── Validate shard consistency (total_shards match)
    ├── Check for duplicate sequence
    ├── Store shard
    ├── Count shards: len == total_shards?
    │   ├── Yes: Trigger reassembly → Remove from storage
    │   └── No: Wait for more shards
    └── Cleanup expired incomplete collections (>30s)
```

**Error Cases**:

1. **Shard count mismatch**: Expected 10 shards, received shard claiming 8 total
2. **Duplicate shard**: Sequence 3 already stored for this shard_id
3. **Reassembly failure**: Hash mismatch after combining shards
4. **Timeout**: Incomplete shard collection after 30 seconds

### Token Validation and Replay Protection

**Token Lifecycle**:

```
Token Creation
    ├── Generate hash (packet data)
    ├── Assign sequence number
    ├── Record timestamp (UNIX epoch)
    └── Sign with FALCON (if available)

Token Validation
    ├── Check expiry (timestamp + 300s < current_time)
    ├── Check replay cache (token_hash seen before?)
    │   ├── Found: Reject (replay attack)
    │   └── Not found: Cache hash → Continue
    ├── Validate sequence number > 0
    └── Update connection state
```

**Replay Protection**: Token hash cache with 5-minute retention:

```rust
token_cache: Arc<RwLock<HashMap<[u8; 32], Instant>>>

// Cache cleanup on validation
cache.retain(|_, timestamp| now - timestamp < 300s);

// Replay detection (logged; the token is reported invalid, no typed error is raised)
if cache.contains_key(&token.hash) {
    return Ok(false);
}
cache.insert(token.hash, now);
```

This check runs only from `StoqProtocolHandler::process_frame`, which no receive path calls yet.

## Connection State Management

### Connection Pool Architecture

**Location**: `stoq/src/transport/manager/` (`mod.rs`, `connections.rs`)

STOQ maintains multiple connection management structures:

1. **Active Connections**: `DashMap<String, Arc<Connection>>`
2. **Connection Pool**: `DashMap<String, Vec<Arc<Connection>>>`
3. **Connection Multiplexer**: `DashMap<String, VecDeque<Arc<Connection>>>`
4. **Adaptive Connections**: `DashMap<String, Arc<AdaptiveConnection>>`

**Health Checking** (`cleanup_unhealthy_connections`; no background task schedules it, a caller must):

```
On each call
    ├── Iterate connection pools
    ├── For each connection:
    │   ├── Check last_used_time
    │   ├── If idle > idle_timeout: Mark unhealthy
    │   └── If unhealthy: Remove from pool
    ├── Update metrics:
    │   ├── total_connections
    │   ├── total_healthy
    │   └── unhealthy_removed
    └── Update pool statistics
```

**LRU Eviction** (in `return_to_pool`, which has no caller yet, so the pool stays empty):

```rust
// When pool is full (max_connections reached)
let mut oldest_time = u64::MAX;
let mut lru_idx = 0;

for (idx, conn) in pool.iter().enumerate() {
    if conn.last_used < oldest_time {
        oldest_time = conn.last_used;
        lru_idx = idx;
    }
}

pool.remove(lru_idx); // Evict oldest connection
eviction_count += 1;
```

### Error Recovery Strategies

**Connection Failures**: `connect` does not retry; a caller can wrap it with exponential backoff:

```rust
const MAX_RETRIES: u32 = 3;
const BACKOFF_BASE: Duration = Duration::from_millis(100);

for attempt in 0..MAX_RETRIES {
    match transport.connect(endpoint).await {
        Ok(conn) => return Ok(conn),
        Err(e) if attempt < MAX_RETRIES - 1 => {
            let backoff = BACKOFF_BASE * 2u32.pow(attempt);
            tokio::time::sleep(backoff).await;
            continue;
        }
        Err(e) => return Err(transport::connection_failed(
            endpoint.to_string(),
            format!("failed after {} attempts: {}", MAX_RETRIES, e)
        )),
    }
}
```

**Stream Errors**: Graceful stream termination:

```rust
match stream.read(&mut buf).await {
    Ok(bytes) => process_data(bytes),
    Err(quinn::ReadError::ConnectionLost(_)) => {
        // Connection-level failure, close all streams
        cleanup_connection(conn_id).await?;
    }
    Err(quinn::ReadError::Reset(_)) => {
        // Stream reset by peer, close this stream only
        stream.stop(0)?;
    }
    Err(e) => {
        // Other error, report with context
        return Err(transport::stream_error(
            Some(stream.id()),
            "read",
            e.to_string()
        ));
    }
}
```

**Frame Decode Failures**: Unknown frames don't crash the connection:

```rust
match StoqFrame::decode(data) {
    Ok(StoqFrame::Unknown { frame_type, data }) => {
        // Log unknown frame, continue processing
        debug!("Received unknown frame type: {:?}", frame_type);
        Ok(())
    }
    Ok(frame) => process_frame(frame),
    Err(e) => {
        // Malformed frame, report but don't crash
        warn!("Frame decode failed: {}", e);
        Ok(()) // Continue processing other frames
    }
}
```

## Privacy Tier Integration

### Four Privacy Levels

**Network-Level Behavior**:

| Tier | Validation | Tracking | Rewards | Use Case |
|------|-----------|----------|---------|----------|
| **Anonymous** | None | No | None | Private browsing |
| **Private P2P** | Peer-only | Minimal | Low | Trusted friends |
| **Federated** | Network-level | Group-only | Medium | Organization network |
| **Public** | Full PoS | Full transparency | Maximum | Public HyperMesh node |

**Protocol Integration** (`StoqPosIntegration::validate_connection` in `stoq/src/protocol/pos_integration.rs`; the four network types map onto three `PrivacyMode` presets, and no connection path calls this yet):

```rust
let privacy = PrivacyMode::from(network_type);
if privacy == PrivacyMode::ANONYMOUS {
    // No PoS validation; the connection is registered
} else if privacy == PrivacyMode::PRIVATE {
    // P2P and Federated: registered without a PoS token
} else {
    // Public: a PoS token is required and must pass
    // PosTokenValidator::validate_token
}
```

## Performance Characteristics

### Validation Performance

**Metrics** (no recorded measurement backs these figures):
- Average validation time: ~50-200 microseconds
- Cache hit rate: 85-95% (with 5-minute TTL)
- Frame decode: ~10-50 microseconds (zero-copy)
- Shard reassembly: ~100-500 microseconds (depending on shard count)

### Connection Pool Performance

**Metrics**:
- Connection reuse rate: 0 today (`return_to_pool` has no caller, so every dial is a fresh handshake)
- Pool lookup: O(1) via DashMap
- LRU eviction: O(n) scan when pool full (infrequent)
- Health check: O(n) per call (`health_check_interval` defaults to 10 seconds, but nothing schedules it)

### Zero-Copy Optimizations

1. **Frame batching**: Reduce syscalls via FrameBatch (default 64 frames)
2. **Varint encoding**: Direct buffer manipulation, no allocations
3. **Bytes usage**: Reference-counted buffers, no copying
4. **Memory pool**: Buffer reuse for frequent allocations

## Testing Strategy

### Error Handling Tests

Error-path tests follow this shape (illustrative; these two functions are not in the tree):

```rust
#[test]
fn test_connection_failure_context() {
    let err = transport::connection_failed("[::1]:9292", "timeout");
    assert!(err.to_string().contains("[::1]:9292"));
    assert!(err.to_string().contains("timeout"));
}

#[test]
fn test_protocol_validation_errors() {
    let validator = PosTokenValidator::new(Duration::from_secs(300));
    let mut token = create_test_token();
    token.expires_at = SystemTime::now() - Duration::from_secs(60);

    let result = validator.validate_token(&token).unwrap();
    assert!(!result.is_valid);
    assert!(result.errors.iter().any(|e| e.contains("expired")));
}
```

### Integration Tests

End-to-end validation of protocol flows (illustrative; this function is not in the tree):

```rust
#[tokio::test]
async fn test_token_validation_and_shard_reassembly() {
    let transport = create_test_transport().await;

    // Create token
    let token = extensions.tokenize_packet(data);

    // Validate token
    let result = handler.validate_token(&token).unwrap();
    assert!(result);

    // Create shards
    let shards = extensions.shard_packet(data, 10).unwrap();

    // Store all shards
    for shard in shards {
        handler.store_shard_for_reassembly(shard).unwrap();
    }

    // Verify reassembly completed (storage empty)
    assert_eq!(handler.shard_storage.read().len(), 0);
}
```

## Best Practices

### Error Construction

**DO**:
```rust
// Use builder pattern for complex errors
TransportErrorBuilder::new()
    .remote(endpoint.to_string())
    .stream_id(stream.id())
    .operation("write")
    .stream_error("buffer overflow")?;

// Use convenience functions for simple errors
transport::connection_failed("[::1]:9292", "timeout")?;
```

**DON'T**:
```rust
// Avoid panic in production code
let result = operation().unwrap(); // Only in tests!

// Avoid generic errors without context
Err(anyhow!("connection failed"))  // Missing context
```

### Protocol Extension

When adding new frame types:

1. Define frame type constant in `protocol::frame_types`
2. Create frame struct in `protocol::frames`
3. Implement encode/decode with proper error handling
4. Add handler in `StoqProtocolHandler::process_frame`
5. Add tests for encode/decode round-trip

### Connection Management

When working with connections:

1. Always check connection health before use
2. Return connections with `return_to_pool` if reuse is wanted (nothing does today)
3. Handle connection closure gracefully (cleanup state)
4. Log connection lifecycle events for debugging
5. Update metrics on connection events

## Future Improvements

1. **Error Recovery**: Implement automatic retry policies per error type
2. **Metrics Integration**: Add OpenTelemetry spans for error tracking
3. **Rate Limiting**: Add backpressure for repeated errors
4. **Circuit Breaker**: Fail fast when endpoint consistently fails
5. **Error Aggregation**: Group related errors for better debugging

## References

- QUIC RFC 9000: https://www.rfc-editor.org/rfc/rfc9000.html
- FALCON Specification: https://falcon-sign.info/
- STOQ Protocol Design: `CLAUDE.md` at the repository root
- Proof of State Architecture: `lib/src/proof.rs`

---

**Document Version**: 1.0
**Last Updated**: 2026-12-11
**Author**: Claude Code Agent 3
