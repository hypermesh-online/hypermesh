# BlockMatrix Node Bootstrap Architecture

## Critical Fix: Unified TrustChain + BlockMatrix Bootstrap

**Date**: 2026-01-24
**Status**: ✅ Implemented and Tested

## The Problem (Old Architecture - WRONG)

### Incorrect Separation
The old architecture treated TrustChain and BlockMatrix as **separate components**:

1. **Separate Bootstrap Files**:
   - `/trustchain/src/bin/trustchain_bootstrap.rs` - Standalone TrustChain binary
   - `/trustchain/src/dns/bootstrap.rs` - Separate DNS bootstrap
   - `/blockmatrix/src/integration/bootstrap.rs` - Multi-phase orchestrator

2. **Circular Dependency Issue**:
   - TrustChain needed BlockMatrix for asset storage
   - BlockMatrix needed TrustChain for certificates
   - Bootstrap required external DNS (8.8.8.8) as dependency

3. **Missing Self-Sufficiency**:
   - Nodes couldn't start without network infrastructure
   - No localhost-only operation
   - Required external trust anchors

## The Solution (New Architecture - CORRECT)

### One Unified System

**TrustChain and BlockMatrix are NOT separate - they're ONE SYSTEM.**

Every node starts with **complete self-sufficiency**:

### 1. Unique Genesis Block & Device Identity Asset (Starts IMMEDIATELY on Boot)
```rust
// Each node creates its own genesis block IMMEDIATELY on startup
let genesis_block = Block::genesis(node_coordinate);
// Genesis hash is UNIQUE per node (includes node coordinates)
// Genesis registers the node's sovereign Device Identity asset chain
```

**Key Points**:
- **Storage container & local index start IMMEDIATELY when node boots** - no network required
- **Assets have blockchains, not nodes (`node ≡ asset ≡ index`)**: Nodes maintain BlockMatrix indices that they cache, validate, and sign
- Genesis block registers the node's initial Device Identity asset chain
- No global consensus or merkle consolidation across nodes
- Genesis block includes node's matrix position (x,y,z)
- Hash is unique due to coordinate embedding
- **Node is fully functional from moment of creation**

### 2. Self-Signed Localhost Certificate
```rust
let localhost_cert = LocalhostCertificate {
    subject: "localhost",
    issuer: "self",
    is_self_signed: true,
    // certificate_data is a fixed placeholder byte string today (generate_fresh_certificate).
    // The QUIC/TLS certificate is a separate rcgen X.509 cert issued by the STOQ transport
    // (FALCON is not usable for X.509 cert signing); QUIC key exchange comes from the
    // rustls ring provider, so no X25519MLKEM768 hybrid group is negotiated
};
```

**Key Points**:
- No external CA required for bootstrap
- Localhost communication always works
- Node is self-sufficient from moment of creation
- QUIC key exchange is not post-quantum today: STOQ installs the rustls `ring` provider (`stoq/src/transport/manager/constructors.rs:35`), which offers no X25519MLKEM768 group, although the workspace enables the rustls `aws_lc_rs` and `prefer-post-quantum` features
- Certificate signing awaits upstream TLS spec for post-quantum signature algorithms

### 3. DNS Initialized with Localhost
```rust
let dns = DnsResolver::new();
dns.register("localhost".to_string(), IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1])).await; // ::1
```

**Key Points**:
- Every node is its OWN DNS provider first
- No upstream dependency (no 8.8.8.8)
- Bootstrap independently, THEN choose network registration

### 4. Privacy Modes Control Network Participation

```rust
// hypermesh_lib::PrivacyMode, re-exported as blockmatrix::bootstrap::PrivacyMode
pub struct PrivacyMode {
    pub scope: AccessScope, // Bounded | Unbounded
    pub tracked: bool,
}

impl PrivacyMode {
    /// Private: bounded scope, tracked (bootstrap default, localhost only)
    pub const PRIVATE: Self = Self { scope: AccessScope::Bounded, tracked: true };

    /// Anonymous: unbounded scope, untracked
    pub const ANONYMOUS: Self = Self { scope: AccessScope::Unbounded, tracked: false };

    /// Public: unbounded scope, tracked
    pub const PUBLIC: Self = Self { scope: AccessScope::Unbounded, tracked: true };
}
```

