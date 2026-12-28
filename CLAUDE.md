# Web3 Ecosystem - Development Project Context

## Hard Protocol Requirements

**Canonical source**: `HYPERMESH.md` Section 3 (Protocol Requirements), R1-R16, in the separate `papers` repository (checked out beside this one at `../papers/`; `core/papers/` holds only `CAES-NGauge.md`).

**RULE**: Whenever the user says "this is a hard requirement" (or equivalent), check if it's already in `../papers/HYPERMESH.md` Section 3. If not, add it as the next R-number. Keep requirements concrete and testable. Update this section's summary when requirements change.

**Current requirements (R1-R16)**:
- **R1** Sovereign genesis with asset instantiation — hardware assessed (not self-reported) as IPv6-addressed assets with Proof of State
- **R2** Four-proof authentication — PoSpace/PoStake/PoWork/PoTime on every state claim, binary authentic/not
- **R3** Pipeline ordering — Compress→Encrypt→Shard→Distribute, whole-blob encryption before sharding
- **R4** Content-addressed dedup — privacy-scoped reference tracking (full in Device/Private, none in Anonymous), tamper detection via BLAKE3 hash
- **R5** Erasure-coded redundancy — k-of-n reconstruction (default 10-of-14 Reed-Solomon)
- **R6** Instruction-based retrieval — shard maps under 1KB, receiver reconstructs
- **R7** Post-quantum storage encryption — Kyber-1024 KEM for data at rest, non-negotiable
- **R8** Cipher suite policy — standard suite mandatory on Public, configurable on Private/Anonymous by agreement, standard is default for all
- **R9** Privacy-scope independence — PrivacyMode and BlockchainScope are independent dimensions, no combo prohibited
- **R10** Universal asset model with transmission — all resources are IPv6-addressed assets; Transmission is first-class for mesh relay; genesis block instantiates initial assets from hardware assessment
- **R11** Bilateral verification — no global consensus/quorum/leader, cost scales with transaction volume not mesh size
- **R12** Shard commitment with swarm scaling — `BLAKE3(sorted placements)` per block; consumers become providers; O(log N) per-node load for N consumers
- **R13** Minimum device spec — 1 Mb/s network, 50GB storage, 4GB RAM, 2-core 1GHz; streaming reconstruction mandatory
- **R14** Adaptive shard sizing — RS parameters scale with asset size, NO post-creation shard splitting (breaks content-addressing hashes), QUIC handles wire chunking, copy-then-redirect migration
- **R15** (withdrawn — wrong addressing model; see ARCHITECTURE correction). HyperMesh addresses assets by content (`lib::AssetAddress`: BLAKE3 + matrix coordinate); nodes are traceable through their assets and identity is the signed StateProof — not a hash-of-pubkey IPv6.
- **R16** Link-sovereign interface management — enumerate own interfaces + monitor carrier without a hardcoded list; on link change re-select interface, re-assign address, signal connection migration; graceful tier degradation (netlink→sysfs→fallback)

---

## 🎯 **Current Status: Alpha — Single-Node Services, Network Paths Unverified**

**Development Status**: ⚡ **ALPHA** - Services run individually. Network sync between installations was recorded working earlier in 2026 and has not been reproduced since; on one host, separate daemons connect, store, fetch, share, message, learn of each other's assets, exchange keys, publish types, write and fetch typed assets, join through a gateway and survive a restart (`tests/e2e/run.sh`, 2026-12-27); nothing deployed and nothing between two machines is recorded. The 2026-11-20 single-guest STOQ/QUIC echo is not reproduced here: both STOQ guest qualifications FAILED because the Step 03 kernel gate drops STOQ's claimless handshake. The local 36,000-byte reconstruction from 4 data + 2 parity shards is an earlier record, also not reproduced here
**Repository Status**: ✅ **MONOREPO** - 14 crates in the core workspace plus `ui/`, `desktop/` and `mobile/`; the public alpha at trust.hypermesh.online is unverified since 2026-11-09 (health probes timed out, GCP project and instance binding not established)
**Implementation Status**: ⚡ Per-crate feature status lives in each `crate-status.toml` and is generated into `scripts/output/status.ts` (see "Crate Status Tracking" below). PoS signing is real (FALCON-1024 WireSignedProof); contextual authorization, two-installation asset transfer and public alpha are open gates. CI is not shown green: the 012e30bd failures are fixed in code on this branch (47698752, 888d0503) but no CI run on it is recorded

---

## 📦 **Repository Architecture**

### **GitHub Organization**: [hypermesh-online](https://github.com/hypermesh-online)

Working / total tracked features per `crate-status.toml` (2026-12-28; 94 working entries marked [integrated] come from the beta gate `tests/e2e/run.sh`, the rest are component level; regenerate with `./scripts/sync-status.sh`):

