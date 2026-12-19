# Substrate (`base`) — Implementation Contract

> Canonical architecture: **`../papers/SUBSTRATE.md`** (the authority). This document is
> the engineer-facing contract: trait shapes, the adapter registry, the address
> mapping, and the exact STOQ integration targets. Where the two differ, the
> whitepaper wins.

## What this crate is

The **Substrate** is the network layer beneath the kernel. It produces the address,
interface, and reachability that STOQ today assumes already exist. Requirement:
**R16** (link-sovereign interface management), `../papers/HYPERMESH.md` §3. R15 (sovereign
self-assigned addressing) was withdrawn (`../CLAUDE.md`, R15); the address derivation below is
implemented behavior, not a requirement.

**Current state: partly implemented.** Address derivation, the sysfs backend and
interface selection are implemented; the netlink backend is implemented but feature-gated
off; `radio_mesh` and `windows` return `SubstrateError::Unsupported`.

## Layering (hard rule)

- `base` depends ONLY on `hypermesh-lib` (+ leaf deps). Verify with
  `cargo tree -p base` — it must show no `stoq`, `trustchain`, or `blockmatrix`.
- STOQ does NOT depend on `base`. The **node binary** constructs the `Substrate` and
  injects resolved values into `TransportConfig`. The Substrate stays strictly below
  transport.
- Address derivation consumes `hypermesh_lib::NodeId`, NOT `trustchain::FalconIdentity`
  (avoids a cycle).

## Traits (`src/substrate.rs`)

```rust
trait Substrate {
    async fn local_address(&self, node_id: &NodeId) -> SubstrateResult<Ipv6Addr>; // R15
    async fn reachability(&self) -> SubstrateResult<Reachability>;                 // R15
    async fn active_interface(&self) -> SubstrateResult<InterfaceId>;              // R16
    async fn watch_links(&self) -> SubstrateResult<BoxStream<'static, LinkEvent>>; // R16
}

trait SubstrateAdapter {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> SubstrateCapabilities;
    async fn enumerate_interfaces(&self) -> SubstrateResult<Vec<InterfaceId>>;
    async fn carrier_state(&self, iface: &InterfaceId) -> SubstrateResult<LinkState>;
    async fn assign_address(&self, iface: &InterfaceId, addr: InterfaceAddress) -> SubstrateResult<()>;
    async fn detect_reachability(&self) -> SubstrateResult<Reachability>;
}
```

`SubstrateCapabilities { enumerate, carrier, assign_address, watch, reachability }` —
each adapter advertises what it can do; the registry selects the highest-capability
backend that satisfies a predicate (`src/adapters/mod.rs`).

## Address mapping (`src/address.rs`, R15)

```
  bits   0..32   fd48:4d00          fixed ULA prefix (HYPERMESH_PREFIX, R1)
  bits  32..80   cell x, y, z       three big-endian i16 from derive_cell(node_id)
  bits  80..124  fingerprint        first 44 bits of BLAKE3("hypermesh-node-address-v1" || node_id)
  bits 124..128  shard index        0 (whole node)
```

`derive_cell(node_id: &str) -> (i16, i16, i16)` and
`derive_address(node_id: &str) -> Ipv6Addr`, built with `hypermesh_lib::AssetAddress::new`.
Pure functions of the node id (`NodeId = BLAKE3(falcon_pubkey)`, passed as hex), so any
peer can recompute them; there is no separate `verify_address` function and no subnet
field. Both are implemented and unit-tested.

## Adapters (`src/adapters/`)

| Module | Capabilities | Status |
|---|---|---|
| `rtnetlink_linux` (feature `rtnetlink-backend`) | enumerate, carrier, assign_address, watch | implemented; `detect_reachability` returns `Unsupported`; off by default |
| `sysfs_fallback` | enumerate + carrier (read-only) | implemented; `assign_address` and `detect_reachability` return `Unsupported` |
| `radio_mesh` | none (Substrate.c R&D) | stub, `Unsupported` |
| `windows` | none (future) | stub, `Unsupported` |

`SubstrateAdapterRegistry::with_defaults()` registers them most-capable-first;
`select(predicate)` / `enumerator()` / `address_assigner()` pick a backend.

## STOQ integration targets (interface selection wired; address and reachability not)

| STOQ location | After |
|---|---|
| `stoq/src/transport/config.rs:109` `bind_address` | `Substrate::local_address(node_id)` (not wired) |
| `stoq/src/transport/config.rs:187` `public_ipv6` | `Substrate::reachability()` (not wired) |
| `stoq/src/transport/config.rs:175` `interface` | `Substrate::active_interface()` (wired; used unless `ebpf_interface`, `config.rs:165`, is set) |
| `stoq/src/transport/manager/kernel_acceleration.rs:27` `detect_outbound_interface()` | kept as the fallback when no interface is injected |

Wiring happens at the node binary (`blockmatrix/src/bin/node/commands/node_transport.rs`),
which constructs the Substrate and passes the selected interface name into
`TransportConfig.interface` when the STOQ listener is not bound to loopback.

## Features

- `default = []` — the default build has no netlink deps on any platform.
- `rtnetlink-backend` — compiles `rtnetlink_linux`, pulls `rtnetlink` +
  `netlink-packet-route`. **Before enabling in Phase 1: verify musl-buildability**
  (deploy target builds musl static-pie — `core/CLAUDE.md`).

## Build / verify

```
cargo build -p base                          # default features
cargo build -p base --features rtnetlink-backend
cargo tree -p base | grep -E 'stoq|trustchain|blockmatrix'   # must be empty
```
