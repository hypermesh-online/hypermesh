# HyperMesh Architecture

## Overview

HyperMesh is a sovereign distributed computing platform. Each node runs as a system-level daemon (like DHCP or DNS) on bare metal or VMs. There are no containers, no orchestrators, no cloud dependencies. Nodes communicate exclusively over STOQ (QUIC + eBPF) with FALCON-1024 quantum-resistant cryptography.

The workspace holds 14 Rust crates, layered bottom-up across 9 layers. A React dashboard (`ui/`), a Tauri desktop shell (`desktop/`) and a React Native mobile shell (`mobile/`) sit outside the workspace.

**14 workspace members** | **1,181 Rust source files** | **299,935 lines** | **4,338 test functions** (counted in the tree, not a pass result) | **268 of 824 tracked features working** (the `crate-status.toml` files, 2026-12-31)

## Design Philosophy

Lower layers know nothing about higher ones. Higher layers depend only on the public interface of the layer below.

- Transport works without knowing what is being transported.
- Identity works without knowing where data is stored.
- Topology works without knowing what assets exist.
- Assets work without knowing how they are paid for.

## The Nine-Layer Stack

```
+-----------------------------------------------------------+
|  9. UI             React Dashboard                         |
+-----------------------------------------------------------+
|  8. Gateway        HTTP/3 + STOQ dual-listener (4 roles)   |
+-----------------------------------------------------------+
|  7. Catalog        Asset Package Registry                  |
+-----------------------------------------------------------+
|  6. ngauge        Analytics, Metrics & Marketplace        |
+-----------------------------------------------------------+
|  5. Caesar         Payments and Prices + SDK               |
+-----------------------------------------------------------+
|  4. BlockMatrix    Topology, Assets, Blockchain & Tensor   |
+-----------------------------------------------------------+
|  3. TrustChain     Binary Authentication & Certificates    |
+-----------------------------------------------------------+
|  2. STOQ + eBPF    Transport Protocol + Kernel Hooks       |
+-----------------------------------------------------------+
|  1. hypermesh-lib   Shared Types (canonical)               |
+-----------------------------------------------------------+
```

A minimal node runs layers 1-4. The gateway is a separate program.

---

## Layer 1 -- hypermesh-lib (Foundation)

**Crate**: `lib/` | **9,164 lines** | **204 test functions** | **Status**: beta, 18 of 42 tracked features working

The single source of truth for canonical types shared across its 12 dependent crates:

- `NodeId`, `AssetId`, `NetworkId`, `ContentHash` -- identity newtypes
- `PrivacyMode` struct -- 3 presets: `ANONYMOUS`, `PRIVATE`, `PUBLIC` (2-axis: `AccessScope` + `tracked`)
- `BlockchainScope` -- `Device` | `Network` (binary, not 6-variant)
- `ProofType` -- `Space` | `Stake` | `Work` | `Time`
- Proof of State types -- `SpaceProof`, `StakeProof`, `WorkProof`, `TimeProof`, `StateProof`, `WireSignedProof`, and the authorization model (`Owner`, `GrantScope`, `AuthorizationSet`, `AuthDecision`)
- `MatrixPosition` -- topology primitive (`MatrixCoordinate` lives in blockmatrix)
- `AssetAddress` -- content-derived asset address
- `SystemAssetKind` -- 15 system asset kinds (Cpu, Gpu, Memory, Storage, Network, Container, Economic, Blockchain, Dns, Transmission, Dashboard, Identity, KeyRotation, Invitation, Message)
- `PipelineStage`, `CryptoAlgorithm`, `HypermeshError`

No circular dependencies. All other crates depend on hypermesh-lib.

---

## Layer 2 -- STOQ + hypermesh-ebpf (Transport)

### STOQ

**Crate**: `stoq/` | **19,571 lines** | **347 test functions** | **Status**: beta, 18 of 55 tracked features working

STOQ is the OS-level transport protocol. It runs QUIC over IPv6, with optional eBPF/XDP packet classification.