| Component | Repository | Status | Critical Gap |
|-----------|------------|--------|--------------|
| **BlockMatrix** | `/blockmatrix` | ⚡ **50% (113/227)** | Sync not run between two machines; cross-network transfers not end to end |
| **Caesar** | `/caesar` | ⚡ **18% (6/33)** | Payments and prices work between nodes with the sandbox or a program of the owner's; no ready-made provider for a bank or card processor; the earlier packet protocol is used by no node |
| **Caesar-SDK** | `/caesar-sdk` | ⚡ **67% (4/6)** | No real provider built or tried; the earlier ingress and egress traits are used by no node |
| **Catalog** | `/catalog` | ⚡ **21% (8/39)** | Types and packages live in every node; no private packages; the separate `catalog-server` has no registry attached |
| **NGauge** | `/ngauge` | ⚡ **30% (9/30)** | Nodes tell each other how busy they are; analytics and marketplace unreachable |
| **Gateway** | `/gateway` | ⚡ **28% (13/46)** | Lets nodes in and answers TrustChain lookups from the node beside it; nothing behind it authenticates a caller, so writes get 403; SNI, load balancing and federation not wired into the binary |
| **Hypermesh-eBPF** | `/hypermesh-ebpf` | ⚡ **3% (1/31)** | AF_XDP redirect never fires, not zero-copy; two disconnected orchestrators; optional at runtime; the Step 03/04 kernel binding gate and admission lifecycle (guest-qualified only) are called by nothing in stoq or blockmatrix |
| **Node** | `/node` | ⚡ **58% (7/12)** | Builds the `hypermesh` program; not run between two machines |
| **Lib** | `/lib` | ⚡ **41% (17/41)** | Several canonical types have no consumer outside lib |
| **STOQ** | `/stoq` | ⚡ **30% (16/53)** | PoS gate, extensions, adaptive tiers and multipath not called on a live path; sends no binding claim, so the 9292 gate drops its handshake (both guest qualifications FAILED) |
| **TrustChain** | `/trustchain` | ⚡ **26% (19/72)** | Certificates, log and names per asset work between nodes; X.509 is ECDSA; the older CA, federation, threshold signing and CRL/OCSP propagation are not called by the daemon |
| **HyperMesh SDK** | `/hypermesh-sdk` | ⚡ **85% (11/13)** | No event subscription; joining a domain is not offered, because the daemon does not check the invitation |
| **HyperMesh FFI** | `/hypermesh-ffi` | ⚡ **22% (7/32)** | No recorded test loads the library against a daemon (done by hand from Python, 2026-12-27 and 2026-12-28); `dashboard_deploy` lacks fields the daemon requires |
| **Base** | `/base` | ⚡ **25% (3/12)** | Address derivation called only by the substrate |
| **UI** | `/ui` | ⚠️ **0% (0/65)** | Behind the gateway only TrustChain lookups are answered; no UI screen was run against it |
| **Desktop / Mobile** | `/desktop`, `/mobile` | ⚠️ **0% (0/25) / 0% (0/31)** | Shells exist; daemon status and session paths incomplete |

### Critical Architectural Note: Block-MATRIX Topology
All components operate within a Block-MATRIX network where each node is a cell in a geospatial matrix (x,y,z coordinates). This enables:
- **Tensor Operations**: Mathematical matrix operations for routing and resource allocation
- **Dual-Scope Blockchain**: Device (local) and Network (synced) blockchain scopes
- **Matrix-Aware Coordination**: Intelligent shard distribution based on topology
- **Network Independence**: Local blockchain runs regardless of network connectivity

**CURRENT STATE**: Per-asset chains (`AssetLineage`) with local node indices (`AssetChainIndex`, `ReceivedAssetStore`). Each node presents its assets' chains to its connected peers by default (`blockmatrix/src/network/asset_presenter.rs`); whole blocks are not exchanged. Proven between daemons on one host, not between two machines. Shard placement uses measured QUIC round-trip time across connected peers, not tensor operations (`blockmatrix/src/network/placement.rs`; the PoS eligibility check currently admits every peer)
**TARGET STATE**: Device + Network blockchain scopes (see "Blockchain Architecture" section below)

### **Repository Sync Commands**
```bash
scripts/deploy/sync-repos.sh              # Sync all components
scripts/deploy/sync-repos.sh stoq         # Sync specific component
scripts/deploy/sync-repos.sh --dry-run    # Preview changes
scripts/deploy/deploy-all.sh              # One-command deployment
```

---

## 🔧 **Critical Gaps (Next Priority)**

### **1. Network Scope Blockchain Implementation**
- ⚡ Network scope sync — nodes present asset chains to connected peers every 2 s until acknowledged (`tests/e2e/run.sh` sync, absent; one host); a reflector passes on the chains it received; not run between two machines
- ⚡ Gateway architecture for Device-to-Network bridging (ScopeRouter and the federation bridge exist in `/gateway/` but the binary does not call them)
- ⚡ Cross-network asset transfers — infrastructure present (ScopeBridge, TAG_TRANSFER, Lock/Registration/Release block entries), Lock→Transfer→Unlock lifecycle not e2e integrated
- ⚡ The older block-sync code (SyncManager, ReflectorPool, SyncDispatcher, BlockPropagator) is still in the tree and carries no blocks; remove or park it

### **2. Integration and Testing**
- ⚡ Component integration tests needed (components work individually)
- ⚡ End-to-end workflow validation required
- ⚡ Multi-node testing under development
- ✅ Byzantine fault tolerance code implemented (needs verification)

### **3. Production Infrastructure**
- ⚡ CI configured (six workflows in `.github/workflows/`). At 012e30bd it was red: three `stoq/tests/ebpf_integration.rs` cases failed with EADDRINUSE, 23 hypermesh-ebpf Clippy errors, `blockmatrix/tests/extension_loading_test.rs` compiles against stale APIs. The port-collision fix (47698752) and the Clippy fix (888d0503) are merged on this branch; `extension_loading_test.rs` is unchanged and is still compiled by the all-features Quality Gates job; no CI run on this branch is recorded, so CI is not shown green
- ⚡ Storage backends implemented, optimization needed
- ❌ Load balancing and auto-scaling not deployed
- ⚡ eBPF metrics collection built in hypermesh-ebpf and STOQ; nothing on a shipped path records into it

### **4. Performance Optimization**
- ⚡ STOQ transport optimization (adaptive tiers are built; no shipped caller starts the adaptation loop)
- ⚡ Multi-node Proof of State verification testing
- ⚡ Real-world stress testing and profiling
- ⚡ Production deployment hardening

---

## 📋 **Core Architecture (Technical Reference)**

