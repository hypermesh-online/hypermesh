# BlockMatrix Development Context

## Status: Alpha

Feature status lives in `crate-status.toml` (generated into `scripts/output/status.ts`); see README.md for the feature overview and test counts.

## Core Innovation: Block-MATRIX Topology

Each node is a cell in a 3D geospatial matrix (x,y,z). Shard placement uses measured QUIC round-trip time and matrix octants across connected peers (`network/placement.rs`; the PoS eligibility check currently admits every peer, `distribution/pos_validator.rs:266`); tensor math answers topology queries (`topology.path`, `topology.routing_cost`).

### What's Implemented
- Matrix coordinate system (4 distance metrics, neighbor finding)
- Tensor operations (Vector3D, routing vectors, interpolated hop paths)
- Sovereign asset chains & BlockMatrix index (`node ≡ asset ≡ index`: assets have blockchains, nodes maintain indices)
- Geospatial integration (GPS-to-matrix, clustering, load balancing)
- Matrix persistence (WAL, recovery; snapshots are not on a live path)
- Asset adapters (CPU, GPU, Memory, Storage, Container) -- only tests construct them (`HyperMeshSystem::new`, `src/lib.rs:53`); boot registers hardware through `assess_hardware_assets`
- Asset pipeline: Compress (Brotli) -> Encrypt (Kyber-1024 KEM, Private assets only) -> Shard (Reed-Solomon scaled by size, 4+2 under 1 MB to 80+32) -> Distribute (octant placement across connected peers; the eligibility check admits every peer)
- Instruction-based retrieval (send shard maps, not data)
- IPv6 asset addressing (AssetAddress, TransferEngine) -- `TransferEngine` has no caller outside its tests
- Address translation and routes between scopes (`assets/proxy/`), not connected
- Privacy-aware resource allocation -- `PrivacyManager` is never constructed
- Asset sync: each node presents its assets' chains to connected peers (`network/asset_presenter.rs`, `blockchain/present.rs`); whole blocks are not exchanged. SyncManager and ReflectorPool belong to the older block sync and carry no blocks
- Assets written and read by type, privacy and scope per asset (`ipc/handlers/{put,write,store,fetch}.rs`); a public asset is fetched without an invite, its shard layout derived from its chain (`sharing/shard_map.rs`)
- Peer controls: connect, disconnect, dropped peers kept out (`network/{peer_links,dropped_peers,peer_admission}.rs`)
- Asset key exchange with one-time ML-KEM-1024 keys, expiry, renewal and revocation (`sharing/`, `../docs/PQKD.md`)
- Cross-scope routing (Device <-> Network via gateway)
- Keeping shards with peers: the owner asks, checks a proof and moves what is lost or was with a peer that is gone (`network/keeping/`, `sharing/shard_holders.rs`); finding them: `network/shard_search.rs`. The older `RebalanceManager` is constructed only by its tests
- CLI: the `hypermesh` binary (the `node` crate, `../node/src/`)
- Cross-platform OS abstraction (Linux/Windows/macOS/BSD)
- IPC daemon (JSON-RPC 2.0 over Unix sockets, handler dispatch, DaemonState)
- TOML config system (load/save/merge, CLI overrides, dotpath get/set)
- Domain-as-network (hierarchical DNS, invitation tokens) -- `domain.register` creates and joins no network chain (`src/ipc/handlers/domain.rs:58`) and `domain.join` ignores its invitation (`:164`)
- Dashboard manifest (dashboard.toml parse/validate, scope-aware access, scaffold)

## Architectural Truths

1. **Local blockchain starts on boot** -- no network required, node is self-sufficient
2. **Node is its own DNS provider** -- bootstraps independently before network registration
3. **PrivacyMode (transport) is independent from BlockchainScope (state proof)** -- any combination valid
4. **Users can create private networks** across their own devices with shared blockchain
5. **trust.hypermesh.online** is the global Public Gateway -- private networks work without it
6. **PoS IS bootstrap authentication, TLS IS encryption** -- self-signed certs + PoS handshake = working bootstrap (see papers/HYPERMESH.md §5.7)
7. **Handshake is flat JSON** -- `connect_to_peer` MUST use NetworkManager path (NOT MatrixStoqIntegration which sends incompatible MatrixMessage format)

## Key Modules

| Module | Purpose |
|--------|---------|
| `matrix/` | Coordinate system, tensor ops, geospatial, pathfinding |
| `blockchain/` | Per-node chain, block validation, what is presented to peers, sync manager |
| `assets/` | 5 adapters, pipeline, proxy/NAT, privacy allocation |
| `transfer/` | IPv6 asset addressing, TransferEngine |
| `proof_of_state/` | PoS orchestration (re-exports from TrustChain) |
| `distribution/` | PoS validator integration, redistribution |
| `persistence/` | WAL, snapshots, matrix state recovery |
| `network/` | Peer links, asset chain presentation, key requests, membership |
| `sharing/` | Invites, shard maps, asset key exchange, fetching |
| `dns/` | DNS registration, domain-as-network, hierarchy, invitations |
| `gateway/` | Cross-scope bridge (Device <-> Network) |
| `cli/` | Output formatting |
| `os_integration/` | Cross-platform abstraction |
| `container/` | Basic process isolation, cluster management |
| `ipc/` | JSON-RPC 2.0 daemon, Unix socket IPC, config system (NO HTTP — removed) |
| `catalog/` | What the node expects of a Catalog (`CatalogProvider`); the `catalog` crate implements it and the `node` crate joins them |
| `api/` | STOQ API bridge (ipc_bridge.rs) — `register_ipc_bridge` has no caller, so IPC handlers are not exposed over STOQ |
| `dashboard/` | Dashboard manifest, default HTML, scaffold generator |
