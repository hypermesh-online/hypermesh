# Block-MATRIX - Distributed Computing Node

**Status: Alpha | 518 source files | ~172K lines | 2,279 test functions | feature status in [crate-status.toml](crate-status.toml)**

Block-MATRIX is the core node daemon for the HyperMesh ecosystem. Every device runs one. It implements a 3D mesh topology where each node is a cell at (x,y,z) coordinates; shard placement uses measured QUIC round-trip time and matrix octants across connected peers (the PoS eligibility check currently admits every peer, `src/distribution/pos_validator.rs:266`), and tensor math answers topology queries. Everything in the mesh is an Asset -- CPU, GPU, memory, storage, network interfaces, containers, identity, and value packets. In HyperMesh, **assets have blockchains, not nodes (`node ≡ asset ≡ index`)**: each asset owns its sovereign provenance chain (`AssetLineage`), while nodes maintain local BlockMatrix indices that cache, validate via Proof of State, and sign asset entries.

## Architecture

```
Node Boot
  |-> Initialize local BlockMatrix index
  |-> Matrix position assigned (x,y,z)
  |-> Register sovereign Device Identity asset chain
  |-> Hardware assessment registers local hardware assets
  |-> DNS namespace initialized (node-local)
  |-> Optional: participate in Network asset reflection
```

**Dual-scope indexing**: Device scope runs always (local indexing). Network scope distributes sovereign asset chains via reflector pooling. Assets own their unbroken provenance chains, while nodes index, validate, and attest to entries without moving node-level spines.

## Key Features

- **Block-MATRIX topology** -- 3D coordinate system, tensor math (Vector3D, routing vectors, interpolated hop paths), geospatial GPS conversion and clustering
- **Universal asset system** -- 5 adapters (CPU, GPU, Memory, Storage, Container) with privacy-aware allocation; only tests construct the adapters, and `PrivacyManager` is never constructed
- **Asset pipeline** -- Compress (Brotli) -> Encrypt (Kyber-1024 KEM, Private assets only; Public and Anonymous shards are cleartext) -> Shard (Reed-Solomon scaled by size: 4+2 under 1 MB, 10+4 under 100 MB, up to 80+32) -> Distribute (octant placement across connected peers, whose eligibility check currently admits every peer; shards stay local when none are connected)
- **Instruction-based retrieval** -- a shard map (`ShardMap`), not the file, drives reconstruction; the default 10+4 map is about 3 KB of JSON, above the R6 <1KB target; `fetch` reads shards from disk and falls back to `shard.fetch` over IPC
- **IPv6 asset addressing** -- `fd48:4d00` prefix encoding matrix coords, content fingerprint, and shard sub-address
- **Transfer engine** -- PoS-authenticated asset transfers with blockchain receipts and state proofs; `TransferEngine` has no caller outside its tests
- **Remote proxy/NAT** -- IPv6-like addressing for resource access across nodes, trust-based proxy selection; `RemoteProxyManager` is never constructed
- **Privacy allocation** -- Anonymous/Private/Public presets with per-resource user controls (`PrivacyManager`, never constructed)
- **Cross-scope routing** -- the `gateway.transfer` IPC bridges Device and Network through `ScopeBridge`; `ScopeAwareRouter` (gateway node registration and lookup) is constructed only by its tests
- **Keeping shards** -- `network/keeping/`: the owner asks which peers keep its shards, checks a proof over a few, and gives those that are lost or were with a peer that is gone to another. The older `RebalanceManager` (`distribution/rebalancing/`) is constructed only by its tests
- **Network sync** -- SyncManager, ReflectorPool, SyncDispatcher, BlockTransport trait
- **eBPF security** -- XDP attachment and policy enforcement through `EBPFSecurityManager`, which delegates to `hypermesh-ebpf`
- **Cross-platform** -- OsAbstraction for Linux/macOS/BSD/Windows with hardware detection
- **FALCON-1024 signed state proofs** -- WireSignedProof envelope, signature verified on received block entries (an entry without one is rejected unless `HYPERMESH_ACCEPT_UNSIGNED_BLOCKS` is set)
- **Block fetching protocol** -- `TransportSyncDriver` requests missing blocks from reflectors over STOQ; the receiving side drops these requests today (they arrive on an unauthenticated standalone connection), so catch-up sync is inert
- **Metrics emission** -- capacity frames pushed to connected peers over STOQ streams every 30s
- **Identity as blockchain asset** -- FALCON keypair registered in genesis block, key rotation entries
- **BLAKE3** content hashing throughout, FALCON-1024 for protocol signing
- **IPC daemon** with JSON-RPC 2.0 over Unix domain sockets
- **TOML configuration system** with CLI overrides
- **Domain-as-network** with hierarchical DNS and invitation tokens; `domain.register` records the domain but creates and joins no network chain, and `domain.join` ignores its invitation
- **Dashboard manifest system** with scope-aware serving

## Modules

| Module | Purpose |
|--------|---------|
| `blockchain` | Device-scope chain, block production, validation |
| `proof_of_state` | Proof of State orchestration (PoSpace/PoStake/PoWork/PoTime) |
| `assets` | Adapters, pipeline (compress/encrypt/shard/distribute), proxy, privacy |
| `matrix` | Tensor operations, geospatial, coordinate system |
| `transfer` | TransferEngine, IPv6 AssetAddress, state proofs |
| `verification` | PoSPing spatial verification, shard commitment |
| `distribution` | Shard placement, rebalancing, PoS validation |
| `network` | Peer transport, blockchain integration |
| `gateway` | Cross-scope transfers, ScopeBridge lock/transfer/unlock |
| `persistence` | WAL, incremental snapshots, recovery |
| `container` | Process isolation, cluster management, health monitoring |
| `cli` | Topology queries, node management, asset operations |
| `dns` | Node-local DNS, blockchain asset registration, domain hierarchy, invitations |
| `security` | eBPF manager (delegates to `hypermesh-ebpf`), userspace syscall deny-list |
| `platform` | User contribution, resource sharing controls |
| `os_integration` | Cross-platform abstraction layer |
| `intelligence` | Routing intelligence integration |
| `ipc/` | JSON-RPC 2.0 daemon, Unix socket IPC, config, handler dispatch |
| `dashboard/` | Dashboard manifest (TOML), scope-aware serving, default HTML |

## Quick Start

```bash
# Build
cargo build -p blockmatrix --release

# Run tests (use module filter -- full --lib hangs)
cargo test -p blockmatrix -- blockchain::
cargo test -p blockmatrix -- assets::
cargo test -p blockmatrix -- matrix::

# Run the node
cargo run -p hypermesh-node --release --bin hypermesh
```

## Usage

```rust
use blockmatrix::{MatrixFoundation, MatrixFoundationConfig};
use hypermesh_lib::AssetId;

// Initialize the matrix foundation (async; storage defaults to ./data/blockmatrix)
let foundation = MatrixFoundation::new(MatrixFoundationConfig::default()).await?;

// Asset ids are string newtypes
let asset_id = AssetId::from("cpu-0");
```

## Dependencies

- `hypermesh-lib` -- canonical shared types (NodeId, AssetId, PrivacyMode, BlockchainScope)
- `hypermesh-ebpf` -- eBPF orchestrator for packet processing and policy enforcement
- `blake3` -- content hashing
- `pqcrypto-kyber` -- Kyber-1024 asset encryption
- `tokio` -- async runtime

## License

Business Source License 1.1, Apache License 2.0 from February 16, 2030: see [LICENSE](../LICENSE)