### **Proof of State Four-Proof System (⚡ signing live; contextual authorization open)**
**Canonical types**: `/lib/src/proof.rs` and `/lib/src/authz.rs` (S1: the one PoS type set)
**Generation and crypto**: `/trustchain/src/proof_of_state/` (`StateProofOps` extension trait)
**Orchestration**: `/blockmatrix/src/proof_of_state/` (BlockMatrix-specific state proof orchestration)
**Reference**: Original NKrypt patterns adapted for production

**CRITICAL**: Every asset requires ALL FOUR proofs (not split by type):
- **PoSpace (PoSp)**: WHERE - storage location and physical/network location
- **PoStake (PoSt)**: WHO - ownership and access rights (authorization, never a magnitude: no stake amount)
- **PoWork (PoWk)**: WHAT/HOW - computational resources and processing
- **PoTime (PoTm)**: WHEN - temporal ordering and timestamp validation

**Combined**: Unified "State Proof" answering WHERE/WHO/WHAT/WHEN for every block/asset

### **HyperMesh Asset System (⚡ partly live)**
**Location**: `/blockmatrix/src/assets/` (asset management library)
**Integration**: BlockMatrix (`/blockmatrix/`) orchestration layer

**Universal Requirements**:
- Everything in BlockMatrix is an Asset (containers, CPU, GPU, RAM, storage, services)
- ✅ Universal AssetId system with blockchain registration - IMPLEMENTED
- ⚡ AssetAdapter trait and the five adapters - built and unit-tested; constructed only by tests (`AdapterRegistry::new` has no daemon caller)
- ⚡ Remote proxy addressing (NAT-like for memory) - built and unit-tested; nothing outside `assets/` uses `assets::proxy`

**Asset Adapter Pattern** (⚡ built; not on the daemon path):
```rust
// CPU Asset Adapter - PoWk validation, time-based scheduling
pub struct CpuAssetAdapter;

// GPU Asset Adapter - FALCON-1024 quantum security, NAT-like GPU memory
pub struct GpuAssetAdapter;

// Memory Asset Adapter - NAT-like memory addressing with proxy translation
pub struct MemoryAssetAdapter;

// Storage Asset Adapter - Sharding, encryption, PoSp storage commitment
pub struct StorageAssetAdapter;

// Container Adapter - Resource isolation and orchestration
pub struct ContainerAssetAdapter;
```

**Asset allocation on the Block-MATRIX (design target):**
- CPU/GPU/Memory allocation calculated using matrix position and neighbor capabilities
- Tensor-based routing for optimal resource placement
- Geospatial awareness in allocation decisions
- Today, shard placement uses measured QUIC round-trip time across connected peers (`blockmatrix/src/network/placement.rs`); the PoS eligibility check currently admits every peer, `blockmatrix/src/distribution/pos_validator.rs:266`; no allocation path uses tensor operations or geospatial data

### **Privacy-Aware Resource Allocation (⚡ built; not on the daemon path)**
**Location**: `/blockmatrix/src/assets/privacy/` (`PrivacyManager` is never constructed outside tests; what is live is the hypermesh-lib `PrivacyMode` chosen at connect, which selects the transport and gates pipeline encryption)

**Privacy Allocation Types** (Protocol/Asset/Network levels):
- **Anonymous**: No identity tracking, privacy-first sharing
- **Private**: Internal network only, no external access
- **Federated**: Trusted network groups with selective sharing
- **Public**: Cross-network accessible, full discovery with Proof of State validation

**Privacy Levels**:
- `Private`: No public access
- `PrivateNetwork`: Specific networks/groups
- `P2P`: Trusted peer sharing
- `PublicNetwork`: Specific public networks  
- `FullPublic`: Maximum CAESAR rewards, full HyperMesh node

**User Controls** (All Mandatory):
- Resource allocation percentages (0-100% per resource type)
- Concurrent usage limits, rewards configuration, duration limits
- State proof requirements (which proofs: PoSp/PoSt/PoWk/PoTm)
- Remote proxy settings (NAT-like addressing preferences)

### **Remote Proxy/NAT System (⚡ built; not on the daemon path)**
**Location**: `/blockmatrix/src/assets/proxy/` (NAT translation and routing)

**Implementation Status** (all built and unit-tested; nothing outside `blockmatrix/src/assets/` uses `assets::proxy`):
- ⚡ **NAT-like addressing for memory/resources**
- ⚡ Global proxy addresses (IPv6-like addressing for BlockMatrix ecosystem)
- ⚡ Routes between scopes through a gateway node
- Proxy selection, trust integration, sharded access and forwarding were archived 2026-12-27 (branch `archive/unused-2026-12`)

**Key Files**:
- `/blockmatrix/src/assets/adapters/memory/` - NAT-like memory addressing (`mod.rs`, `types.rs`)
- `/blockmatrix/src/assets/proxy/nat_translation/` - Address translation logic (`translation.rs`, `types.rs`)
- `/blockmatrix/src/assets/proxy/scope_routing.rs` - Routes between scopes through a gateway node

## Blockchain Architecture

### Dual-Scope Blockchain Architecture (TARGET ARCHITECTURE)

**BlockchainScope is binary**: Device (local) | Network (synced). PrivacyMode (Anonymous/Private/Public) handles all participation semantics independently at the transport layer.

#### Current Implementation Status (per-crate counts in the component table above)
**What EXISTS today**:
- ✅ Single blockchain per node (Device scope)
- ✅ Multi-network participation (Anonymous/Private/Public networks via STOQ)
- ✅ Real Proof of State validation — WireSignedProof envelope with FALCON-1024 sign/verify
- ✅ Asset system with blockchain registration
- ⚡ Network scope sync — presented asset chains (default on); gossip has never sent anything; no shared genesis and no block exchange
- ⚡ Gateway crate — `GET /api/v1/bootstrap` (joining), TrustChain lookups answered by the node, onboarding page, `/health` and limits per caller work on one host; scope routing, federation, load balancing and SNI are library code the binary never calls
- ⚡ Cross-network asset transfers — infrastructure present (ScopeBridge, TAG_TRANSFER, Lock/Registration/Release block entries), Lock→Transfer→Unlock lifecycle not e2e integrated
- ✅ IPC daemon (JSON-RPC 2.0, Unix socket), DNS-as-asset, dashboard deploy/list/info as chain assets (nothing serves deployed bundles yet; the gateway serves only its built-in onboarding page)
- ⚡ Domain naming — domains are recorded as assets; no Network-scope chain is created or joined