**Responsibilities** (detail and current state: `stoq/crate-status.toml`):
- Connection establishment and stream multiplexing; a connection pool exists but is never filled
- The bilateral Proof of State handshake with FALCON-1024 identity binding, over TLS 1.3 keyed by X25519MLKEM768 only; the signatures cover the TLS session ([docs/PQKD.md](docs/PQKD.md))
- Certificates by privacy mode: Anonymous uses ephemeral self-signed certificates, Authenticated requests them from TrustChain; client TLS accepts any certificate except under the Public strategy
- Built but not on a shipped path: protocol-level PoS tokens and BLAKE3 hash checks, adaptive congestion control (EWMA bandwidth, MTU discovery, loss-based CC), multi-path scheduling, the reflector pool
- Stream `receive` caps a message at 64 KB and `read_msg`, for the handshake, at 160 KB, which a key with all the changes it may have needs; BlockMatrix peer messages use `receive_limited` with a 16 MiB cap

**Does NOT do**: Chunking, sharding, compression, deduplication, identity management, certificate issuance.

### hypermesh-ebpf

**Crate**: `hypermesh-ebpf/` | **9,282 lines** | **144 test functions** | **Status**: alpha, 1 of 31 tracked features working

Single source of truth for all eBPF packet processing. The C XDP program (`programs/hypermesh_xdp.c`) gates IPv6/UDP traffic on port 9292 (a claim passes only in conjugate equilibrium with the bound state; claimless packets spend a zero bootstrap budget; qualified in a guest kernel only); it is off by default, because STOQ sends no claim and the gate would drop every other node: `hypermesh --kernel-filter` attaches it on a non-loopback bind when the compiled object is present. Three designed execution paths at XDP:

- **AF_XDP**: redirect to STOQ (mmap UMEM, 4-ring setup)
- **Delegate**: XDP_TX to matrix neighbor
- **Local**: XDP_PASS to kernel stack

Today only pass and drop occur: no userspace code inserts a socket into `xsk_map`, so the AF_XDP redirect never fires, and the socket path is not zero-copy (no `XDP_ZEROCOPY` bind flag). STOQ is a thin consumer (`StoqEbpfTransport`). BlockMatrix is the policy configurator, through a second orchestrator that is not the one STOQ attaches. When eBPF or the XDP attach is unavailable, STOQ logs a warning and continues on the standard transport. Detail: `hypermesh-ebpf/crate-status.toml`. STOQ sends no binding claim, so with the gate attached its handshake is dropped; nothing in stoq or blockmatrix calls `BindingGate` (PLAN.md Steps 03-04).

---

## Layer 3 -- TrustChain (Trust)

**Crate**: `trustchain/` | **43,045 lines** | **444 test functions** | **Status**: beta, 21 of 72 tracked features working

Manages decentralized identity through a Certificate Authority. X.509 certificates are signed with ECDSA P-256 through rcgen; FALCON-1024 signs identities, the STOQ handshake and Proof of State.

**Responsibilities** (detail and current state: `trustchain/crate-status.toml`):
- Certificate Authority: issuance and revocation; rotation revokes but never reissues
- FALCON-1024 post-quantum signing for identity and proofs
- Binary authentication (pass/fail, no trust scoring or float-based levels)
- DNS protocol resolution (serving signed DNS records over STOQ)
- Built and unit-tested, not on a shipped path: Certificate Transparency (Merkle logs, SCTs), threshold crypto (Shamir SSS over GF(256) splitting a FALCON-1024 key), federation with Full/Conditional/Untrusted policy gates, CRL distribution and OCSP federation; the shipped daemon sets its federation manager and threshold coordinator to `None`

**Does NOT do**: Enforce network isolation (STOQ), manage topology (BlockMatrix), distribute data (BlockMatrix).

---

## Layer 4 -- BlockMatrix (Matrix)

**Crate**: `blockmatrix/` | **137,368 lines** | **2,025 test functions** | **Status**: beta, 116 of 227 tracked features working

The largest crate. Assigns every node a position in a 3D coordinate space (the Block-MATRIX) and manages the entire asset lifecycle.

### Topology

- 3D coordinate system (x,y,z node positioning)
- Routing-vector functions (`matrix/tensor`) served by the `topology.path` and `topology.routing_cost` IPC methods; the A* path finder was deleted as unconsumed (`4f066e30`)
- GPS-to-matrix conversion (`matrix/geospatial`); shard placement does not use it
- Neighbor discovery

