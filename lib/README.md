# HyperMesh Shared Library (`hypermesh-lib`)

Canonical shared types for the HyperMesh ecosystem. Every workspace crate except `hypermesh-sdk` depends on this library as the single source of truth for identifiers, enums, and cross-cutting type definitions.

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

## Core Types

### Identifiers (`types.rs`)
- `NodeId([u8; 32])` -- node identifier: BLAKE3 hash of the node's FALCON-1024 public key
- `AssetId(String)` -- blockchain-registered universal asset identifier
- `NetworkId([u8; 16])` -- 128-bit network identifier
- `ContentHash([u8; 32])` -- 256-bit BLAKE3 digest
- `AssetAddress([u8; 16])` -- IPv6 asset address (`fd48:4d00` prefix, matrix coords, content fingerprint, shard sub-addressing)

### Enums (`types.rs`)
- `BlockchainScope` -- binary: `Device` (local-only, always running) | `Network` (synchronized via reflector/swarm)
- `ProofType` -- `Space` | `Stake` | `Work` | `Time`
- `PipelineStage` -- asset processing pipeline stages

### Privacy (`types.rs`)
- `PrivacyMode` -- struct with 2 axes: `scope: AccessScope` + `tracked: bool`
- `AccessScope` -- `Bounded` | `Unbounded`
- Three canonical presets: `ANONYMOUS` (Unbounded, untracked), `PRIVATE` (Bounded, tracked), `PUBLIC` (Unbounded, tracked)

### Asset System (`asset.rs`)
- `SystemAssetKind` -- 15 variants: `Cpu`, `Gpu`, `Memory`, `Storage`, `Network`, `Container`, `Economic`, `Blockchain`, `Dns`, `Transmission`, `Dashboard`, `Identity`, `KeyRotation`, `Invitation`, `Message`
- `AssetMetadata` -- common metadata for all assets
- `BaseState` / `AssetStatusTrait` -- asset lifecycle states
- `AssetAdapter` -- trait for specialized asset handling (three-pillar system)

### state proofs (`proof.rs`)
- `SpaceProof`, `StakeProof`, `WorkProof`, `TimeProof` -- individual proof structs
- `StateProof` -- combined four-proof validation (WHERE/WHO/WHAT/WHEN)
- `Validatable` trait -- shared validation interface

### Economic Types (`economic.rs`)
- `PacketId`, `GoldGrams`, `MarketTier`, `PacketState`, `DemurrageRate` -- Caesar EVP types

### Position (`types.rs`)
- `MatrixPosition` -- (x, y, z) coordinate in the Block-MATRIX topology

## Usage

```rust
use hypermesh_lib::{
    AssetId, NodeId, ContentHash, NetworkId,
    PrivacyMode, BlockchainScope, ProofType,
    MatrixPosition, AssetAddress,
};
use hypermesh_lib::asset::SystemAssetKind;
use hypermesh_lib::proof::StateProof;

// Identifiers
let node = NodeId::from_bytes([0u8; 32]);
let asset = AssetId::from("asset-001");

// Privacy (struct, not enum -- use constants)
let mode = PrivacyMode::ANONYMOUS;

// Blockchain scope (binary)
let scope = BlockchainScope::Device;
```

## Architecture

This library has zero dependencies on other HyperMesh crates and serves as the foundation layer:

```
hypermesh-lib (this crate)
    |- Identifiers    (NodeId, AssetId, NetworkId, ContentHash, AssetAddress)
    |- Enums          (BlockchainScope, ProofType, PipelineStage, CryptoAlgorithm)
    |- Privacy        (PrivacyMode struct with 3 presets)
    |- Asset System   (SystemAssetKind, BaseState, AssetAdapter trait)
    |- Proofs         (SpaceProof, StakeProof, WorkProof, TimeProof, StateProof)
    |- Economic       (PacketId, GoldGrams, MarketTier, PacketState)
    '- Error          (HypermeshError, lib's own error type)
```

## License

Business Source License 1.1