**Key File Status**:
- `/blockmatrix/src/blockchain/` - Blockchain implementation; `present.rs` decides what a node shows its peers
- `/blockmatrix/src/proof_of_state/` - PoS validation with WireSignedProof (FALCON-1024)
- `/blockmatrix/src/network/` - Asset chain presentation, key requests, gossip, peer management
- `/blockmatrix/src/ipc/` - JSON-RPC 2.0 daemon, client, protocol, config, handlers
- `/blockmatrix/src/dns/` - Domain-as-network registration, BLAKE3-HMAC invitations

#### Two Blockchain Scope Types

1. **Device**: Single device, local-only blockchain. Always running from boot. No network required.
2. **Network**: Synchronized across participating nodes via reflector/swarm mode. Requires connectivity.

**Why only two**: PrivacyMode handles all participation semantics. A "Group" is a Private network with specific peers. An "Organization" is a bigger Private network. Sub-federation is nesting -- same protocol at every level. The blockchain either syncs with a network or it does not.

**Participation Model**:
- Node runs Device chain always (local, independent)
- Node optionally joins one or more Network chains (synced via reflector pooling)
- Each Network chain has independent Proof of State rules
- Gateway nodes bridge Device-to-Network and cross-network transfers
- PrivacyMode controls transport behavior independently of chain scope

**Per-Asset Distribution Policies**:
- Assets declare which chains they participate in (Device-only or Network-synced)
- PrivacyMode settings determine transport behavior and visibility
- Cross-network transfers require proof of state in both chains
- Matrix-topology-aware shard placement

#### Key Distinctions (Eliminate Confusion)

**PrivacyMode** (TRANSPORT layer via STOQ):
- Anonymous (open, untracked), Private (bounded, tracked), Public (open, tracked)
- Controls packet tracking and identity disclosure
- Independent of blockchain scope

**BlockchainScope** (STATE REPLICATION layer):
- Device (local-only), Network (synced across nodes)
- Controls whether chain state is replicated
- Independent of transport privacy

**Example Combinations**:
- Device chain + Anonymous transport = fully isolated, untraceable node
- Device chain + Private transport = local chain visible to bounded group
- Network chain + Anonymous transport = synced swarm, untraceable packets
- Network chain + Private transport = synced group with identity (family, company)
- Network chain + Public transport = open synced ledger, full transparency

#### Gateway Architecture (partly implemented — `/gateway/` crate; detail in `gateway/crate-status.toml`)

**trust.hypermesh.online as Network Gateway** (4 roles):
1. **Clearnet Bootstrap**: HTTP/3 at trust.hypermesh.online tells a node which network this is and which node to connect to
2. **Clearnet Inbound Proxy**: HTTP/3 access to HyperMesh dashboards (resource dashboard, ngauge panel)
3. **Outbound Proxy**: Bridge HyperMesh resources to non-HyperMesh clearnet endpoints
4. **Inter-Network Gateway**: Bridge between federated/private/public HyperMesh networks (STOQ-to-STOQ)

**Implementation** (the binary wires the first three; the rest are library code that `gateway/src/main.rs` never calls):
- HTTP/3 listener on port 8443; the gateway's own STOQ listener is disabled in the shipped config, which leaves port 8444 to `trustchain-http3`
- Path-based router with circuit breaker and retry; it serves the built-in onboarding page and `/health` and passes requests on to backends. Only requests that change nothing are passed on, the rest get 403: TrustChain's HTTP/3 server authenticates nobody. Of the backends only TrustChain speaks HTTP/3
- `GET /api/v1/bootstrap` (`hypermesh_lib::GatewayEntry`), read from the node beside it: `hypermesh --gateway host:port` checks the gateway's certificate and then connects only to the node named in the answer
- `StoqAuthMode` (HttpProxy default, FullStoqPos) with the FALCON-1024 PoS handshake on accept
- `[limits]` in `gateway.toml` (`gateway/src/limits.rs`, `server.rs`): requests, connections, sizes and time per caller and in all
- Not wired: cross-scope routing via ScopeRouter, federation bridge (Full/Conditional/Untrusted), load balancing, multi-domain SNI routing, privacy-mode-aware forwarding

**Gateway Nodes**:
- Bridge between Device and Network chains
- Validate cross-network transfers
- Maintain partial state from multiple Network chains
- Route based on matrix topology and network membership

#### Remote Access Model

**Blockchain State Replication**:
- Network scope: Nodes replicate shared blockchain state via reflector pooling
- Gateway caches recent blocks, routes queries to authoritative nodes
- Full replication for small networks, partial for large networks

**Resource Location vs Blockchain Access**:
- Blockchain access: Query gateway for block/transaction data
- Resource access: NAT traversal through proxy system (separate concern)
- Assets registered in blockchain, resources located via matrix topology

### Node Bootstrap Architecture (CURRENT + FUTURE)

#### Bootstrap Sequence (Resolves Chicken-and-Egg)

A circular dependency exists: STOQ connection → TLS cert → TrustChain CA → DNS → blockchain → STOQ connection. HyperMesh breaks this by separating encryption from authentication:

**Phase 0 — Bootstrap (IMPLEMENTED):**
- Node generates self-signed cert via local TrustChain (`NetworkType::P2P` → `local://trustchain`)
- QUIC/TLS provides encryption only (`AcceptAllVerifier` for non-Public strategies), keyed by X25519MLKEM768 and nothing else
- After QUIC connects, nodes exchange a flat JSON handshake whose FALCON-1024 signatures cover the TLS session (`docs/PQKD.md`)
- Bilateral PoS validation is the trust mechanism (not TLS certificates)
- **Key**: PoS IS authentication. TLS IS encryption. They are independent.

**Phase 1 — Connected (IMPLEMENTED):**
- Nodes that pass PoS handshake are trusted peers
- DNS records registered as blockchain assets on the node's own chain; a peer that may know of the asset is told its name when it asks
- Asset chains are presented to peers, shards distribute to matrix neighbors

**Phase 2 — Full PKI (FUTURE):**
- TrustChain-issued certs replace self-signed after PoS trust is established (each node already issues certificates for its own assets, `trustchain/src/ca/asset/`)
- Reflector/gateway nodes become distributed CAs
- DNS resolution via blockchain instead of local HashMap

#### Local Blockchain Lifecycle
**Current Behavior (Single Blockchain)**:
- Local BlockMatrix blockchain begins with genesis block on boot
- No network connectivity required for blockchain to exist
- Blockchain runs independently of network participation mode
- Node is fully functional for localhost operations from moment of creation

**Future Behavior (Device + Network)**:
- Device chain starts immediately on boot (as today)
- Network chains joined after connectivity is established
- Node queries gateway/reflector to discover and join Network chains
- Synchronizes blockchain state for each joined Network chain via reflector pooling

### Node-as-DNS-Provider First
**Critical Difference from Traditional Systems:**
- Each node is its OWN DNS provider BEFORE network registration
- No upstream dependency (no 8.8.8.8 needed for local operations)
- Node bootstraps independently, THEN chooses to register with network
- For PUBLIC network: `trust.hypermesh.online` serves as global gateway

### DNS-as-Asset with Blockchain Registration
DNS registration is NOT a simple service - it's an ASSET requiring full Proof of State:
- **PoSpace (WHERE)**: Node's position in matrix + storage commitment
- **PoStake (WHO)**: Ownership, economic stake in the name
- **PoWork (WHAT)**: Computational proof of registration work
- **PoTime (WHEN)**: Temporal ordering, prevents replay attacks

DNS names are blockchain assets earning CAESAR rewards.

### **Domain/Namespace Goals**
**Target Resolution**:
- `http3://hypermesh` → HyperMesh global dashboard
- `http3://caesar` → Caesar wallet/exchange
- `http3://trust` → TrustChain management  
- `http3://assets` → HyperMesh asset management

**Domain-as-Network (partly implemented)**: Domain registration records the domain as a blockchain asset with a derived `network_id`, but creates and joins no Network-scope chain (`blockmatrix/src/ipc/handlers/domain.rs:58`), and `domain.join` ignores its invitation. Hierarchical DNS resolution (walks parent chains) and BLAKE3-HMAC invitation tokens are built and unit-tested but not on the daemon path.

### **Catalog: Types, and an Asset Package Manager with Execution Delegation (⚡ types live in the node)**
Every node carries a Catalog on its own chain (`node/src/types.rs`): it writes twelve system types before the hardware is registered, publishes the user's types and packages to connected peers and holds written values to their JSON Schema. What is not marked ✅ below is not live, and the separate `catalog-server` runs with no registry attached; detail in `catalog/crate-status.toml`.
**Catalog Architecture**:
- ✅ **Packages**: folders of files published under a node's name, in versions; installed with what they need and a lock file (`catalog/src/package/`, `tests/e2e/run.sh` package; one host)
- ⚡ **Execution Delegation Framework**: Delegates execution to HyperMesh infrastructure (no local VM) — design; the Asset Adapters it relies on are constructed only by tests
- ⚡ **Asset SDK**: Plugin development and asset creation tools — built, no shipped caller
- ✅ **Payload Validation**: JSON Schema 2020-12, on every typed write (`catalog/src/registry/`)
- ❌ **Syntax Validation**: the scripting module was removed (`0e327efd`)
- ⚡ **HyperMesh Integration**: Resource allocation through Asset Adapters — not on a live path
- ⚡ **State Proof Validation**: Integration in progress
- ❌ **Network Address**: catalog.hypermesh.online — not deployed

**Execution Model**:
- Catalog packages assets with metadata and resource requirements
- Asset execution happens on remote HyperMesh nodes (not locally)
- Resources allocated through BlockMatrix Asset Adapters (CPU/GPU/Memory/Storage)
- TrustChain certificate-based security for network operations

## STOQ: Intelligent Protocol, Not Just Transport

**STOQ is NOT just QUIC wrapper** - it is designed for protocol-level intelligence. Today the bilateral PoS handshake and the per-mode certificate strategy are live; the rest is built but not called on the receive path (`stoq/crate-status.toml`):
- **PoS Token Validation**: Validates Proof of State at protocol layer (not application) — the connection gate is constructed but never called
- **Asset Hash Validation**: Verifies content integrity at protocol layer — `process_frame` has no caller
- **Shard Addressing**: Provides matrix positions for shard placement — not used in routing decisions
- **Privacy Tier Enforcement**: Different behavior for Anonymous vs Public connections — live as the certificate strategy (ephemeral self-signed for Anonymous); client TLS accepts any certificate except under the Public strategy
- **Protocol-Level Routing**: Smart routing decisions based on matrix topology — not implemented on a live path

## Network Scope Implementation Roadmap

### Phase 1: Network Sync (MVP Target)
**Goal**: Enable nodes to join and synchronize a shared Network chain
- Implement Network scope with reflector/swarm sync
- Reflector pooling for chain state propagation
- Use case: User's devices sharing resources via Private network
- Use case: Friends/family group via Private network with specific peers