### Assets (everything in the mesh is an asset)

- Content-addressed shard storage with refcount deduplication (`DedupPolicy`)
- Built and unit-tested, but constructed only by tests: the 5 asset adapters (CPU, GPU, Memory, Storage, Container), privacy allocation with user controls (`PrivacyManager`), and address translation for remote memory (`assets/proxy`)

### IPv6 Asset Addressing

`AssetAddress` (in hypermesh-lib) derives an IPv6-shaped address from asset content. It is not yet on a live path: shards are keyed by their BLAKE3 `ContentHash`, and the address's 4-bit shard field cannot encode adaptive Reed-Solomon parameters (`blockmatrix/crate-status.toml`).

### Data Pipeline (exact order, the daemon's store path)

1. **Compress** -- Brotli (default level 4)
2. **Encrypt** -- Kyber-1024 KEM, AES-256-GCM over the whole compressed blob, Private assets only; Public and Anonymous assets are stored as cleartext content-addressed shards
3. **Shard** -- Reed-Solomon erasure coding, parameters scaled by size (4+2 under 1 MB, 10+4 under 100 MB, up to 80+32 at 10 GB and above)
4. **Place** -- on connected peers, by measured QUIC round-trip time (`network/placement.rs`); with no connected peer, shards stay local. The PoS eligibility step currently admits every peer (`distribution/pos_validator.rs:266`, "Testing mode allows all")

A segment-oriented streaming pipeline (Zstd, per-segment keys, byte-range reads) is built and tested but not on the store path.

### Assets Have Blockchains, Nodes Have Indices (`node ≡ asset ≡ index`)

- **Per-Asset Sovereign Blockchains**: Every asset owns its own unbroken provenance chain (`AssetLineage`), carrying verified history (`prev_asset_entry`, `asset_seq`) signed with FALCON-1024 envelopes.
- **Node BlockMatrix Indices**: Nodes do not run a shared consensus blockchain. Nodes maintain local indices (`AssetChainIndex`, `ReceivedAssetStore`, `HashMatrix`) that cache, validate via Bilateral Proof of State, and sign asset entries.
- **Presented Asset Chains (`PresentedAssetChain`)**: The author of an asset presents its chain to every connected peer on the same network, by default (`network/asset_presenter.rs`). The recipient validates the cryptographic lineage and files it off-spine (`accept_asset_chain`); no node spine moves, and whole blocks are not exchanged. A reflector also passes on the chains it received, and the shards: a peer that finds too few of them asks it for the others, which it gets from its own peers or by way of one more reflector, and does not keep (`network/passing_on.rs`). Anonymous mode presents nothing.
- **Proof of State**: Four-proof validation (PoSpace, PoStake identity binding, PoWork payload hash, PoTime).
- **Matrix Persistence**: Write-ahead logging (WAL), snapshots, and crash-resilient recovery for indexed entries.

### Networking (state proof layer, not transport)

- Federated trust networking
- DNS record registration and storage
- Network membership and multi-network participation
- Privacy-aware routing at the asset level

**Does NOT do**: Transport-level encryption (STOQ), certificate issuance (TrustChain), package versioning (Catalog), payment processing (Caesar).

---

## Layer 5 -- Caesar + caesar-sdk (Economy)

### Caesar

**Crate**: `caesar/` | **11,378 lines** | **249 test functions** | **Status**: beta, 6 of 33 tracked features working

Payments between two nodes, each through its owner's own provider, and the prices they show. Caesar holds nothing: the payer's provider sends, the payee's receives, each node signs what its provider said, and the three signed statements (asked, sent, received) are a price point ([guide](docs/guides/PAYMENTS.md)).

- `exchange/`: the statements, which step may follow which, and who may take it
- `prices/`: reading price points, what a unit goes for, gold as a measure
- In the node (`blockmatrix/src/payments/`): the desk that asks, pays and listens; the courier that tells the other node and asks the provider; the record on the node's chain, and published prices on a chain peers see

The packet protocol from before (CaesPacket, Governor, demurrage, settlement, conservation) is still in the crate. No node uses it.

