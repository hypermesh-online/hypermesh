# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

Compiled from the commit history after `v0.1.0-alpha` up to `02c7e53b` (2026-12-18). `main`
held the entries up to 2026-07-29. An entry records a change, not a verified capability: the
current state of each feature is in the `crate-status.toml` files and PLAN.md.

### Added

- Real FALCON-1024 signed state proofs and a bilateral Proof of State handshake over QUIC;
  network sync between nodes (shared `network_id`, block propagation, cross-genesis sync);
  PoS-gated peer access; shard distribution to peers (March)
- FALCON-1024 identity registered as a genesis asset, key-rotation entries, DNS propagation
  through the chain, CA enrollment after the handshake (March)
- X25519MLKEM768 QUIC tunnel configuration through aws-lc-rs (March); not in effect: every
  `StoqTransport` constructor installs the rustls `ring` provider
- `hypermesh ping`, WAN transport support, torrent-model block propagation (March)
- Streaming-first asset pipeline: segments, Zstd, per-segment encryption, async streaming I/O;
  privacy-scoped deduplication (March)
- P2P file sharing (share invites, key wrapping, inbox, CLI), private messaging, the unified
  `asset.register` IPC method and Catalog type publishing (March)
- Threshold CA (Shamir secret sharing), distributed CA key shares with CRL/OCSP propagation,
  identity key rotation, browser namespace and distributed DNS (March)
- NGauge intelligence-loop wiring and a 10 to 50 node simulation harness (March)
- IPC handlers for Caesar, NGauge, TrustChain and STOQ; UI modules wired to the daemon (March, May)
- CA federation with OCSP and CRL, cross-network transfer protocol and chain-scan recovery,
  reserved domains, matrix hardening with a 20-node harness, release feed and update IPC,
  light node mode with FALCON-signed capability tokens, capability middleware and
  `RemoteDashboardProxy` (May)
