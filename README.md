# HyperMesh Core

A sovereign distributed computing platform with post-quantum cryptography, Block-MATRIX topology, and bilateral Proof of State authentication.

**14 workspace crates** (+ UI, desktop and mobile shells) | **1,137 Rust source files** | **295,663 lines of Rust** | **4,305 test functions** (counted, not a pass result) | **250 of 821 tracked features working**

---

## Run a Node

```bash
# Build (requires Rust + clang + lld)
git clone https://github.com/hypermesh-online/hypermesh.git
cd hypermesh
cargo build --release --target x86_64-unknown-linux-musl -p hypermesh-node --bin hypermesh

# Run — dials the public bootstrap node trust.hypermesh.online
./target/x86_64-unknown-linux-musl/release/hypermesh \
  --name yourname \
  --network-id trustnet-test \
  --stoq-port 9292 \
  --bootstrap "[::ffff:35.208.78.211]:9292" \
  connect public
```

The privacy mode is the `connect` argument (`public` by default) and overrides `--privacy`. Your node initializes its local BlockMatrix index, assesses hardware, registers its sovereign FALCON-1024 identity asset chain, connects via STOQ/QUIC, and attempts a bilateral Proof of State handshake with the bootstrap peer. If the OS hardware interface is unavailable, the genesis proof is built from fixed fallback values (`node/src/hardware.rs:66`). The public bootstrap node has not been verified reachable since 2026-11-09; see [Project Status](#project-status).

## What You Can Do

```bash
# Store a file (compress, encrypt in Private mode, shard, place on connected peers)
hypermesh store myfile.pdf

# Join a network through its gateway
hypermesh --gateway <host>:8443 connect public

# Resolve a peer
hypermesh dns resolve alice

# Ping a peer (bilateral PoS handshake RTT)
hypermesh ping alice

# View node status
hypermesh status

# Get a stored file back
hypermesh fetch <asset-id> -o <file>

# Share it with a connected peer, who accepts it and then fetches it
hypermesh share send <asset-id> --with <node-id>
hypermesh share inbox
hypermesh share accept <invite-id>

# Send a private message to a connected peer (there is no queue: it must be connected)
hypermesh message send --to <node-id> "hello"

# Publish a type, write a value of it, see where its shards went
hypermesh catalog publish Car --schema car.schema.json
hypermesh asset write Car my-car.json --privacy public --scope network

# Drop a peer; it stays out until you connect to it again
hypermesh peer disconnect <node-id>

# Register a name on this node
hypermesh dns register <name> --addr <ipv6>
```

Nodes on the same network tell each other of the assets they stored, by default. For a Private
asset a peer learns its id, owner, time of storage, shard hashes and shard positions, and the size
of your node's disk (it is part of the state proof). It does not learn the asset's name, contents
or key.

The recipient of a Private asset may use its key for 24 hours and then asks for a new one; change
that with `--valid-for`, or end it with `hypermesh share revoke`. See
[Post-Quantum Key Distribution](docs/PQKD.md).

`tests/e2e/run.sh <hypermesh-binary>` runs these against real daemons on one host, in about 40
seconds and without root. `tests/e2e/two_host.py <hypermesh-binary> <workdir>` runs them with every
node on a machine of its own: three throwaway VMs it boots itself (Linux with KVM), or hosts you name.
`tests/e2e/coverage.sh <report.lcov>` counts the lines the first of them runs.

To do the same from a Rust program, see [Writing Assets with the Rust SDK](docs/guides/SDK.md).

## Build Prerequisites

Requires **clang + lld** (not gcc). Configured in `.cargo/config.toml`.

| Required | Purpose |
|----------|---------|
| Rust (stable) | `rustup` — compiler toolchain |
| clang | C compiler + linker |
| lld | LLVM linker (`-fuse-ld=lld`) |
| pkg-config | Native dependency discovery |

**Not required**: gcc, openssl/libssl, cmake, Docker. The post-quantum crates (`pqcrypto-falcon`, `pqcrypto-kyber`), `ring` and `aws-lc-sys` compile their bundled C with clang.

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
| [stoq](stoq/) | QUIC/IPv6 transport with the Proof of State handshake; eBPF acceleration optional; STOQ sends no binding claim, so the kernel packet filter, off by default, keeps other nodes out when `--kernel-filter` turns it on |
| [hypermesh-ebpf](hypermesh-ebpf/) | Kernel-level XDP packet processing; the IPv6/UDP 9292 binding gate and its Rust admission lifecycle are qualified in a guest kernel only and called by nothing in stoq or blockmatrix; AF_XDP path in development |
| [trustchain](trustchain/) | Certificate authority (X.509 signed with ECDSA via rcgen), DNS, FALCON-1024 identity and proof signing; threshold signing, federation and OCSP/CRL propagation in development |
| [node](node/) | The `hypermesh` program: puts the crates of this table together; start-up and command line |
| [blockmatrix](blockmatrix/) | Block-MATRIX library — topology, assets, pipeline, blockchain, peers, IPC |
| [catalog](catalog/) | The types that assets are of, and packages, kept on each node's chain ([guide](docs/guides/PRIVATE_CATALOG.md)); DHT and `catalog-server` are not live |
| [caesar](caesar/) | Payments between nodes through their owners' own providers, and the prices they show ([guide](docs/guides/PAYMENTS.md)); holds nothing. The earlier packet protocol is library code nothing calls |
| [caesar-sdk](caesar-sdk/) | What a payment provider has to answer, the sandbox, and providers that are programs |
| [gateway](gateway/) | HTTP/3 gateway: lets nodes into its network, passes lookups on to TrustChain, onboarding page and `/health`, limits what a caller may ask; domain routing and load balancing are library code the binary does not call |
| [ngauge](ngauge/) | Reed-Solomon sharding for the store path, DMS placement decisions, how busy nodes are; analytics and marketplace not on a live path |
| [hypermesh-sdk](hypermesh-sdk/) | Rust SDK: write assets, send them into the matrix, control who sees them ([guide](docs/guides/SDK.md)) |
| [hypermesh-ffi](hypermesh-ffi/) | C FFI bindings for cross-language integration |
| [ui](ui/) | React 19 dashboard: components call `/api/v1/*`, which nothing in this checkout answers end to end (see `ui/crate-status.toml`) |

> There is no ready-made provider for a bank, card processor or wallet yet. An owner can name a program of their own ([guide](docs/guides/PAYMENTS.md)).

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
| Kyber-1024 (round 3) | Encryption (Private assets at rest, messages) |
| ML-KEM-1024 | Handing over the key of a shared asset, with a one-time key ([docs/PQKD.md](docs/PQKD.md)) |
| X25519MLKEM768 | The only key exchange STOQ accepts. The HTTP/3 servers prefer it and still accept classical ones from browsers |
| BLAKE3 | All content hashing |
| ECDSA P-256 (not post-quantum) | X.509 certificate signatures from the TrustChain CA (rcgen) |

### P2P File Sharing

Files are sharded with Reed-Solomon and placed on peers; in Private mode they are encrypted with Kyber-1024 first. A share invitation is a FALCON-1024 signed envelope containing the shard map, and no key. On accepting, the recipient asks the owner for the key with a one-time ML-KEM-1024 key, and holds it only while it is valid. A peer message may be up to 16 MiB.

### Private Messaging

The `DirectMessage` type carries a Kyber-1024 encrypted body, a FALCON-1024 signature and threading via `reply_to`. `hypermesh message send` delivers to a connected peer, which checks sender, recipient and signature and acknowledges. There is no queue for a peer that is away, and no forward secrecy: messages are encrypted to the recipient's long-term key.

### Distributed CA

TrustChain issues X.509 certificates signed with ECDSA through rcgen (`trustchain/src/ca/trustchain_ca.rs:634`). Shamir secret sharing (3-of-5) for splitting a FALCON-1024 key, federation key-share storage, and CRL/OCSP propagation across federated CAs are built and unit-tested, but the shipped daemon sets its federation manager and threshold coordinator to `None`, so certificate requests are always self-signed.

### Measurements

Every node measures its processor, memory and the storage it lends, and tells its linked peers every half minute, with noise from NGauge's privacy filter; an anonymous node tells nobody. A peer that has no room left is asked last to keep a shard. Nothing a peer says of itself changes how far it is trusted. `hypermesh n-gauge capacity` and `traffic` show the figures; a gateway beside a public node streams that node's own (`/api/v1/ngauge/stream`).

Demand for shards is counted (SwarmDemandTracker → SwarmAnalytics, every 10 s) and read by the replication loop every 30 s; the count never decays, so it grows with time and not with demand.

---

## Deployment

### Static Binary (musl)

```bash
cargo build --release --target x86_64-unknown-linux-musl -p hypermesh-node --bin hypermesh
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

> Source of truth: each crate's `crate-status.toml`, generated into `scripts/output/status.ts` by `./scripts/sync-status.sh`. As of 2026-12-28, 250 of 821 tracked features are working: 96 are shown by separate daemon processes on one host (the beta gate, PLAN.md), the rest at component level, none on a deployed host; the rest are in development or planned. The public status board reads the generated file from the `main` branch.

### What Works

Evidence level is component unless stated. Items the status record keeps in development are listed under In Development.

- **Node bootstrap**: genesis with a FALCON-1024 identity asset chain, durable block persistence (fail-closed write-through), authenticated per-asset lineage with local indices
- **Store, fetch, share and message** (integrated: two daemon processes on one host, `tests/e2e/run.sh`): `hypermesh store` compresses, encrypts Private assets, erasure-codes them and spreads shards to connected peers; `fetch` rebuilds the exact bytes from any `k` shards; `share` and `message` deliver to a connected peer, which checks the sender and signature and acknowledges
- **STOQ over QUIC/IPv6** with the bilateral FALCON-1024 Proof of State handshake and peer-session isolation; `hypermesh ping` measures the handshake round trip. The connection is keyed by X25519MLKEM768 only, and the handshake signature covers that TLS session, so it cannot be relayed (checked against a running node with OpenSSL, `tests/e2e/run.sh`). On this branch the Step 03 kernel gate drops this handshake when attached; STOQ sends no binding claim (PLAN.md).
- **Asset sync** (integrated, same gate): a connected peer and a late joiner learn of a stored asset, and of nothing else the node recorded; the asset stays available from a peer while its owner is away
- **Post-quantum key distribution** (integrated, same gate): a shared key is handed over, expires, is renewed, and is refused once revoked
- **Types and typed assets** (integrated, same gate): system types on every node's chain, published types known to peers, values held to their type, private or public and network or device-only per asset
- **Peer controls and joining through a gateway** (integrated, same gate): drop and reconnect peers while running; a node given only a gateway joins, and connects only to the node the gateway named
- **Rust SDK** (integrated, same gate): its two examples run against two nodes
- **Proof of State types** consolidated in hypermesh-lib and FALCON-signed `WireSignedProof` envelopes
- **TrustChain certificate issuance** (X.509, ECDSA via rcgen) with persistent revocation storage
- **Dashboards as chain assets**: IPC `dashboard.deploy` and `dashboard.list`

### In Development

- **Single-guest STOQ/XDP demonstration**: recorded 2026-11-20 ([docs/demos/stoq-xdp](docs/demos/stoq-xdp/README.md)); not reproduced on this branch. tools/demo_gate/stoq_guest/run.sh FAILED (deadline has elapsed, no stage reached) and the Aya qualification FAILED at the handshake, because the Step 03 kernel gate drops STOQ's claimless handshake (PLAN.md)
- **Gateway**: requests that change something need authentication first, and only TrustChain speaks HTTP/3 behind it
- **Private offline installer** (`scripts/install/hypermesh-install.sh`), reproduced on Linux x86_64 GNU without starting a node; recorded 2026-11-19, not reproduced on this branch (root crate-status.toml: in development)
- **PoS magnitude guard** (`scripts/check-no-pos-magnitude.sh`): passes when run by hand; no workflow runs it (root crate-status.toml)
- **Asset transfer between two installations**: one asset resolved through network-scoped Catalog, authorized with contextual four-proof PoS and reconstructed byte-identical over STOQ between two independently installed IPv6 nodes. This is the next demonstration gate ([PLAN.md](PLAN.md))
- **Contextual authorization**: the authenticated authority producer from Catalog creator and delegation binding; the S2.2 scoped-grant and replay-table slices (947d9882, 7f504cb3, 6c52870d, 4e9d0d3b, 93a8b53a, d316f73d, b3a1e0cf) are merged on this branch; nothing outside tests constructs the authority or the replay table (PLAN.md Step 02)
- **Network sync between installations**: nodes present their asset chains to each other by default (integrated on one host, `tests/e2e/run.sh`, between three VMs with their own kernels, and between a home machine and a cloud machine over the public internet, all 12 scenarios in both modes, 2026-12-28, `tests/e2e/two_host.py`)
- **STOQ**: eBPF/AF_XDP acceleration
- **Cross-network transfers, TrustChain federation and threshold signing**: built and unit-tested, not called by the shipped binaries
- **UI and language SDK data path**: nothing behind the gateway answers `/api/v1/*` except TrustChain
- **Public alpha** at trust.hypermesh.online: unverified since 2026-11-09
- **CI**: red at `012e30bd`. On this branch the commands of `ci.yml` for formatting, lints, tests, doc tests and the gate pass by hand (2026-12-28); no CI run on GitHub is recorded, so CI is not shown green

### Remaining Work

- Multi-node E2E integration test suite
- Production security audit
- Reproducible locked builds (`Cargo.lock` is tracked; CI still uses a moving stable toolchain)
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

Business Source License 1.1; it becomes the Apache License 2.0 on February 16, 2030. See [LICENSE](LICENSE)
