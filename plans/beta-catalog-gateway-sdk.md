# Line-out: Catalog, gateway and base SDK in the beta

2026-12-27, Claude Opus 5.6 - f3a1ec55. State of each track is at the end.

## Purpose

In the owner's words (2026-12-27): "Catalog has to exist for system types to be able to
initialize/bootstrap, and the gateway would be needed for initial connection/binding -- and a base
'sdk' for developers to be able to test actually writing hypermesh blockmatrix assets and
dispatching to the blocktensor and testing different network controls".

Out: Caesar, UI, desktop, mobile, FFI, the SDKs in other languages, federation, CA roles, tokens
for joining, execution of assets.

## What a person can do when it is done

| # | Action | Data | Today |
|---|---|---|---|
| 1 | Start a node: its system types exist before its hardware is registered as assets of those types | chain blocks 1 and 2 | types do not exist on the node |
| 2 | Publish a type, look it up, find one a peer published | `catalog.publish`, `catalog.get`, `catalog.search` | registry not attached |
| 3 | Write an asset of a type; one that does not fit its type is refused | `asset.write` | no validation anywhere |
| 4 | Choose per asset: this device only, or the network; private or public | `asset.write` `scope`, `privacy` | whole node only |
| 5 | See where the shards went in the matrix | `asset.write` reply | not reported |
| 6 | Fetch a public asset learned through sync, without an invite | `fetch` | fails, no shard map |
| 7 | Connect to a peer and drop one while the node runs | `network.connect`, `network.disconnect` | first does nothing, second missing |
| 8 | Join a network knowing only its gateway | `hypermesh connect --gateway` | `--bootstrap` address by hand |
| 9 | Do 2 to 7 from Rust | `hypermesh-sdk` | 0 of 13 features work |

## Where each concern lives

| Concern | Place | Never |
|---|---|---|
| Putting the parts together, CLI, start and stop | `node/` (new, builds `hypermesh`) | holds logic another crate needs |
| Chain, assets, peers, IPC | `blockmatrix/` (library only) | depends on Catalog or the gateway |
| What a type is, whether a payload fits it, its versions | `catalog/` | keeps a store of its own: the chain is the store |
| Telling a newcomer whom to connect to | `gateway/` | relays node traffic, or knows keys |
| Typed calls for developers | `hypermesh-sdk/` | talks to anything but the daemon's socket |

`node/` exists because Catalog depends on BlockMatrix: a binary inside `blockmatrix` cannot use
Catalog without a cycle. The daemon source already said the wiring belongs in "a downstream binary".

## Track 1: Catalog in the node

| File | Lines | Must |
|---|---|---|
| `node/Cargo.toml` | 60 | build `hypermesh`; features `intelligence`, `caesar` pass through |
| `node/src/**` | moved | `git mv` of `blockmatrix/src/bin/node/**`, no rewrite |
| `node/src/types.rs` | 60 | open Catalog over the node's chain at start |
| `node/src/hardware.rs` | -40 | payloads are the canonical capabilities of `hypermesh-lib`, checked against their type |
| `catalog/src/registry/system_types.rs` | 90 | the 12 defined system types; recorded once per chain |
| `catalog/src/registry/on_chain.rs` | 150 | write a definition into its chain entry; read own and received ones back |
| `catalog/src/registry/payload_check.rs` | 60 | JSON Schema 2020-12; never loads a reference from network or disk |
| `catalog/src/registry/version_write.rs` | +30 | entries carry the definition |
| `catalog/src/integration/blockmatrix_adapter.rs` | +80 | publish, get, check |
| `blockmatrix/src/catalog/provider.rs` | +60 | the same on the trait |
| `blockmatrix/src/ipc/handlers/catalog.rs` | +90 | `catalog.publish`, `catalog.get` |
| `blockmatrix/src/blockchain/present.rs` | +15 | published types are shown to peers, system types are not |

Check (gate, `types`): a fresh node lists the 12 types and its CPU asset is recorded after them; a
type published on one node is found on the other with the same hash, survives a restart, gets a
second version; a bad schema is refused.

