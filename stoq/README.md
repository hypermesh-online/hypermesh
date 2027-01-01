# STOQ Protocol

QUIC-based transport protocol over IPv6 with optional XDP packet classification for the HyperMesh ecosystem.

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

STOQ is QUIC with HyperMesh extensions. The shipped path today is IPv6 QUIC with length-prefixed messages, two certificate modes, BLAKE3 content hashing, protocol-version negotiation and the bilateral handshake (in development). Proof of State token validation, receive-side token and shard processing, and matrix positioning are built in the crate but not called on a live connection, and there is no tensor-aware routing.

## Architecture

**STOQ provides MECHANISMS. HyperMesh provides POLICIES.** The optional eBPF layer attaches XDP and classifies packets in the kernel; no STOQ validation runs there yet.

### Intelligence Layer
- **PoS Token Validation**: Two-stage fast/full validation is constructed at startup, but the connection gate is never called, so `PosValidationState` stays Pending and no connection is validated
- **Asset Hash Verification**: Packet tokens carry a BLAKE3 hash; the receive-side check (`process_frame`) has no caller
- **Matrix Shard Addressing**: Matrix position types (x,y,z) come from hypermesh_lib; no routing decision uses them
- **Privacy Enforcement**: On the live path, PrivacyMode selects the certificate mode, and the node binary turns FALCON crypto off for Anonymous; the mode-aware PoS and multi-path policies are not called
- **Tensor-Aware Routing**: None. STOQ connects directly to the dialed address

### Transport
- **Protocol**: QUIC over IPv6 (quinn-based); extension frames are sent as QUIC datagrams, and nothing consumes them on receive
- **Crypto**: TLS 1.3 with X25519MLKEM768 as the only key exchange (`src/transport/pq_tls.rs`, aws-lc-rs); FALCON-1024 signatures bind node identity to the TLS session in the bilateral handshake ([docs/PQKD.md](../docs/PQKD.md))
- **Adaptive Tiers**: EWMA bandwidth estimation, MTU discovery and loss-based adjustment are built and tested; no shipped caller starts the adaptation loop, and an adaptation changes only stream-concurrency limits
- **Multi-Path QUIC**: A path registry with scope/privacy/federation policy checks and four schedulers; it holds no QUIC connection, and `create_multipath_connection` has no caller
- **Reflector Pool**: Heartbeat/health tracking and a sync protocol are built, but no crate outside stoq uses them; the sync half duplicates blockchain sync and is not wired
- **Kernel gate (Steps 03-04)**: `hypermesh-ebpf/programs/hypermesh_xdp.c` default-denies IPv6/UDP 9292 unless a binding claim matches a binding admitted through `hypermesh_ebpf::BindingGate`; claimless packets spend a bootstrap budget that defaults to 0. Nothing in stoq or blockmatrix calls `BindingGate` and STOQ sends no claim, so in the guest runs the gate drops the STOQ handshake (both guest qualifications FAILED, `../PLAN.md` §FAILED qualifications); by code reading, not run on a host, a node that loads the object on a non-loopback bind would do the same (`PLAN.md` §Next step). The gate validates a binding; it is not authentication, and IPv4 is not gated.
- **eBPF Acceleration**: `StoqEbpfTransport` attaches XDP and opens an AF_XDP socket at startup, but the path is not usable: with a kernel-backed socket, `send` writes a raw frame without Ethernet, IPv6 or UDP headers instead of using QUIC, and nothing registers the socket in the XDP program's `xsk_map` (`../hypermesh-ebpf/programs/hypermesh_xdp.c:219`), so receive gets no frame. `enable_kernel_acceleration = false` skips it. The recorded guest run measured XDP packet counters only (`../PLAN.md:128-132`), and that echo is not reproduced in this tree: both guest qualifications with STOQ FAILED at the handshake (`../PLAN.md` §FAILED qualifications)

