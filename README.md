# HyperMesh Core

A sovereign distributed computing platform with post-quantum cryptography, Block-MATRIX topology, and bilateral Proof of State authentication.

**13 workspace crates** (+ UI, desktop and mobile shells) | **994 Rust source files** | **334,827 lines of Rust** | **4,762 test functions** (counted, not a pass result; 32 failed in the recorded run at `15f1dabc`, PLAN.md) | **159 of 810 tracked features working**

---

## Run a Node

```bash
# Build (requires Rust + clang + lld)
git clone https://github.com/hypermesh-online/hypermesh.git
cd hypermesh
cargo build --release --target x86_64-unknown-linux-musl -p blockmatrix --bin hypermesh

# Run — dials the public bootstrap node trust.hypermesh.online
./target/x86_64-unknown-linux-musl/release/hypermesh \
  --name yourname \
  --network-id trustnet-test \
  --stoq-port 9292 \
  --bootstrap "[::ffff:35.208.78.211]:9292" \
  connect public
```

The privacy mode is the `connect` argument (`public` by default) and overrides `--privacy`. Your node initializes its local BlockMatrix index, assesses hardware, registers its sovereign FALCON-1024 identity asset chain, connects via STOQ/QUIC, and attempts a bilateral Proof of State handshake with the bootstrap peer. If the OS hardware interface is unavailable, the genesis proof is built from fixed fallback values (`blockmatrix/src/bin/node/hardware.rs:66`). The public bootstrap node has not been verified reachable since 2026-11-09; see [Project Status](#project-status).

## What You Can Do

```bash
# Store a file (compress, encrypt in Private mode, shard, place on connected peers)
hypermesh store myfile.pdf

# Resolve a peer
hypermesh dns resolve alice

# Ping a peer (bilateral PoS handshake RTT)
hypermesh ping alice

# View node status
hypermesh status
```

Not yet working against a running daemon:

- `hypermesh fetch <asset-id> -o <file>`: the daemon registers no `fetch` method, and the standalone reader looks for shard maps in `~/.hypermesh/shard_maps` while the daemon writes them under its data directory, so a file stored through the daemon cannot be fetched back.
- `hypermesh share send <asset-id> --with <peer>`: the CLI never sends the recipient's Kyber-1024 public key, which the daemon's `share.send` requires, so every send is rejected (`blockmatrix/src/bin/node/dispatch.rs:615`, `blockmatrix/src/ipc/handlers/share.rs:171`). `share inbox` and `share accept` run, but no invite can arrive while sending fails.
- `hypermesh message send|inbox|history|read`: the daemon's message handlers are stubs: send reports a message as created without encrypting or sending it, inbox and history return empty, and read returns not found (`blockmatrix/src/ipc/handlers/message.rs`).
- `hypermesh dns register <name> --addr <ipv6>`: the daemon registers no `dns.register` method.
- `hypermesh caesar|trustchain|ngauge|catalog`: 6 of the 20 actions reach a method the daemon registers (caesar `balance`, `transactions`, `rewards`; ngauge `capacity`, `traffic`; catalog `search`).

## Build Prerequisites

Requires **clang + lld** (not gcc). Configured in `.cargo/config.toml`.

| Required | Purpose |
|----------|---------|
| Rust (stable) | `rustup` — compiler toolchain |
| clang | C compiler + linker |
| lld | LLVM linker (`-fuse-ld=lld`) |
| pkg-config | Native dependency discovery |

**Not required**: gcc, openssl/libssl, cmake, Docker. The post-quantum crates (`pqcrypto-falcon`, `pqcrypto-kyber`) and `ring` compile their bundled C with clang.

<details>
<summary>Install commands by platform</summary>

**Ubuntu / Debian**: `sudo apt install clang lld pkg-config`

**Fedora / RHEL**: `sudo dnf install clang lld pkg-config`

**Arch Linux**: `sudo pacman -S clang lld pkgconf`

**macOS**: `xcode-select --install && brew install llvm pkg-config`

For musl static builds (deployment): `rustup target add x86_64-unknown-linux-musl`

</details>

---

## Architecture

### Crate Overview

| Crate | Description |
|-------|-------------|
| [hypermesh-lib](lib/) | Shared canonical types — single source of truth for all crates |
| [base](base/) | Sovereign addressing and link/carrier management beneath the kernel |
| [stoq](stoq/) | QUIC/IPv6 transport with the Proof of State handshake; eBPF acceleration optional; STOQ sends no binding claim, so with the Step 03 kernel gate attached its handshake is dropped (both guest qualifications FAILED, PLAN.md) |
| [hypermesh-ebpf](hypermesh-ebpf/) | Kernel-level XDP packet processing; the IPv6/UDP 9292 binding gate and its Rust admission lifecycle are qualified in a guest kernel only and called by nothing in stoq or blockmatrix; AF_XDP path in development |
| [trustchain](trustchain/) | Certificate authority (X.509 signed with ECDSA via rcgen), DNS, FALCON-1024 identity and proof signing; threshold signing, federation and OCSP/CRL propagation in development |
| [blockmatrix](blockmatrix/) | Block-MATRIX node — topology, assets, pipeline, blockchain, IPC daemon |
| [catalog](catalog/) | Asset type registry: types, DHT and STOQ API handlers are built; `catalog-server` runs with no registry attached |
| [caesar](caesar/) | Gold-denominated Ephemeral Value Protocol: types and CLI live; mint, route and settle run only in tests |
| [caesar-sdk](caesar-sdk/) | UPI adapter traits for Caesar payment rails |
| [gateway](gateway/) | HTTP/3 gateway: router, onboarding page and `/health`; DNS-over-HTTPS, domain routing, rate limiting and load balancing are library code the binary does not call |
| [ngauge](ngauge/) | Reed-Solomon sharding for the store path, DMS placement decisions, metrics ingestion; analytics and marketplace not on a live path |
| [hypermesh-sdk](hypermesh-sdk/) | Typed Rust SDK for daemon IPC API |
| [hypermesh-ffi](hypermesh-ffi/) | C FFI bindings for cross-language integration |
| [ui](ui/) | React 19 dashboard: components call `/api/v1/*`, which nothing in this checkout answers end to end (see `ui/crate-status.toml`) |

> Banking provider integrations (Stripe/Plaid/Square) are not yet live; the caesar-sdk UPI adapter trait is the integration point.

Language SDKs: [TypeScript](sdk/typescript/) | [Python](sdk/python/) | [Go](sdk/go/) | [C#](sdk/csharp/) | [C++](sdk/cpp/)

### Key Concepts

**Proof of State** — Every asset requires four proofs: PoSpace (WHERE), PoStake (WHO), PoWork (WHAT), PoTime (WHEN). Bilateral verification — no voting, no quorum, no leader election. Something's either authentic or it isn't.

**Block-MATRIX Topology** — Each node is a cell in a 3D geospatial matrix (x,y,z). Shard placement takes the connected peers and places shards by measured QUIC round-trip time with an octant optimizer (`blockmatrix/src/network/placement.rs`); the PoS eligibility check currently admits every peer, `blockmatrix/src/distribution/pos_validator.rs:266`. The routing-vector functions in `matrix/tensor` serve the `topology.path` and `topology.routing_cost` IPC methods.

**Assets Have Blockchains, Nodes Have Indices (`node ≡ asset ≡ index`)** — Every asset owns its sovereign provenance hash chain (`AssetLineage`). Nodes do not run shared ledgers; nodes maintain local BlockMatrix indices (`AssetChainIndex` / `ReceivedAssetStore`) that cache, validate (Bilateral Proof of State), and sign asset entries. No global consensus, no spine grafting.

**Privacy Model** — Two independent dimensions:
- **PrivacyMode** (transport): Anonymous | Private | Public
- **BlockchainScope** (state): Device (local indexing) | Network (peer-presented asset distribution)
- Any combination is valid. Device + Anonymous = fully isolated. Network + Public = open ledger.

**Asset Pipeline** — Compress → Encrypt → Shard → place, on the daemon's store path (`AssetPipeline`):
- Compression: Brotli
- Encryption: Kyber-1024 KEM → AES-256-GCM over the whole compressed blob, for Private assets only. Public and Anonymous assets are stored as cleartext content-addressed shards, protected by BLAKE3 integrity and PoS-gated fetch
- Sharding: Reed-Solomon, parameters scaled by size (4+2 under 1 MB, up to 80+32 at 10 GB and above)
- A segment-oriented streaming pipeline (Zstd auto-detection, per-segment HKDF keys, streaming and byte-range reads) is built and tested but not on the store path

**Torrent-Model Propagation** — Blocks propagate to content-interested peers only:
- Device scope: no propagation
- Private: full replication to all peers
- Public: reflectors + spatial neighbors + active consumers
- Anonymous: consumers only

**Post-Quantum Cryptography**:
| Algorithm | Purpose |
|-----------|---------|
| FALCON-1024 | Signing (identity, handshake, share invites, messages) |
| Kyber-1024 | Encryption (Private assets, messages, key wrapping) |
| X25519MLKEM768 | Planned hybrid QUIC key exchange. Not configured: STOQ and the gateway install the rustls `ring` provider, which negotiates classical ECDHE |
| BLAKE3 | All content hashing |
| ECDSA P-256 (not post-quantum) | X.509 certificate signatures from the TrustChain CA (rcgen) |

### P2P File Sharing

Files are sharded with Reed-Solomon and placed on peers; in Private mode they are encrypted with Kyber-1024 first. Share invitations are FALCON-1024 signed envelopes containing the shard map and, for an encrypted asset, a Kyber-wrapped decryption key — only the intended recipient can decrypt. Shards and blocks over 64 KB do not cross STOQ yet: stream `receive` and `read_msg` cap a message at 64 KB (`stoq/src/transport/connection.rs:429,455`), so only small files transfer between nodes today. The share path is not yet usable end to end: the CLI omits the recipient's Kyber key, the receiving node never checks the invite signature, and the inbox is not reloaded after a restart.

### Private Messaging

The `DirectMessage` type carries a Kyber-1024 encrypted body, a FALCON-1024 signature and threading via `reply_to`, and is covered by tests. It is not yet on a live path: the daemon's `message.*` handlers are stubs, and no shipped code sends the direct-message wire tag, so there is no peer-to-peer message delivery yet.

### Distributed CA

TrustChain issues X.509 certificates signed with ECDSA through rcgen (`trustchain/src/ca/trustchain_ca.rs:634`). Shamir secret sharing (3-of-5) for splitting a FALCON-1024 key, federation key-share storage, and CRL/OCSP propagation across federated CAs are built and unit-tested, but the shipped daemon sets its federation manager and threshold coordinator to `None`, so certificate requests are always self-signed.

### Intelligence Loop

ngauge is wired to monitor network health and feed back into routing, but the loop is starved: MetricsReporter frames do not deserialize into `ngauge::MetricsFrame` (hex `NodeId` against `[u8; 32]`, audit W2-31), so ingestion receives nothing and routing weights stay neutral. The wiring:
- MetricsReporter → ngauge ingestion (every 30s)
- SwarmDemandTracker → SwarmAnalytics (every 10s)
- RoutingIntelligence → PropagationWeights (every 15s)
- ReplicationTrigger checks against live analytics
- 9-test simulation harness (10-50 nodes)

---

## Deployment

### Static Binary (musl)

```bash
cargo build --release --target x86_64-unknown-linux-musl -p blockmatrix --bin hypermesh
# Produces ~11MB static-pie ELF with zero runtime dependencies
```

### Deploy to Server

```bash
scp target/x86_64-unknown-linux-musl/release/hypermesh user@server:/usr/local/bin/
# Copy systemd unit
scp systemd/blockmatrix.service user@server:/etc/systemd/system/
sudo systemctl enable --now blockmatrix
```

### trust.hypermesh.online

The public bootstrap node at `35.208.78.211:9292` (GCP, Debian 12), recorded as a reflector with `--network-id trustnet-test`. Not verified since 2026-11-09: health probes on port 8443 timed out, and the GCP project and instance behind the address are not established. Requalifying it needs signed artifact identity, independent health and rollback evidence ([PLAN.md](PLAN.md)).

---

## Project Status

> Source of truth: each crate's `crate-status.toml`, generated into `scripts/output/status.ts` by `./scripts/sync-status.sh`. As of 2026-12-18 (scripts/output/status.ts at 02c7e53b), 159 of 810 tracked features are working, all at component level: no integrated or deployed evidence is recorded (PLAN.md); the rest are in development or planned. The public status board reads the generated file from the `main` branch.

### What Works

Evidence level is component unless stated. Items the status record keeps in development are listed under In Development.

- **Node bootstrap**: genesis with a FALCON-1024 identity asset chain, durable block persistence (fail-closed write-through), authenticated per-asset lineage with local indices
- **Local asset store**: `hypermesh store` compresses, encrypts Private assets and erasure-codes them; a local reconstruction of 36,000 identical bytes from 4 data and 2 parity shards is recorded ([PLAN.md](PLAN.md)); not reproduced on this branch (PLAN.md). The IPC store handler is in development (blockmatrix/crate-status.toml)
- **STOQ over QUIC/IPv6** with the bilateral FALCON-1024 Proof of State handshake and peer-session isolation; `hypermesh ping` measures the handshake round trip. Open: the signature is not yet bound to the QUIC session, and replay controls are an open gate. On this branch the Step 03 kernel gate drops this handshake when attached; STOQ sends no binding claim (PLAN.md).
- **Proof of State types** consolidated in hypermesh-lib and FALCON-signed `WireSignedProof` envelopes
- **TrustChain certificate issuance** (X.509, ECDSA via rcgen) with persistent revocation storage
- **Dashboards as chain assets**: IPC `dashboard.deploy` and `dashboard.list`

### In Development

- **Single-guest STOQ/XDP demonstration**: recorded 2026-11-20 ([docs/demos/stoq-xdp](docs/demos/stoq-xdp/README.md)); not reproduced on this branch. tools/demo_gate/stoq_guest/run.sh FAILED (deadline has elapsed, no stage reached) and the Aya qualification FAILED at the handshake, because the Step 03 kernel gate drops STOQ's claimless handshake (PLAN.md)
- **Gateway**: the HTTP/3 listener, `/health` and the onboarding page are wired into the binary; no recorded test starts the server (gateway/crate-status.toml), and `/health` always reports status healthy
- **Private offline installer** (`scripts/install/hypermesh-install.sh`), reproduced on Linux x86_64 GNU without starting a node; recorded 2026-11-19, not reproduced on this branch (root crate-status.toml: in development)
- **PoS magnitude guard** (`scripts/check-no-pos-magnitude.sh`): passes when run by hand; no workflow runs it (root crate-status.toml)
- **Asset transfer between two installations**: one asset resolved through network-scoped Catalog, authorized with contextual four-proof PoS and reconstructed byte-identical over STOQ between two independently installed IPv6 nodes. This is the next demonstration gate ([PLAN.md](PLAN.md))
- **Contextual authorization**: the authenticated authority producer from Catalog creator and delegation binding; the S2.2 scoped-grant and replay-table slices (947d9882, 7f504cb3, 6c52870d, 4e9d0d3b, 93a8b53a, d316f73d, b3a1e0cf) are merged on this branch; nothing outside tests constructs the authority or the replay table (PLAN.md Step 02)
- **Network sync between installations**: recorded working earlier in 2026, not reproduced since
- **File sharing and messaging**: built and tested in process; the CLI and daemon paths do not work end to end yet (see [What You Can Do](#what-you-can-do))
- **STOQ**: messages over 64 KB, eBPF/AF_XDP acceleration, the hybrid post-quantum key exchange
- **Catalog registry service, Caesar settlement, cross-network transfers, TrustChain federation and threshold signing**: built and unit-tested, not called by the shipped binaries
- **UI and language SDK data path**: the gateway cannot forward `/api/v1/*` requests yet
- **Public alpha** at trust.hypermesh.online: unverified since 2026-11-09
- **CI**: red at `012e30bd`; the port-collision and Clippy fixes are merged on this branch (47698752, 888d0503); no CI run on this branch is recorded, so CI is not shown green

### Remaining Work

- Multi-node E2E integration test suite
- Production security audit
- Reproducible locked builds (`Cargo.lock` is not tracked; CI uses a moving stable toolchain)
- Verified online installation: published release artifacts for each target, with a manifest
- UI unit tests (two Vitest files today; 25 Storybook stories exist)

---

## Contributing

- Files < 500 lines, functions < 50 lines, nesting < 3 levels
- No `.unwrap()` or `panic!()` in production code (checked by the local pre-commit hook, which is not tracked; see CONTRIBUTING.md)
- All shared types go in `hypermesh-lib` — no duplicate type definitions
- IPv6-only networking throughout
- BLAKE3 for all hashing (no SHA-256 except X.509 fingerprints)
- Update `crate-status.toml` when feature status changes, then run `./scripts/sync-status.sh`

See [CONTRIBUTING.md](CONTRIBUTING.md) for full guidelines.

## License

Business Source License 1.1 — See [LICENSE](LICENSE)