## Track 2: writing and dispatching

| File | Lines | Must |
|---|---|---|
| `blockmatrix/src/ipc/handlers/store.rs` | split, <400 | one path for files and written assets; `privacy`, `scope`, `type`; report placements |
| `blockmatrix/src/ipc/handlers/write.rs` | 110 | `asset.write`: check payload against type, then the same path |
| `blockmatrix/src/ipc/handlers/fetch.rs` | +40 | return the bytes when no output path is given; ask for the map when there is none |
| `blockmatrix/src/network/asset_maps.rs` | 170 | tag 0x57: hand out the map of a cleartext, network-scope asset, nothing else |
| `blockmatrix/src/ipc/handlers/network.rs` | +80 | real `network.connect`, `network.disconnect` |
| `blockmatrix/src/network/…` | +60 | a dropped peer is not redialled and not accepted until connected again |

Check (gate, `write`): typed asset written on A, read on B; wrong payload refused; device-only asset
never appears on B; private one appears but needs an invite; dropped peer learns nothing until
reconnected.

## Track 3: SDK

| File | Lines | Must |
|---|---|---|
| `hypermesh-sdk/src/api/*.rs` | rewrite, ~900 total | every typed call matches a registered method and its real reply |
| `hypermesh-sdk/src/api/{catalog,share,message}.rs` | 3 x 90 | new |
| `hypermesh-sdk/examples/vehicle.rs` | 150 | table rows 2 to 7 against two running nodes |
| `docs/guides/SDK.md` | 150 | the same, explained; commands copied from the gate |

Check (gate, `sdk`): runs the example against two daemons. No mock daemon.

## Track 4: gateway

| File | Lines | Must |
|---|---|---|
| `gateway/src/entry.rs` | 130 | `GET /api/v1/bootstrap`: network id, STOQ endpoint and node id, read live from the node's socket |
| `gateway/src/proxy.rs` | -20 | no pseudo-headers in the header map (the panic) |
| `gateway/src/{router,config}.rs` | +60 | route it; `node_socket`, `stoq_public_endpoint` |
| `gateway/src/bootstrap.rs` | removed | issued tokens nothing checked |
| `node/src/gateway_entry.rs` | 150 | HTTP/3 GET; certificate checked against public roots or `--gateway-cert` |
| `blockmatrix/src/network/…` | +40 | a dialled peer must prove the node id the gateway named |

Check (gate, `gateway`): a node given only a gateway joins, learns an asset and shares one; it
refuses when the peer is not the node named, and when the certificate is not the one expected.

## Order

1, 2, 3, 4. The gate runs after each; status files, CHANGELOG and guides are updated with each.

## State

| Track | State |
|---|---|
| 1 Catalog in the node | done 2026-12-27, uncommitted; gate `types` 22/22, private and public |
| 2 Writing and dispatching | done 2026-12-27, uncommitted; gate `write` 29/29, `peers` 22/22 |
| 3 SDK | done 2026-12-27, uncommitted; gate `sdk` 7/7, both examples |
| 4 Gateway | done 2026-12-27, uncommitted; gate `gateway` 24/24, `backends` 11/11 |

"Done" means built and passing on one host. Not reviewed by anyone else, not run between two
machines, not signed off.

## Where the build differs from the lines above

- Track 2: no tag 0x57 and no `asset_maps.rs`. A public asset's shard layout follows from its chain
  (`blockmatrix/src/sharing/shard_map.rs`), so nobody has to be asked for it. Files not foreseen:
  `ipc/handlers/put.rs` (the one path for files and written assets), `ipc/handlers/identity.rs`,
  `network/dropped_peers.rs`, `node/src/commands/assets.rs`, `node/src/dispatch_services.rs`.
- Track 4: the reply is a shared type, `lib/src/gateway_entry.rs`. The option is
  `hypermesh --gateway host:port connect`, not `connect --gateway`. Added: the gateway passes on only
  requests that change nothing, because TrustChain's HTTP/3 server authenticates nobody; scenario
  `backends` checks it. The gate files are `tests/e2e/two_node.py` and `gateway_scenario.py`.