**Files** (both exist; no `blockmatrix/src/blockchain_scope.rs` was created):
- `/lib/src/types.rs` - `BlockchainScope` (Device | Network), the canonical scope type
- `/blockmatrix/src/gateway/scope_bridge.rs` - Device-to-Network bridging

### Phase 2: Cross-Network Operations
**Goal**: Enable transfers and interactions across Network chains
- Cross-network asset transfers with dual proof of state
- NAT traversal for behind-firewall devices
- TrustChain certificate-based cross-network trust
- CAESAR reward distribution for public Network participation

### Phase 3: Nested Networks
**Goal**: Sub-federation support via nested Private networks
- Nested Network chains (same protocol at every level)
- Hierarchical routing between nested networks
- Gateway nodes bridge parent/child networks
- Use case: Department networks within organization network

## Four Privacy Tiers (Network-Level Behavior)

| Tier | Validation | Signing | Tracking | Rewards |
|------|-----------|---------|----------|---------|
| **Anonymous** | None | No | No | None |
| **Private P2P** | Peer-only | Optional | Minimal | Low |
| **Federated** | Network-level | Yes | Network-only | Medium |
| **Public** | Full PoS | Yes | Full transparency | Maximum |

## Privacy Flexibility Matrix (CRITICAL UNDERSTANDING)

**Network layer (transport) is COMPLETELY INDEPENDENT from blockchain layer (state replication):**

**Transport Layer** (STOQ PrivacyMode):
- Anonymous (open, untracked), Private (bounded, tracked), Public (open, tracked)
- Controls packet tracking and communication privacy

**State Replication Layer** (BlockchainScope):
- Device (local-only), Network (synced)
- Controls whether chain state is replicated across nodes

**Example Combinations**:
- **Device chain + Anonymous transport** = Fully isolated, untraceable node
- **Device chain + Private transport** = Local chain visible to bounded group
- **Network chain + Anonymous transport** = Synced swarm, untraceable packets
- **Network chain + Private transport** = Synced group with identity (family, company)
- **Network chain + Public transport** = Open synced ledger, full transparency

**Real-world example (Current + Future)**:
- **Today**: Single device runs Device chain over any PrivacyMode
- **Phase 1**: User's devices join Network chain, communicate over Anonymous STOQ transport
- **Result**: Complete privacy (synced chain + untraceable packets), no external entity can see blockchain OR communication

## Revolutionary Distribution: Instruction-Based Retrieval

**Traditional**: Send raw data → Receiver
**Block-MATRIX**: Send instructions → Receiver queries matrix positions → Gets shards → Reconstructs

**Benefits**:
- Bandwidth efficiency (send KB instructions, not GB files)
- Distributed load (receiver pulls from multiple matrix positions)
- Resilience (if one node fails, query other positions)
- Deduplication (shared shards referenced once, used many times)

## Data Processing Pipeline (EXACT ORDER)

**Compression → Encryption → Sharding → Distribution**

1. **Compression First**: Brotli on the store path (the streaming pipeline adds Zstd with content-type auto-detection)
2. **Encryption Second**: Private assets only: Kyber-1024 KEM then AES-256-GCM over the whole compressed blob on the store path (per-segment BLAKE3-HKDF keys in the streaming pipeline). Public and Anonymous assets are stored as cleartext content-addressed shards (`blockmatrix/src/assets/pipeline/orchestrator.rs:205-220`)
3. **Sharding Third**: Reed-Solomon erasure coding, parameters scaled by asset size (4+2 under 1 MB, 10+4 under 100 MB, up to 80+32; `lib/src/protocol.rs:80-96`)
4. **Distribution Fourth**: Placement on connected peers by measured QUIC round-trip time (`blockmatrix/src/network/placement.rs`; the PoS eligibility check currently admits every peer, `blockmatrix/src/distribution/pos_validator.rs:266`); tensor-based placement is the design target

**Implementation Status**: The daemon's store path runs the whole-blob `AssetPipeline` (`blockmatrix/src/ipc/handlers/store.rs`). The streaming-first segment-oriented pipeline (`assets/pipeline/streaming_pipeline.rs`) is built and tested but has no caller on the daemon or CLI path: it splits assets into fixed-size segments, each independently compressed, encrypted (BLAKE3-HKDF per-segment key from one Kyber-1024 KEM shared secret) and Reed-Solomon sharded, and supports torrent, streaming (bounded memory per R13) and random-access byte-range consumption.

**Bucket Deduplication**: Hash buckets mapped to matrix positions prevent duplicate storage while maintaining redundancy through matrix topology.

## HyperMesh Coordination Intelligence

**Matrix-Aware Shard Distribution**:
- Shards placed based on matrix topology (x,y,z) calculations
- Tensor operations determine optimal placement
- Geographic and network proximity considered
- Load balancing through matrix mathematics
- Self-healing through matrix neighbor discovery

---

## 🎯 **Next Actions (Context for Resumption)**

### **Immediate Priority (Network Hardening + Cross-Network)**
1. ⚡ **BlockchainScope Abstraction**: Device | Network scope — binary model defined, full routing in progress
2. ⚡ **Network Sync**: presented asset chains, on by default — works between daemons on one host; run it between two machines
3. **Cross-Network Asset Transfers**: Dual proof-of-state validation across scopes
4. **Integration Testing**: End-to-end workflow validation across components
5. **Performance Optimization**: STOQ transport tuning (2.95 Gbps → adaptive tiers)
6. ✅ **IPC Architecture**: JSON-RPC 2.0 daemon with Unix socket server/client — COMPLETE
7. ⚡ **Domain Naming**: domains are recorded as assets; network creation, hierarchy resolution and invitation checks are not on the daemon path
8. ⚡ **Dashboard SDK**: manifest system and dashboards as chain assets work; nothing serves deployed bundles yet
9. ✅ **PoS Authentication**: WireSignedProof with FALCON-1024 sign/verify — COMPLETE (contextual authorization and replay binding remain open)
10. **Multi-Host Deployment**: Verify E2E sync across trust.hypermesh.online and local nodes

