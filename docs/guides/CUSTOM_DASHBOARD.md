# Custom Dashboard Guide

Dashboards in HyperMesh are **sovereign assets**. When you deploy a dashboard, it gets:

1. Bundled into a binary blob
2. BLAKE3 content-hashed
3. Registered as a sovereign `Dashboard` asset chain indexed in your node's BlockMatrix
4. Stored in the asset store keyed by content hash
5. Listed and inspected through the daemon's IPC commands. It is not served over HTTP: the node's HTTP API was removed (commit `8253651e`) and no shipped component serves a deployed bundle

## Architecture

```
deploy → bundle files → BLAKE3 hash → register asset chain → index in BlockMatrix
                                                                    ↓
dashboard.list / dashboard.info → query BlockMatrix index for Dashboard assets → load bundle by hash → report manifest
```

The BlockMatrix asset index is the **source of truth**. The `dashboard.list` and `dashboard.info` IPC commands query the local asset index, not the filesystem.

## Dashboard Scopes

Every dashboard has two scopes:

| Scope | Purpose | Manifest key |
|-------|---------|-------------|
| `public` | Public-facing landing page | `[access] public` |
| `private` | Full node management UI (metrics, controls, admin) | `[access] private` |

The **private** scope is the full UI for the node operator, including all management controls (DNS registration, peer connect, domain management, config viewer, node shutdown).

The **public** scope is an access scope — it defines content that's visible without authentication. It does NOT imply clearnet HTTP access. Whether a node exposes a clearnet HTTP gateway is the operator's choice (e.g., via the gateway crate). Neither scope has a URL today: the node has no HTTP listener, and the gateway binary serves only its own built-in onboarding pages.

## Project Structure

```
my-dashboard/
├── dashboard.toml          # Manifest (required)
├── dist/
│   ├── public/             # Public scope files
│   │   └── index.html
│   └── private/            # Private scope files (your main UI)
│       ├── index.html
│       └── assets/
│           ├── app.js
│           └── style.css
```

## Manifest Format

```toml
[dashboard]
name = "my-dashboard"
version = "1.0.0"
description = "My custom HyperMesh dashboard"
domain = "my-dashboard.hypermesh"

[access]
public = "dist/public/"
private = "dist/private/"

[dependencies]
# Optional: catalog packages your dashboard depends on
```

## Commands

### Scaffold a new project

```bash
hypermesh dashboard init my-dashboard
```

Creates a project skeleton with `dashboard.toml` and placeholder HTML for both scopes.

### Deploy

```bash
hypermesh dashboard deploy ./my-dashboard/
```

This:
1. Reads `dashboard.toml`
2. Validates the manifest and referenced directories
3. Collects all files from the scope directories
4. Bundles them into a single blob
5. Registers the bundle as a `Dashboard` asset on the blockchain
6. Stores the bundle in the asset store

If the node daemon is running, deploy goes through IPC. Otherwise it does a direct blockchain write.

### List deployed dashboards

```bash
hypermesh dashboard list
```

Queries the blockchain for all `Dashboard`-type assets. This needs the running daemon: without one the command lists nothing and prints a deploy hint.

### Get dashboard info

```bash
hypermesh dashboard info my-dashboard
```

This also needs the running daemon.

## Using React / Vite / Next.js

Build your frontend as usual, then point the manifest at the build output:

```toml
[dashboard]
name = "my-react-dashboard"
version = "1.0.0"
description = "React-based HyperMesh dashboard"
domain = "my-dashboard.hypermesh"

[access]
private = "dist/"
public = "dist-public/"
```

Build and deploy:

```bash
cd my-react-dashboard
npm run build          # or: bun run build
hypermesh dashboard deploy .
```

Deploy stores the build output as it is. Nothing serves it yet: the SPA fallback to the scope's `index.html` belonged to the node's HTTP API, which was removed in commit `8253651e`.

## API Endpoints

No REST endpoint for these operations is reachable today. The node's `/api/v1/*` HTTP API was removed in commit `8253651e`. The Gateway (`[::1]:8443`) routes only the path prefixes `/api/v1/{trustchain,blockmatrix,hypermesh,stoq,caesar,catalog,ngauge}`, and the node behind the `blockmatrix` prefix has no HTTP handler. The operations exist as JSON-RPC 2.0 methods on the daemon's IPC Unix socket (`$HYPERMESH_SOCK`, else `$XDG_RUNTIME_DIR/hypermesh/ctl.sock`, else `~/.hypermesh/ctl.sock`), which browser JS cannot call:

| IPC method | Parameters | Description |
|----------|--------|-------------|
| `status` | none | Node status |
| `blockchain.height` | none | Chain height |
| `blockchain.block` | `index` | Block by index |
| `blockchain.validate` | none | Validate chain |
| `dns.list` | none | DNS records |
| `dns.resolve` | `name` | Resolve DNS name |
| `network.peers` | none | Connected peers |
| `topology.info` | none | Matrix topology |
| `topology.neighbors` | `radius` (optional) | Neighbor nodes |
| `asset.list` | none | Registered assets |
| `dashboard.list` | none | Deployed dashboards |
| `dashboard.info` | `name` | Dashboard details |
| `config.show` | none | Node config |
| `config.get` | `key` | Config value |
| `domain.list` | none | Domain registrations |
| `domain.register` | `name`, `privacy` | Register domain |
| `dns.register` | `name`, `addr`, `asset` | Give this node, or an asset, a name |

`domain.join` answers with an error: a domain has no network of its own yet.

## Default System Dashboard

On its first `hypermesh connect`, each node auto-registers a default `Dashboard` asset with:
- **Public**: "Hello HyperMesh" onboarding page
- **Private**: Full management dashboard (blockchain, peers, DNS, assets, domains, config, controls)

Deploy a custom dashboard to replace the default. The most recent `Dashboard` asset in the BlockMatrix index is the active one.

## How It Works Internally

1. Deploy bundles the files and registers a `Dashboard` asset whose content hash covers the bundle and the manifest
2. It writes the bundle and manifest to `<data-dir>/assets/dashboards/<hash>.bundle` and `<hash>.toml`
3. `dashboard.list` scans the node's chain for `Dashboard` assets and loads each manifest from the asset store by `content_hash`
4. `dashboard.info` takes the most recent asset whose manifest name matches and unbundles it to count its files
5. The most recently registered `Dashboard` asset is the active one; the node checks for it at `connect` and registers the default only if none exists
6. Serving a request path from the bundle, with SPA fallback to the scope's `index.html`, was done by the removed HTTP API and has no replacement yet

Every dashboard access is an asset index query — the BlockMatrix index is the source of truth.
