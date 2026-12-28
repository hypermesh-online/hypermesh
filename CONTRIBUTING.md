# Contributing to HyperMesh

Thank you for your interest in contributing to the HyperMesh Web3 ecosystem. This document covers the development workflow, constraints, and expectations for contributions.

## Prerequisites

- **Rust**: Stable toolchain (`rustup default stable`); CI builds on stable and the code uses no nightly features
- **Node.js**: 20+ (for the `ui/` frontend, the `mobile/` shell and `sdk/typescript/`)
- **cargo-criterion**: For benchmarks (`cargo install cargo-criterion`)
- **Linux**: Required for eBPF features (kernel 5.15+)

## Building

```bash
# Check all crates compile
cargo check --workspace

# Run all tests
cargo test --workspace

# Release build
cargo build --workspace --release

# Lint (must pass with zero warnings)
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Code Style

- **Formatting**: `cargo fmt --all` using default rustfmt configuration
- **Linting**: `cargo clippy --workspace --all-targets --all-features -- -D warnings` must produce zero warnings
- **File size**: Maximum 500 lines per file. Split into modules if exceeded.
- **Function size**: Maximum 50 lines per function. Extract subfunctions if exceeded.
- **Nesting**: Maximum 3 levels of indentation. Abstract into functions or modules.
- **Naming**: Descriptive, self-documenting names. No cryptic abbreviations.
- **Error handling**: No silent failures. All errors must be handled or propagated.

## Pre-commit Hook

A pre-commit hook enforces production code safety. It lives in `.git/hooks/pre-commit`, is not tracked, and no script installs it, so a fresh clone does not have it:

- **Blocked**: `.unwrap()` and `panic!()` in production Rust code (exit code 1)
- **Warned**: `.expect()` in production code (non-blocking)
- **Excluded**: Files under `tests/` and `benches/` directories

For non-test code where you need a runtime assertion, use `.expect("descriptive reason")` instead of `.unwrap()`. For unreachable match arms in source files, use `unreachable!()` which is not blocked.

## Testing

```bash
# Test a specific crate
cargo test -p stoq
cargo test -p trustchain
cargo test -p catalog

# BlockMatrix: full --lib test suite may hang. Use module filters:
cargo test -p blockmatrix -- transfer::tests
cargo test -p blockmatrix -- verification::tests

# UI tests
cd ui/frontend && npm test
```

## Architecture Constraints

HyperMesh components are **system-level daemons** (similar to DHCP or DNS services), not containerized applications. The following are firm constraints:

- **No Docker, Kubernetes, or cloud-native PRs.** See `systemd/` for service unit files.
- **No HTTP/REST APIs.** Nodes communicate over the STOQ protocol (QUIC + eBPF). The only HTTP/3 listeners are the clearnet entry points: `gateway` and `trustchain-http3-server`.
- **IPv6 only.** No IPv4 support in the transport layer.
- **System-level deployment.** Components run as native processes managed by systemd.

## Cryptographic Constraints

All contributions must use the approved cryptographic primitives:

| Purpose | Algorithm | Notes |
|---------|-----------|-------|
| Signing | FALCON-1024 | TrustChain CA certs, STOQ handshake |
| Encryption | Kyber-1024 | Asset encryption via KEM + AES-GCM |
| Hashing | BLAKE3 | All content hashing |

**Exceptions**: SHA-256 is permitted only for X.509 certificate fingerprints and OCI image digests (standard compliance).

Do not introduce SHA-256, RSA, Ed25519, or other non-quantum-resistant primitives for new functionality.

## Workspace Structure

| Crate | Description |
|-------|-------------|
| `lib` | Shared types (canonical source of truth) |
| `base` | Substrate layer: sovereign addressing, link/carrier management |
| `blockmatrix` | Block-MATRIX node, asset system, blockchain |
| `stoq` | QUIC transport with eBPF integration |
| `trustchain` | FALCON-1024 certificate authority |
| `caesar` | EVP gold-gram protocol |
| `caesar-sdk` | UPI adapter traits for Caesar integration |
| `catalog` | Asset package registry and DHT distribution |
| `gateway` | HTTP/3 + STOQ dual-listener gateway |
| `ngauge` | Analytics, streaming metrics, marketplace |
| `hypermesh-ebpf` | XDP packet processing with AF_XDP |
| `hypermesh-sdk` | Rust SDK for the daemon |
| `hypermesh-ffi` | C FFI bindings for the SDK |
| `ui` | TypeScript/React frontend |

## Branch Naming

- `feature/<name>` -- New functionality
- `fix/<name>` -- Bug fixes
- `refactor/<name>` -- Code restructuring without behavior change

## Pull Request Process

1. Fork the repository
2. Create a branch from `main` using the naming convention above
3. Make your changes, ensuring all tests pass and clippy is clean
4. Submit a pull request against `main`
5. Provide a clear description of the change and its motivation
6. Link any related issues

## License

By contributing, you agree that your contributions will be licensed under the Business Source License 1.1 (BUSL-1.1), which becomes the Apache License 2.0 on the change date. See `LICENSE` for details.