### **Key Files for Development**

**Network Scope Blockchain (IN PROGRESS)**:
- `/lib/src/types.rs` - `BlockchainScope` (Device | Network), the canonical scope type (binary model)
- `/blockmatrix/src/assets/proxy/scope_routing.rs` - scope-aware routing
- `/blockmatrix/src/gateway/scope_bridge.rs` - Device-to-Network bridging

**Existing Implementation**:
- `/blockmatrix/src/blockchain/` - The node's chain and index, and the received asset chains
- `/blockmatrix/src/proof_of_state/` - State proof orchestration with WireSignedProof (FALCON-1024)
- `/blockmatrix/src/network/` - AssetPresenter, key requests, peer links; SyncManager, ReflectorPool, SyncDispatcher (old block sync)
- `/blockmatrix/src/sharing/` - Invites, one-time key exchange, grants, lent keys (`docs/PQKD.md`)
- `/trustchain/src/proof_of_state/` - Core Proof of State implementation (primary)
- `/blockmatrix/src/assets/adapters/` - Asset adapters (CPU/GPU/Memory/Storage/Network/Container)
- `/blockmatrix/src/assets/proxy/` - Remote proxy/NAT system
- `/stoq/src/transport/mod.rs` - QUIC transport with eBPF
- `/trustchain/` - Certificate authority of a node's own assets (`ca/asset/`), certificate log (`ct/log.rs`); X.509 signed with ECDSA via rcgen; FALCON-1024 for identity, roots, log heads and proofs
- `/blockmatrix/src/certificates/` - Certificates and names between nodes
- `/node/` - The `hypermesh` program: start-up, command line, Catalog and gateway joined to the node
- `/catalog/` - Types and packages (live in the node), and older package code for plug-ins
- `/gateway/` - HTTP/3 + STOQ gateway (alpha; see `gateway/crate-status.toml`)
- `/blockmatrix/src/ipc/` - IPC daemon, client, protocol, config, handler modules
- `/blockmatrix/src/dashboard/` - Dashboard manifest, default content, scaffold
- `/blockmatrix/src/dns/domain.rs` - Domain-as-network registration
- `/blockmatrix/src/dns/invitation.rs` - BLAKE3-HMAC invitation tokens
- `/hypermesh-sdk/` - Typed Rust SDK for daemon IPC API (`docs/guides/SDK.md`; examples run by the gate)
- `/gateway/src/dashboard_server.rs` - Scope-aware dashboard serving

### **Build & Deployment**

- **Remote target (trust.hypermesh.online)**: Debian 12 with glibc 2.36. Local dev runs glibc 2.42.
- **ALWAYS build with musl for deployment**: `cargo build --release --target x86_64-unknown-linux-musl -p hypermesh-node --bin hypermesh`
- **Binary**: ~9.5 MB static-pie ELF (no glibc dependency). NEVER deploy glibc builds — they need GLIBC_2.39+ symbols missing on the remote.
- **Deploy key**: `~/.ssh/hypermesh_deploy` → `persist@35.208.78.211` (trust.hypermesh.online)
- **Deploy script**: `scripts/deploy/deploy-to-gcp.sh trust.hypermesh.online`
- **GCP project**: `project-f56ebf7e-1ca0-45ca-b92`, zone `us-central1-a`, instance tag `hypermesh-node`
- **Unverified (PLAN.md, 2026-12-17)**: the host, project, zone and key above are documented, not verified; no binding has been established since 2026-11-09. The kernel packet filter is off by default since 2026-12-27 and the deploy script no longer installs it: STOQ sends no binding claim, so the filter keeps every other node out (`tests/e2e/two_host.py`, `packet_filter`).
- **GCP firewall**: STOQ uses UDP (QUIC), NOT TCP. Must have firewall rule allowing UDP ingress on port 9292 for tag `hypermesh-node`. Rule name: `hypermesh-stoq-udp`. The instance service account lacks compute admin scope — create rules from GCP Console or authenticated local gcloud.
- **STOQ is UDP-only**: `nc -z` (TCP) will always fail for STOQ ports. Use `nc -zu` for UDP check, but QUIC won't respond to raw UDP probes anyway. The real test is connecting a node.
- **Data format**: a change that an earlier version would misread (the Block struct, shard maps, grants) raises `DATA_FORMAT` (`blockmatrix/src/persistence/blockchain_storage/metadata.rs`) and converts or refuses the format before it. A node refuses data of the alpha versions, which carry no number: move the data folder away on the remote before starting.
- **Local multi-node test**: Use `HYPERMESH_SOCK=/tmp/hypermesh-e2e-test/node-X/ctl.sock` to isolate IPC sockets per node.

### **Architecture Decisions Made**

**Core Architecture** (Implemented):
- ✅ **Block-MATRIX Topology**: Each node is matrix cell (x,y,z) with tensor operations
- ✅ **Node-as-DNS-Provider First**: Self-sufficient bootstrap, no upstream dependency
- ✅ **DNS-as-Asset**: Requires full Proof of State, blockchain-registered
- ✅ **STOQ Protocol Intelligence**: PoS validation, shard addressing at protocol layer
- ⚡ **Streaming-first asset pipeline**: Segment-oriented Compress→Encrypt→Shard→Distribute with per-segment HKDF keys, async streaming I/O (process_stream/reconstruct_to_writer for R13 bounded memory), random-access byte range reconstruction, Zstd content-type auto-detection — built and tested; not on the store path
- ✅ **Instruction-Based Retrieval**: Send maps not files
- ✅ **Matrix-Aware Coordination**: Tensor operations for resource allocation
- ✅ Separate protocols (TrustChain, STOQ, Catalog) from BlockMatrix
- ✅ Everything is a BlockMatrix Asset with remote NAT-like addressing
- ✅ IPv6-only networking throughout ecosystem
- ✅ Four-proof Proof of State (PoSpace, PoStake, PoWork, PoTime) for all operations
- ✅ Quantum-resistant cryptography: FALCON-1024 signing, Kyber-1024 asset encryption, X25519MLKEM768 as STOQ's only key exchange, one-time ML-KEM-1024 for handing over asset keys (`docs/PQKD.md`). X.509 signatures are still ECDSA

