# HyperMesh eBPF

Unified eBPF intelligence layer -- the single source of truth for all eBPF code in the HyperMesh ecosystem. It holds the XDP program, the AF_XDP sockets and the policy maps meant to enforce Proof of State, asset hash verification, matrix routing, and privacy policies at kernel level. On the shipped binary the XDP program attach and AF_XDP socket creation are reached; policy enforcement and AF_XDP traffic are not live, and no latency has been measured (see `crate-status.toml`). The shipped XDP program default-denies IPv6/UDP 9292 unless a binding is admitted (see Kernel binding gate below); nothing admits one yet, so in the guest runs attaching it drops the STOQ handshake (both STOQ guest qualifications FAILED).

**Status**: alpha, switched off in the beta: STOQ sends no binding claim, so the filter would keep every other node out. Notes on single features in [crate-status.toml](crate-status.toml).

## Architecture

```
+-----------------------------------------------+
|   HyperMesh Application                       |
|   - Defines validation POLICIES                |
|   - Matrix topology, blockchain               |
|   - Proof of State semantics                  |
+------------------------+-----------------------+
                         | Policy Configuration
                         v
+-----------------------------------------------+
|   hypermesh-ebpf (THIS CRATE)                  |
|   - Enforces policies at kernel level          |
|   - Packet filtering with PoS validation       |
|   - Asset hash verification (BLAKE3)           |
|   - Matrix routing compliance                  |
+------------------------+-----------------------+
                         | Extension Headers
                         v
+-----------------------------------------------+
|   STOQ Protocol                                |
|   - Generic transport (like TCP/TLS)           |
|   - Carries extension headers                  |
|   - NO knowledge of HyperMesh semantics        |
+-----------------------------------------------+
```

**Consumer pattern**: STOQ is a thin consumer (`StoqEbpfTransport` in `stoq/src/transport/ebpf.rs`, 476 lines with its two validators and tests). BlockMatrix is a configurator (policy setter). This crate is the single source of truth.

## Key Components

### HyperMeshEbpf Orchestrator
Central API for eBPF lifecycle management:
- `attach_xdp()` -- attach to network interface
- `create_af_xdp_socket()` -- AF_XDP socket setup
- `set_privacy_tier()` / `set_routing_rule()` / `register_asset_hash()` -- policy control
- Capability detection and state management

### Three-Path Graceful Degradation
1. **Full**: eBPF + AF_XDP (kernel-level filtering + AF_XDP socket I/O)
2. **Partial**: eBPF without AF_XDP (kernel filtering, userspace I/O)
3. **Userspace**: No kernel attachment (pure userspace validation)

### PacketDecision Routing
- `Pass` -- deliver to local stack (XDP_PASS)
- `Redirect { socket_index }` -- to AF_XDP socket for STOQ consumption
- `Forward { next_hop }` -- XDP_TX to matrix neighbor node
- `Drop { reason }` -- reject

The userspace `validate_packet` returns only `Pass` or `Drop`; redirect and forward exist only as verdicts in the kernel program.

### AF_XDP Zero-Copy I/O
AF_XDP sockets via direct libc syscalls (packets are copied in and out of UMEM, and the bind does not request zero-copy mode):
- mmap UMEM allocation
- 4-ring setup (fill/completion/rx/tx)
- Frame allocator with batch operations
- Multi-queue load balancing (RoundRobin/LeastLoaded/FlowHash)
- Drop-based cleanup

No userspace code registers the socket in the XDP program's `xsk_map`, so a socket receives nothing yet, and frames are sent exactly as the caller passes them (no Ethernet/IPv6/UDP header is added).

### C Kernel XDP Program (`hypermesh_xdp.c`, 812 lines)
- 12 BPF maps (connection, stats, filter, policy, PoS cache, asset hash, xsk, routing, PoS config, and the binding gate's `hm_binding_map`, `hm_bootstrap` and `hm_gate_stats` from `programs/hm_binding.h`)
- HyperMesh extension header parsing (magic `0x484D`)
- Structural PoS validation (algorithm indicator, TTL-based cache; no difficulty check)
- Full crypto (FALCON-1024/Ed25519/ECDSA) deferred to userspace

### Kernel binding gate (IPv6/UDP 9292) and `BindingGate`
- Step 03: a packet to 9292 carrying a claim (header type 0x05) passes only when the claim is in conjugate equilibrium with the bound state for its session, commitment, direction and epoch; a claim with no binding is dropped; claimless packets spend a bootstrap budget that defaults to 0 and reach the local stack only; IPv6 extension headers are walked. IPv4 is not gated.
- Step 04: `BindingGate` verifies the attachment in the kernel (loss is sticky and fails closed), admits, replaces and revokes bindings with a CLOCK_MONOTONIC deadline the kernel checks.
- Evidence is guest-run only. This validates a binding; it is not authentication. Nothing in `stoq` or `blockmatrix` calls `xdp_binding_gate()` or `BindingGate`, STOQ sends no claim, and a detached program leaves 9292 open. Both STOQ guest qualifications FAILED (`../PLAN.md`, `../stoq/PLAN.md`).

### HyperMesh Extension Headers
- **Proof of State** (0x1000): WHO/WHAT/WHEN/WHERE state proofs
- **Asset Hash** (0x1001): BLAKE3 content integrity
- **Matrix Routing** (0x1002): Topology-aware routing paths (IPv6 + matrix position)
- **Privacy Tier** (0x1003): Access control enforcement

### Validation Hooks
- STOQ registers `CertificateValidator` + `PacketValidator`
- No crate registers an `ExtensionValidator`
- All registered via `set_validation_hooks()`; no code invokes the registered hooks yet

### Policy Sync
`XdpManager::sync_policies_to_bpf()` writes each `ValidationPolicy` as the 16-byte little-endian C struct `policy_value` (4 x u32) when XDP is attached. `PolicyManager::sync_to_kernel()` only checks a 32-byte layout and writes nothing.

### Hardware Offload
- Driver detection (mlx5_core/nfp/bnxt_en)
- `OffloadPolicy`: Disabled | Opportunistic | Required
- Automatic fallback to native XDP

## Features

- **`default`**: Userspace validation only (no kernel attachment)
- **`kernel-attach`**: Real eBPF program loading via aya/libc (requires CAP_NET_ADMIN)
- **`ebpf-loader`**: C program compilation via build.rs

## Requirements

- Linux kernel 4.18+ (AF_XDP support)
- CAP_NET_ADMIN capability (eBPF attachment); the guest-qualified Aya loader also needs CAP_BPF and CAP_PERFMON and refuses to load without CAP_PERFMON
- clang and the libbpf headers (`bpf/bpf_helpers.h`) to compile the C programs under `ebpf-loader`; the loader itself is aya and links no libbpf

## Quick Start

```bash
cargo build -p hypermesh-ebpf --release
cargo test -p hypermesh-ebpf
```

## License

Business Source License 1.1
