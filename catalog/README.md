# Catalog

The types that HyperMesh assets are of, and the start of a package manager. In every node, Catalog writes the system types on the node's chain, publishes the user's types to connected peers and holds values to their type (`tests/e2e/run.sh`, scenarios `types` and `write`). Packages come on top of that and are not live. Catalog manages asset definitions, versioning, distribution, and discovery. It is not a marketplace, not a VM, and does not execute code locally.

**Status**: Alpha, 5 of 36 tracked features working

**Network Address**: `catalog.hypermesh.online` is not deployed: TrustChain's zone table maps it to the documentation address `2001:db8:9::1`, and `catalog-server` binds `[::1]:9295` by default

## What Catalog Does

- **Types** (`src/registry/`): Publish, find and version types, resolve their dependencies, and check values against their JSON Schema; the chain is the only store (`CatalogRegistry`, live in the node)
- **Package Management**: package publish and install through the `Catalog` facade are stubs (publish stores nothing, install always errors)
- **Template Generation**: Create new asset packages from the one built-in template (`lua-script`)
- **Distribution**: BLAKE3 content addressing and a local DHT (routing table, value store); DHT requests go out over STOQ, but the receiving side stores nothing and returns empty results, so P2P sharing is local-only
- **Security**: FALCON-1024 package signing, certificate expiry checks only (unparseable certificates pass, no revocation or chain check, locally generated self-signed CA root), binary publisher authentication (pass/fail, no reputation scoring) that passes any fingerprint not revoked in memory
- **Validation**: Structural Proof of State check on typedef registration, and a static asset scanner (size limits, BLAKE3 hash, metadata completeness, WASM magic bytes); no syntax validator is implemented
- **Rewards**: Caesar contribution rewards via `CatalogRewardAdapter` and `ContributionTracker` (30% publications, 30% references, 25% validation, 15% maintenance)
- **Discovery**: Typedef registry with browsing and multi-factor search scoring
- **Hashing**: BLAKE3 content hashing throughout

## What Catalog Does Not Do

- Does not execute code locally -- execution is delegated to remote HyperMesh nodes
- Does not run a VM or sandbox
- Is not a commerce marketplace
- Does not manage runtime resources (that is BlockMatrix's job via Asset Adapters)

## Architecture

```
catalog.hypermesh.online
    |- Registry         (publish/install/search, semantic versioning, dependency resolution)
    |- Distribution     (DHT content-addressed storage, STOQ transport, P2P sharing)
    |- Templates        (built-in asset templates, generation framework)
    |- Security         (TrustChain certs, binary publisher auth, PoS validation)
    |- Asset SDK        (clean public API facade for package operations)
    |- Asset Handlers   (Dataset, Library, Template, VirtualMachine handlers)
    |- Sharing          (peer-to-peer package sharing, discovery, synchronization)
    |- Rewards          (Caesar integration, contribution tracking)
    '- STOQ API         (CatalogStoqApi: browse/search/package/publisher/stats/health/type.publish/type.lookup)
```

### Execution Delegation

Catalog packages assets with metadata and resource requirements. Execution is meant to happen on remote HyperMesh nodes, with resources allocated through BlockMatrix Asset Adapters (CPU/GPU/Memory/Storage); today `execute_asset` only records a local execution context marked Running, and nothing is sent to a remote node.

## Quick Start

```bash
cargo build -p catalog --release
cargo test -p catalog
```

## Recent Changes
- **In the node** (2026-12-27): `node/src/types.rs` opens the registry on the node's chain; `src/registry/` was split up and no longer keeps a store of its own
- **OOM cache bug fixed**: LRU cache byte-to-entry count conversion corrected with 10K entry cap

## STOQ API

`CatalogStoqApi` binds on `[::1]:9295` by default (`catalog-server --bind`) with 8 handlers. `catalog-server` starts without a registry, so the data handlers return empty lists, NotFound or `Registry not configured`:
- `browse` -- browse available packages
- `search` -- multi-factor search with scoring
- `package` -- get package details
- `publisher` -- publisher information
- `stats` -- registry statistics
- `health` -- service health check
- `type.publish` -- register a typedef
- `type.lookup` -- look up a typedef by name or hash

## Integration

- **STOQ**: Transport for all distribution and API traffic
- **TrustChain**: the canonical `KeyRotationEntry` for the KeyRotation payload; publisher certificates and FALCON-1024 signing live in catalog's own `security` module, which does not call TrustChain
- **BlockMatrix**: Asset system integration, resource mapping for execution delegation
- **Caesar**: Contribution reward distribution for publishers and validators

## License

Business Source License 1.1