**Blockchain Architecture** (Clarified):
- ✅ **Current State**: Per-asset chains with local node indices, presented to connected peers by default; not run between two machines
- ✅ **Target State**: Device (local) + Network (synced) dual-scope model
- ✅ **Layer Separation**: PrivacyMode (transport) ≠ BlockchainScope (state replication)
- ✅ **Sync by default** (owner, 2026-12-27): nodes present their asset chains to peers; there is no shared network genesis
- ⚡ **BlockchainScope Abstraction**: Device | Network — binary model defined, full scope routing in progress

**Privacy Architecture** (Clarified):
- ✅ **Three PrivacyModes**: Anonymous | Private | Public (STOQ transport layer)
- ✅ **Two Blockchain Scopes**: Device | Network (state replication layer)
- ✅ **Privacy Flexibility Matrix**: PrivacyMode ≠ BlockchainScope (independent dimensions)
- ✅ **Transport + State Replication Independence**: Any PrivacyMode can carry any BlockchainScope

---

### **Removed Components & Features**
- ❌ **Julia Language Support**: REMOVED - Execution delegation replaces local VM need
- ❌ **Traditional Databases**: REMOVED - All storage is asset-based through BlockMatrix
- ❌ **RSA Cryptography**: REMOVED - FALCON-1024 for signing, Kyber-1024 for asset encryption; X25519MLKEM768 for QUIC key exchange
- ❌ **HTTP/REST APIs**: REMOVED from the node - node-to-node traffic runs through STOQ; the gateway and `trustchain-http3-server` still serve HTTP/3 for browsers and SDK clients
- ❌ **Lua VM Integration**: REMOVED - Remote execution on HyperMesh nodes only

**Current Phase**: Alpha development; 248 of 822 tracked features working (2026-12-28), 4,358 Rust test functions in the 14 workspace crates (counted, not a pass result)
**Next Milestone**: Harden network sync, cross-network asset transfers, multi-host deployment

**Critical Understanding**:
- **Current State**: Per-asset chains with local node indices, presented to connected peers by default; proven on one host, not between two machines
- **PrivacyMode vs BlockchainScope**: PrivacyMode (Anonymous/Private/Public) is TRANSPORT layer, BlockchainScope (Device/Network) is STATE REPLICATION layer
- **Layer Independence**: PrivacyMode and BlockchainScope are independent dimensions
- **Target Architecture**: Nodes run Device chain always + optionally join Network chains via reflector pooling
- The Block-MATRIX topology IS the trust mechanism - position in matrix determines trust relationships
- STOQ provides protocol-level intelligence, not just transport
- Node-to-node traffic runs through STOQ; HTTP/3 remains only at the gateway and the TrustChain HTTP/3 server
- Matrix operations (tensor math) are meant to drive routing and resource decisions; today placement uses measured round-trip time, and its PoS eligibility check admits every peer

---

## 📊 **Crate Status Tracking (Single Source of Truth)**

### How It Works
Each Rust crate has a `crate-status.toml` file that is the **single source of truth** for feature status. A sync script reads these files and generates TypeScript data files for the website.

### Files
- `crate-status.toml` at the root (repository-wide milestones) and in each of 17 project directories: the 14 workspace crates plus `ui/`, `desktop/` and `mobile/` (18 files)
- `scripts/sync-status.ts` - Reads toml files, counts code metrics, generates output
- `scripts/sync-status.sh` - Runs the sync script, then `scripts/quote-status.py`, which updates the counts quoted in README.md, ARCHITECTURE.md and this file
- `scripts/output/status.ts` - Auto-generated: feature status per crate
- `scripts/output/stats.ts` - Auto-generated: code metrics per crate (files, lines, tests)

### Managing Feature Status

When a feature changes status, update the relevant `crate-status.toml`:

```toml
[crate]
id = "stoq"
name = "STOQ Protocol"
description = "..."
phase = "alpha"  # planning | alpha | beta | stable

[features.working]
items = [
    "Feature that works",
]

[features.in_development]
items = [
    "Feature being built",
]

[features.planned]
items = [
    "Feature not started",
]
```

Note: `completion` percentage is auto-computed from `working / total * 100`.

### Workflow
1. **Feature completed**: Move from `in_development` to `working` in the crate's toml
2. **New feature started**: Move from `planned` to `in_development`
3. **New feature identified**: Add to `planned`
4. **Update phase**: Change `phase` field as crate matures
5. **Run sync**: `./scripts/sync-status.sh` (also runs automatically on git push)

### Auto-Sync
The local `.git/hooks/pre-push` hook runs the sync script and warns when the generated output differs from what is committed; it does not amend the commit or block the push, and no tracked script installs it in a new clone. The website (`../public/src/lib/github.ts`) fetches `scripts/output/status.ts` and `scripts/output/stats.ts` from the `main` branch on GitHub at page load, so the status board changes only when regenerated output reaches `main`.

### Rules
- **NEVER edit** `scripts/output/status.ts` or `scripts/output/stats.ts` directly
- **ALWAYS edit** the `crate-status.toml` in the relevant crate directory
- Keep feature descriptions concise (one line each; the sync script reads comments and string escapes, and writes no output if a status file fails to parse)
- `completion` is computed by the sync script; there is no field to update by hand