- Five language SDKs (TypeScript, Python, Go, C#, C++), cross-platform release workflow,
  `install.sh`, `install.ps1` and `docs/RELEASING.md` (May)
- Tauri 2 desktop shell and React Native + Expo mobile shell (May)
- `base` substrate crate: link and carrier management, `DefaultSubstrate` (June)
- Stable C ABI in `hypermesh-ffi` (July)
- Device-authentication invariant, transmission-payload retrieval, configurable gateway modes,
  eBPF kernel gate, NGauge reconciler, dual-CA split, in-process publish and proof-verification
  seam (July)
- Mirror and sharding correction: Reed-Solomon sharding moved into NGauge, two-layer mirror
  retrieval, `share.send` wire delivery, on-chain shard registration at publish and
  interest-scoped registration on fetch (July)
- FALCON-signed authorization envelope on every block entry (July)
- Proof of State consolidated into `hypermesh-lib`; magnitude guard
  `scripts/check-no-pos-magnitude.sh` (July)
- Durable block persistence, deterministic genesis, `AssetChainIndex`, authenticated per-asset
  lineage, mirror attestations, asset-chain accept path (July)
- Node ≡ asset ≡ index foundation and `PlacementLease` with placement locality from QUIC
  round-trip time (July)
- `VISION.md`, the architecture of record (July)
- `storage_pointer` and `registration` bound into the block hash and FALCON envelope;
  canonical bincode `proof_hash` (`8f4e5125`)
- CRL request and response handlers (`652de40b`); gateway library and binary split, Caesar
  lock validation, NGauge API (`f3f6faaf`)
- Catalog reads and writes versions on the asset chain; NGauge decision seam with BlockMatrix
  as executor; handoff live in the daemon (`4762f110`, `c5d54c08`, `a5bf105f`, `5ac8ff5b`,
  `c25c6c89`)
- Twelve typed Catalog system payload contracts (`27bd37a4`, `8cdc1633`)
- Guarded private offline installation of a local artifact (`01017579`)
- Demonstration gate for guest STOQ traffic with XDP packet attribution (`2cca6bac`), bounded
  XDP diagnostics (`75bf5949`), demonstration write-up (`012e30bd`)
- Kernel XDP binding gate on IPv6/UDP 9292: a claim passes only in conjugate equilibrium with
  the bound state for its session, commitment, direction and epoch; claimless packets spend a
  zero bootstrap budget; qualified in a guest kernel only (`7cfe6679` to `193075cc`)
- Rust binding admission lifecycle with verified attachment and kernel-checked deadlines
  (`19043f3c` to `15f1dabc`); nothing in stoq or blockmatrix calls it
- Shared contracts in hypermesh-lib: logical asset identity, network genesis, proof exchange,
  exact authorization, bilateral context (`dd333af6`, `8d63914d`, `bd2657f7`)
- S2.2 contextual-authorization slices: shared context seam, scoped authority and owner-signed
  grants, bounded replay table, fail-closed verifier key (`947d9882`, `4e9d0d3b`, `93a8b53a`,
  `7f504cb3`, `d316f73d`, `b3a1e0cf`, `6c52870d`); constructed only by tests
- Disposable KVM guest harnesses for STOQ/XDP and Aya admission qualification (`c72ac44c`,
  `bc99c481`, `bfec380a`, `d2ccb7d5`)

### Changed

- Proof of State is authorization, never a magnitude: stake amounts, proof-of-work difficulty
  and capacity admission gates removed across the workspace (July)
- Engauge renamed NGauge (`025ac246`)
- The "worlds" reification removed; network-scoped placement kept (`349b7f0f`)
- Network identity retyped from `String` to `NetworkId`; index re-keyed per network
  (`9597e2bb`, `b9c84c45`)
- Status files reconciled against the full-system audit (`6bb85def`)
- GNU targets build for a portable default CPU (`88dd3454`)
- rustfmt applied to the workspace and the generated C header synchronized (`7fd2d4b7`)
- Dependency separation: redis removed, caesar decoupled from the default blockmatrix, catalog
  and root graphs (opt-in feature `caesar`), TLS declarations isolated (`4dfb9227`, `744a4f4e`,
  `494666a8`)
- All 17 crate-status.toml files reconciled with branch code; a feature counts as working only
  where the tests it names passed (`04818bc7` to `a32f9db9`, `73e860ee`, `4452aeab`, `d44e889c`)
- The Caesar staking handler returns zeros and an empty lock-period list instead of fixed APY
  figures (`63e74bf8`)
- BlockMatrix comments, one CLI help line and the multi-node example's log text describe
  per-asset chains and node indices (`982e96d7`); gateway DoH and adversarial-simulation
  comments corrected (`f20a2b1c`)
- Agent state and session worktree directories ignored (`c1f6be99`)
- Status records: the status generator and the hypermesh-ebpf auxiliary C programs recorded,
  the caesar staking item moved from planned to in development, three texts corrected
  (`7bd1e04d`); code metrics regenerated (`02c7e53b`)

### Removed

- HTTP listener in the node; IPC handlers bridge to the STOQ API (March)
- Mock UI API client and 80 unused UI files (March)
- Redundant Kyber-AES tunnel over STOQ (May)
- `retrieval/` module and the unmounted isolation and taxonomy modules (`5b454b60`, `11444640`)
- Stale Caesar artifacts: `caesar/src/gate.ts`, `caesar/src/solana` and three JSON files under
  `caesar/sqlite::memory:` (`2d0fa211`)

### Fixed

- Chain integrity violation on restart caused by a second genesis (April)
- XDP section name and BTF emission for the aya loader (July)
- UTF-8 identity mismatch diagnostics (`e767abad`)
- Syscall-exit tracepoint context in eBPF (`49d48cf7`)
- Verified shards retained for active mirror claims (`3490c597`)
- Loopback acceleration isolated; accept loop stops on shutdown (`53f64c0a`)
- Peer sessions isolated; demand authorized before commit (`da451595`)
- STOQ DNS resolution bound to an immutable network context (`52d037f3`)
- NGauge keeps canonical indexed provider identities (`b04b391e`)
- Guard scripts fail closed on scan errors (`93d4c607`)
- QUIC examples use pinned TLS and IPv6 loopback (`7ca926c3`)
- Kernel fallback boundaries enforced (`75bf5949`)
- stoq eBPF integration tests no longer collide on port 9292 (`47698752`); 23 strict Clippy
  errors in hypermesh-ebpf (`888d0503`); quality-gates report with a read-only token
  (`4769bee5`); strict XDP attach and detach isolation (`53260cad`, `b7d10800`)

### Security

- Bilateral Proof of State verification enforced on peer connections (March)
- Handshake proof signer bound to the peer identity; `localhost-testing` removed from release
  builds (July)

### Known open

- Both STOQ guest qualifications under the 9292 gate FAILED because STOQ sends no binding claim
  (PLAN.md)

## [0.1.0-alpha] - 2026-02-25

### Added

- Block-MATRIX node with dual-scope blockchain (Device local-only, Network synchronized)
- STOQ QUIC transport with eBPF integration and adaptive bandwidth tiers (176 tests)
- TrustChain FALCON-1024 certificate authority with binary authentication (95% complete)
- Caesar EVP gold-gram protocol with conservation invariant and PID governor (220 tests)
- Catalog asset package registry with DHT distribution and STOQ API (264 tests)
- Gateway HTTP/3 + STOQ dual-listener with 4 roles: bootstrap, inbound proxy, outbound proxy, inter-network (155 tests)
- ngauge analytics with streaming metrics, differential privacy, and resource marketplace (130 tests)
- caesar-sdk with IngressAdapter and EgressAdapter traits for external integration
- hypermesh-ebpf XDP packet processing with AF_XDP zero-copy I/O and policy sync
- IPv6 asset addressing with AssetAddress and TransferEngine
- Privacy model: PrivacyMode (Anonymous/Private/Public) independent from BlockchainScope (Device/Network)
- Quantum-resistant cryptography throughout: FALCON-1024 signing, Kyber-1024 encryption, BLAKE3 hashing
- Proof of State four-proof authentication: PoSpace, PoStake, PoWork, PoTime
- Asset pipeline: Compress (Brotli), Encrypt (Kyber-1024), Shard (Reed-Solomon 10+4), Distribute (tensor)
- Remote proxy/NAT system with IPv6-like addressing for resource access
- Tensor-based routing and resource allocation using Block-MATRIX topology
- Instruction-based retrieval (send maps, not files)
- hypermesh-lib shared types crate as single source of truth for all workspace members

[Unreleased]: https://github.com/hypermesh-online/hypermesh/compare/v0.1.0-alpha...HEAD
[0.1.0-alpha]: https://github.com/hypermesh-online/hypermesh/releases/tag/v0.1.0-alpha