### caesar-sdk

**Crate**: `caesar-sdk/` | **1,874 lines** | **28 test functions** | **Status**: beta, 4 of 6 tracked features working

- `PaymentProvider`: pay, was it paid, has it come
- `Sandbox`, which moves nothing and says so, and `Program`, a provider that is a program of the owner's
- `Amount` and `Quantity`, exact decimals
- `IngressAdapter`, `EgressAdapter` and `MeshCreditAdapter`: the earlier design, which no node uses

---

## Layer 6 -- ngauge (Analytics)

**Crate**: `ngauge/` | **13,660 lines** | **267 test functions** | **Status**: beta, 9 of 30 tracked features working

Resource dispatch is NGauge's mandate (VISION.md §3). It owns Reed-Solomon sharding (`Sharder`, used by the BlockMatrix store path) and the DMS placement decisions BlockMatrix executes. Every node tells its linked peers how busy it is in an NGauge report (`blockmatrix/src/network/load.rs`). The separate `ngauge-server` receives such reports over UDP on `[::1]:9297`, blurred by differential privacy, and answers questions over QUIC on `[::1]:9296`. Detail: `ngauge/crate-status.toml`.

Built and unit-tested, but unreachable from a shipped caller:

- **receipt, metrics, compliance** -- measurement and audit trail
- **organic_detection** -- distinguish real vs. artificial engagement
- **throttle, capacity** -- rate limiting and resource management
- **trending** -- trend detection algorithms
- **routing_intel** -- RoutingAdvisor + PathAdvisor traits; the feed into BlockMatrix is starved because MetricsReporter frames do not deserialize into `MetricsFrame` (W2-31)
- **marketplace** -- ResourcePool, LeaseContract lifecycle, PricingEngine (4 tier multipliers)

**streaming** -- MetricsFrame protocol (5 payload types), privacy-aware: Anonymous shares nothing, Private shares Capacity+Congestion within federation, Public shares all payloads mesh-wide.

---

## Layer 7 -- Catalog (Registry)

**Crate**: `catalog/` | **33,569 lines** | **358 test functions** | **Status**: beta, 8 of 39 tracked features working

The types that assets are of. Every node carries a Catalog on its own chain: it writes the system types before it registers its hardware, holds values to their type (JSON Schema), and shows the types its user publishes to connected peers (`node/src/types.rs`). Packages are folders of files published under a node's name, in versions; the files are one public asset, the name is another whose chain lists the versions (`catalog/src/package/`). Catalog is a **registry and package manager**, not a marketplace and not an execution environment.

**Live in the node** (`tests/e2e/run.sh` types, write, package): twelve system types (Container, Economic and Blockchain open), publishing and finding types, versions on the asset chain, checking values; publishing packages, finding versions that go together, installing them with a lock file.

**Built and unit-tested only** (the separate `catalog-server` runs with no registry attached: `catalog/crate-status.toml`):
- `AssetPackage` and the library built on it, for plug-ins
- DHT-based distributed discovery
- STOQ transport and TrustChain security integration
- Template generation framework
- Caesar settlement adapter for contributor rewards (`settlement.rs`; no caller outside Catalog)

**Does NOT do**: Store or execute assets (BlockMatrix), handle payments (Caesar), act as a marketplace.

---

## Layer 8 -- Gateway (Entry Point)

**Crate**: `gateway/` | **8,070 lines** | **205 test functions** | **Status**: beta, 13 of 46 tracked features working

HTTP/3 + STOQ dual-listener for `trust.hypermesh.online`. 4 operational roles:

1. **Clearnet Bootstrap**: HTTP/3 at port 8443 tells a node which network this is and which node to connect to
2. **Inbound Proxy**: HTTP/3 access to HyperMesh dashboards (resource dashboard, ngauge panel)
3. **Outbound Proxy**: Bridge HyperMesh resources to non-HyperMesh clearnet endpoints
4. **Inter-Network**: STOQ-to-STOQ bridge between federated/private/public networks