**Network Participation is OPTIONAL**:
- Default: `Private` mode (localhost only, no network)
- Anonymous: Ephemeral connections, no DNS registration
- P2P: not a separate mode; the CLI's P2P privacy option (`PrivacyModeArg::P2P`) maps to `Private`
- Public: DNS-as-Asset via `trust.hypermesh.online` gateway, full state proof, maximum CAESAR rewards

**User-Owned Networks**:
- Users can run multiple nodes/devices indexing the same sovereign assets
- Private federated system across personal devices
- Complete isolation from global network
- Example: HyperMesh dashboard + all user devices indexing the same asset chains

**Privacy Flexibility**:
- Network transport layer INDEPENDENT from asset lineage state proofs
- Private asset indexing CAN use Anonymous network transport (maximum security)
- Any combination possible (Private asset index + Anonymous transport, etc.)

## Implementation Details

### Bootstrap Module Location
**`/blockmatrix/src/bootstrap/mod.rs`**

This module is **inside BlockMatrix**, not a separate component.

### Core Bootstrap Flow

```rust
// 1. Initialize node with self-sufficient bootstrap
let bootstrap = NodeBootstrap::initialize(node_coordinate).await?;

// 2. Verify self-sufficiency
bootstrap.verify_self_sufficient().await?;

// 3. Node is now fully operational (localhost only)
// Genesis: ✓
// Certificate: ✓ (self-signed localhost)
// DNS: ✓ (localhost → ::1)
// Blockchain: ✓ (genesis block)

// 4. Optionally transition to network mode
bootstrap.set_privacy_mode(PrivacyMode::PUBLIC).await?;
// Today this only records the mode: register_with_network() is a stub that logs
// "Network registration not yet implemented". Planned (see Next Steps):
// - Registers DNS as blockchain asset (requires 4 proofs)
// - Connects to network head
// - Enables state proof participation
// - Starts earning CAESAR rewards
```

### DNS-as-Asset (Public Mode Only)

DNS registration is a **blockchain asset** requiring:

- **PoSpace (WHERE)**: Node's matrix position + storage commitment
- **PoStake (WHO)**: Ownership of the name (authorization, not a staked amount)
- **PoWork (WHAT)**: Computational proof of registration work
- **PoTime (WHEN)**: Temporal ordering, prevents replay attacks

**Current code**: the `Public` transition does not register anything yet, and the existing DNS write paths (`hypermesh dns register` with no daemon running, and `--name` self-registration at `connect`) write the DNS asset block to the local chain in any privacy mode, so the Public-only rule is not enforced.

## Binary Usage

### Running a Node

```bash
# Start the node in the foreground at its identity-derived matrix cell, Private mode
cargo run -p blockmatrix --bin hypermesh -- connect private --foreground

# Start node at custom position (overrides the derived cell)
cargo run -p blockmatrix --bin hypermesh -- -x 5 -y 10 -z 15 connect private --foreground

# Start in Public mode (network participation)
cargo run -p blockmatrix --bin hypermesh -- connect public --foreground

# Check node status
cargo run -p blockmatrix --bin hypermesh -- status

# Transition privacy mode (in-process only: a running daemon does not register
# the set_privacy IPC method this command calls)
cargo run -p blockmatrix --bin hypermesh -- set-privacy anonymous
```

### Example Output (from the original 2026-01-24 write-up; current log wording differs)