### Certificate Management (Two Modes)
- **Anonymous**: One ephemeral self-signed certificate per transport endpoint (the strategy mints a new one on every `get_certificate` call); no CA, no CT
- **Authenticated**: Requested from a TrustChain CA endpoint (P2P: `local://trustchain`, Federated: `quic://{gateway_url}`, Public: `quic://trust.hypermesh.online`). With `local://trustchain`, which the node binary uses for Private and Public, the node signs its own certificate (`request_certificate` in `src/transport/certificates/trustchain_client.rs`)

### Privacy Model

PrivacyMode is a struct with 3 presets -- transport layer is independent from blockchain state replication:

| PrivacyMode | Tracking | Routing | Use Case |
|-------------|----------|---------|----------|
| **Anonymous** | Untracked | Direct to the dialed peer | Maximum privacy |
| **Private** | Tracked | Direct to the dialed peer | Bounded groups |
| **Public** | Tracked | Direct to the dialed peer | Open participation |

No mode routes through the matrix or hides IP addresses. The modes differ in certificates: Anonymous uses ephemeral certificates, and the node binary self-signs through `local://trustchain` for Private and Public.

**Privacy Flexibility**: Any PrivacyMode can carry any BlockchainScope (Device or Network). Examples:
- Device chain + Anonymous transport = local chain, ephemeral transport certificates
- Network chain + Anonymous transport = synced chain over ephemeral certificates
- Network chain + Public transport = synced chain, stable node identity

Network sync between installations is in development (`../blockmatrix/crate-status.toml`).

## Quick Start

```bash
cargo build -p stoq --release
cargo test -p stoq
```

In the workspace run recorded at `15f1dabc` (`../PLAN.md` §Recorded test run), 17 stoq tests fail; six of them are in `tests/pos_integration_test.rs` and still fail when run alone. The `ebpf_integration.rs` `EADDRINUSE` cases fixed on `pdl/core-integration` are in this tree and are not among the 17.

## Protocol Extensions
- **PoS Tokenization**: Packet tokens carry a BLAKE3 hash and are sent as QUIC datagrams; `process_frame`, which would decode and check them, has no caller
- **Matrix Sharding**: Fragmentation into shards with length-prefixed serialization; reassembly sits in `process_frame`, which has no caller, so a paired `receive` returns an extension datagram before the payload
- **Tensor Routing**: Not implemented; `HopInfo` records are appended to packets only by a unit test (`src/extensions.rs:93,454`)
- **NGauge METRICS Frame**: Custom frame type (0xfe000007) for streaming MetricsFrame payloads, behind the stoq `ngauge` feature, which no workspace crate enables

## Recent Changes
- **Local FALCON-1024 PoS verification**: PoS validator verifies FALCON-1024 signatures locally (no TrustChain client needed); the connection gate that would call it is never invoked
- **Bilateral handshake** (protocol 2.0.0, 2026-12-27): each signature covers the peer's nonce, the proof, the signer's role and a value exported from this TLS session, so a relayed handshake is refused; 1.x peers are refused. Run between daemons on one host by `../tests/e2e/run.sh`; no public-host run is recorded
- **Since 2026-08-10**: kernel-acceleration switch and `accept_next` (53f64c0a), attach-before-socket ordering (75bf5949), UTF-8-safe identity diagnostics (e767abad), guest loopback attribution fixture (2cca6bac), network-scoped DNS resolution that fails closed when unbound (52d037f3)

## Security
- TLS 1.3 with QUIC integration; X25519MLKEM768 only, no classical fallback
- No certificate-based peer authentication: client TLS accepts any server certificate except under the Public strategy, servers request no client certificate, and peer identity comes from the bilateral handshake
- FALCON-1024 digital signatures (256-bit equivalent quantum resistance) for node identity in the bilateral handshake; X.509 certificates are not FALCON-signed (planned)
- 0-RTT is never enabled: `enable_0rtt` defaults to false and no code reads it (`src/transport/config.rs:210`)
- eBPF validation hooks (CertificateValidator + PacketValidator) are registered with the hypermesh-ebpf orchestrator when kernel acceleration starts, but no code path invokes them
- BLAKE3 packet and content hashing; receive-side verification (`process_frame`) has no caller

## License

Business Source License 1.1