Live (`tests/e2e/run.sh` gateway, backends, limits): the HTTP/3 listener on port 8443, `GET /api/v1/bootstrap`, by which `hypermesh --gateway` joins and which names the only node it will connect to, `/health`, the onboarding page, and lookups passed on to TrustChain. Requests that would change something are refused, because nothing behind the gateway can tell who is asking. What a caller may ask is limited (`gateway/README.md`, Limits). Library code the binary never calls: cross-scope routing, federation bridge, load balancing, multi-domain SNI routing. Detail: `gateway/crate-status.toml`.

---

## Layer 9 -- UI (Dashboard)

**Project**: `ui/` (outside the workspace) | **27,150 lines of TypeScript** | **7 test files** | **Status**: alpha, 0 of 65 tracked features working

React 19 dashboard for node management, asset browsing, and network visualization. Components call the data client through `/api/v1/*`, which nothing in this checkout answers end to end (the gateway cannot forward those requests); some screens show hard-coded or fallback figures (ui/crate-status.toml). Detail: `ui/crate-status.toml`.

---

## Cryptography

| Purpose | Algorithm |
|---------|-----------|
| Identity, STOQ handshake and Proof of State signing | FALCON-1024 as submitted to NIST; each key and signature names its algorithm, and a node can change its key ([docs/PQKD.md](docs/PQKD.md#the-key-a-node-signs-with)) |
| X.509 certificate signatures (TrustChain CA) | ECDSA P-256 through rcgen (not post-quantum) |
| Asset encryption (Private assets, whole blob before sharding) | Kyber-1024 (KEM then AES-256-GCM) |
| QUIC key exchange | X25519MLKEM768 (hybrid) only on STOQ; preferred, with classical groups accepted, on the HTTP/3 servers |
| Handing over the key of a shared asset | One-time ML-KEM-1024, signed with FALCON-1024 ([docs/PQKD.md](docs/PQKD.md)) |
| Content hashing (all content, blockchain, verification) | BLAKE3 |
| X.509 certificate fingerprints, OCI digests | SHA-256 (industry standard) |

---

## Privacy Independence

`PrivacyMode` (transport layer) and `BlockchainScope` (state proof layer) are independent dimensions:

- **PrivacyMode**: `ANONYMOUS` (unbounded, untracked) | `PRIVATE` (bounded, tracked) | `PUBLIC` (unbounded, tracked)
- **BlockchainScope**: `Device` (local-only, always running) | `Network` (synchronized via reflector)

| | Anonymous Transport | Private Transport | Public Transport |
|---|---|---|---|
| **Device Scope** | Local chain, untraceable | Local chain, group-visible | Local chain, fully visible |
| **Network Scope** | Synced state, untraceable | Synced state, group-visible | Synced state, fully visible |

Any combination is valid. They are configured independently.

---

## Proof of State (Four-Proof Authentication)

Every asset requires ALL FOUR proofs -- this is binary authentication (authentic or not), not trust scoring:

- **PoSpace (WHERE)**: Storage location and physical/network position
- **PoStake (WHO)**: Ownership and access rights. Authorization, never a magnitude: no stake amount, balance or threshold
- **PoWork (WHAT/HOW)**: Computational resources and processing
- **PoTime (WHEN)**: Temporal ordering and timestamp validation

Combined into a unified State Proof answering WHERE/WHO/WHAT/WHEN. Bilateral verification -- no voting, no quorum, no leader election.

---

## Instruction-Based Retrieval

Traditional: Send raw data to receiver.
BlockMatrix: Send shard map instructions (~748 bytes). Receiver queries matrix positions, fetches shards from nearest nodes, reconstructs locally. This gives bandwidth efficiency, distributed load, resilience, and deduplication.

---

## Deployment Model

One program is a node. It runs in a terminal or as a systemd service, and works before it has ever been online.

```
 your programs             the node: hypermesh                       other nodes
 +-----------------+       +-------------------------------+         +-----------+
 | hypermesh store |       | ipc: one table of methods     |  STOQ   |           |
 | hypermesh-sdk   |------>|   |                           |<------->| hypermesh |
 | hypermesh-ffi   | Unix  | blockmatrix: chain, files,    | UDP 9292|           |
 | any language    | socket|   peers, keys, messages       |  IPv6   +-----------+
 +-----------------+       | catalog, trustchain, caesar,  |
                           |   ngauge: inside, as libraries|
 browsers, new nodes       +-------------------------------+
 +-----------------+         ^ Unix socket, reads only
 | HTTPS, HTTP/3   |------>  gateway (a program of its own)
 +-----------------+ TCP 443, UDP 8443
```

| Program | Runs where | Listens on | Needed |
|---|---|---|---|
| `hypermesh` | Every machine | UDP 9292, and a Unix socket for its owner | Yes |
| `gateway` | Beside a public node | UDP 8443, TCP 443 if set | To let strangers in |
| `trustchain-http3-server` | Behind a gateway | Loopback | No. Not in the release |
| `caesar`, `catalog-server`, `ngauge-server` | Nowhere today | Loopback | No. Not in the release; the node has what they do inside it, or nobody uses it yet |

The public network is a star so far: nodes behind home routers meet at `trust.hypermesh.online`, which passes their asset chains on. Two of them reach each other directly only if both dial at once.

How much of each crate any test executes, unit tests and the end-to-end gate together, measured on 28 December with [`tests/e2e/coverage.sh`](tests/e2e/coverage.sh). What a unit test executes is not always used by a node; the crates' sections above say what is:

| Crate | Lines of code that can run | Executed |
|---|---|---|
| `base` | 98 | 62 % |
| `caesar-sdk` | 175 | 90 % |
| `hypermesh-sdk` | 301 | 97 % |
| `hypermesh-ffi` | 801 | 49 % |
| `lib` | 1,353 | 91 % |
| `hypermesh-ebpf` | 1,384 | 59 % |
| `caesar` | 1,603 | 84 % |
| `node` | 1,814 | 67 % |
| `gateway` | 1,877 | 76 % |
| `ngauge` | 1,932 | 84 % |
| `stoq` | 4,823 | 61 % |
| `catalog` | 9,423 | 49 % |
| `trustchain` | 11,369 | 57 % |
| `blockmatrix` | 29,181 | 70 % |
| All, with the tests' own | 67,096 | 65 % |

---

## Crate Dependency Graph

```
hypermesh-lib (canonical types, 12 dependents)
    |
    +-- base (substrate: addressing, link/carrier)
    |
    +-- hypermesh-ebpf (kernel validation)
    |
    +-- ngauge (dispatch + analytics)
    |
    +-- stoq (transport)
    |     |
    |     +-- hypermesh-ebpf
    |     +-- ngauge (optional, feature-gated)
    |
    +-- trustchain (identity)
    |     |
    |     +-- stoq
    |
    +-- caesar-sdk (SDK traits)
    |
    +-- caesar (payments)
    |     |
    |     +-- stoq
    |     +-- caesar-sdk
    |     +-- ngauge (optional, feature-gated)
    |
    +-- blockmatrix (topology + assets)
    |     |
    |     +-- base
    |     +-- trustchain
    |     +-- stoq
    |     +-- hypermesh-ebpf
    |     +-- ngauge
    |     +-- caesar
    |     +-- caesar-sdk
    |
    +-- catalog (registry)
    |     |
    |     +-- blockmatrix
    |     +-- trustchain
    |     +-- stoq
    |     +-- caesar-sdk
    |
    +-- node (the `hypermesh` program: start-up and command line)
    |     |
    |     +-- blockmatrix
    |     +-- catalog
    |     +-- stoq
    |     +-- trustchain
    |     +-- ngauge
    |     +-- base
    |     +-- hypermesh-ebpf
    |
    +-- hypermesh-sdk (Rust SDK: talks to the node's socket only)
    |
    +-- gateway (HTTP/3 + STOQ entry)
    |     |
    |     +-- hypermesh-sdk
    |     +-- stoq
    |     +-- trustchain
    |     +-- ngauge
    |
    +-- hypermesh-ffi (C ABI)
          |
          +-- hypermesh-sdk
          +-- trustchain

hypermesh-sdk (typed IPC client, no workspace dependencies)
```

Every crate except `hypermesh-sdk` depends on hypermesh-lib. No circular dependencies. Source: the `[dependencies]` tables of each crate's `Cargo.toml`.