```
INFO Initializing BlockMatrix node at (5, 10, 15)
INFO Created genesis block: 5a81de259ab0a03efaf3f5c81810deac793b80a7709cbc52f47af1f35bc6e9e5
INFO Generated self-signed localhost certificate
INFO DNS initialized with localhost → ::1
INFO Node bootstrap complete - running in Private mode (localhost only)
INFO === Node Bootstrap Complete ===
INFO Genesis Block: 5a81de259ab0a03efaf3f5c81810deac793b80a7709cbc52f47af1f35bc6e9e5
INFO Certificate: localhost (self-signed)
INFO Privacy Mode: Private
INFO DNS: localhost → ::1
```

## Testing

`src/bootstrap/mod.rs` now holds 8 test functions. The run below is from the original 2026-01-24 write-up, when there were 4:

```bash
cargo test --lib bootstrap::tests

running 4 tests
test bootstrap::tests::test_unique_genesis_per_node ... ok
test bootstrap::tests::test_privacy_mode_transitions ... ok
test bootstrap::tests::test_node_bootstrap_initialization ... ok
test bootstrap::tests::test_node_self_sufficiency ... ok

test result: ok. 4 passed; 0 failed
```

## Architectural Decisions

### ✅ Correct Decisions Made

1. **TrustChain linked into the BlockMatrix node**: the `trustchain` crate is a library dependency of `blockmatrix`, not a separately bootstrapped component
2. **Node-as-DNS-Provider First**: Self-sufficient before network
3. **Assets Have Blockchains, Nodes Have Indices (`node ≡ asset ≡ index`)**: Nodes maintain BlockMatrix indices, not monolithic blockchains
4. **Self-Signed Localhost**: No external CA dependency
5. **Privacy Modes**: Network participation is OPTIONAL
6. **DNS-as-Asset**: Sovereign asset registration in Public mode

### ❌ Wrong Approaches Removed

1. **Separate TrustChain Bootstrap**: no longer part of node startup (`/trustchain/src/bin/trustchain_bootstrap.rs` and its `trustchain-bootstrap` bin target still exist in the trustchain crate)
2. **Separate DNS Bootstrap**: Unified into node bootstrap
3. **Multi-Phase Orchestrator**: Simplified to single unified init
4. **External DNS Dependency**: Each node is its own DNS provider
5. **Global Consensus / Shared Chains**: Eliminated; state simply is what it is

## Next Steps

### Immediate (Not Yet Implemented)
- [ ] Implement network registration for Public mode
- [ ] DNS-as-Asset registration & lineage verification on the Public transition (manual registration exists: `hypermesh dns register` with no daemon running, and `--name` at `connect`)
- [x] STOQ connection establishment for ephemeral modes (`connect` builds the transport in `src/bin/node/commands/node_transport.rs`)
- [ ] Peer discovery for P2P mode

### Future Features
- [ ] Certificate upgrade from self-signed to TrustChain CA
- [ ] Multi-network participation (single node, multiple networks)
- [ ] CAESAR reward distribution
- [ ] Byzantine fault detection in Public mode

## Key Files

- **Bootstrap Module**: `/blockmatrix/src/bootstrap/mod.rs`
- **Node Binary**: `/blockmatrix/src/bin/node/main.rs` (binary name `hypermesh`)
- **Genesis Block**: `/blockmatrix/src/blockchain/block.rs` (`Block::genesis()`)
- **BlockMatrix Storage & Index**: `/blockmatrix/src/blockchain/chain.rs` (`NodeBlockchain::new()`)
- **Asset Lineage**: `/blockmatrix/src/blockchain/lineage.rs` (`AssetLineage`)

## Summary

**Every node starts self-sufficient with:**
1. Unique genesis block registering Device Identity asset chain
2. BlockMatrix index initialized for asset verification & signing
3. Self-signed localhost certificate
4. DNS resolver (localhost → ::1)
5. Private mode (no network)

**Network participation is OPTIONAL:**
- Transition to Anonymous/Public modes as needed
- DNS-as-Asset registration intended for Public mode only (not enforced in code today)
- CAESAR rewards only in Public mode

**TrustChain + BlockMatrix = ONE SYSTEM:**
- No circular dependencies
- No external bootstrap requirements
- Complete node sovereignty from genesis
