# Gateway

HTTP/3 + STOQ gateway for `*.hypermesh.online`, serving as the clearnet entry point and inter-network bridge for the HyperMesh ecosystem.

**Status**: alpha, 8 of 45 tracked features working | 28 files | ~10,400 lines | 276 tests

## Four Roles

| Role | Protocol | Purpose |
|------|----------|---------|
| **Bootstrap** | HTTP/3 -> STOQ | Tells a node that knows only the gateway which network this is and which node to connect to |
| **Inbound Proxy** | HTTP/3 -> HyperMesh | Clearnet access to HyperMesh dashboards (resource, ngauge, caesar, catalog) |
| **Outbound Proxy** | HyperMesh -> HTTP/3 | Bridge HyperMesh resources to non-HyperMesh clearnet endpoints |
| **Inter-Network** | STOQ <-> STOQ | Bridge between federated/private/public HyperMesh networks |

## Architecture

```
                Internet (HTTP/3)
                      |
          +-----------+-----------+
          |                       |
    HTTP/3 :8443            STOQ :8444
          |                       |
    +-----v-----------------------v-----+
    |            Gateway                 |
    |                                    |
    |  Router -> Circuit Breaker         |
    |  -> Http3Proxy (retry) -> Backend  |
    |                                    |
    |  ScopeRouter (Device <-> Network)  |
    |  FederationBridge (cross-network)  |
    +------------------------------------+
```

HTTP/3 listens on port 8443. An optional STOQ accept loop (port 8444 by default, left off in `config/gateway.toml`) runs in its own task and currently only logs each connection. `ScopeRouter` and `FederationBridge` are library modules that the binary does not call yet.

## 25 Modules

`config`, `dashboard_server`, `doh`, `domain_router`, `entry`, `error`, `federation`, `gateway_mode`, `health`, `inbound`, `load_balancer`, `middleware`, `onboarding`, `outbound`, `pool`, `proxy`, `rate_limiter`, `remote_proxy`, `router`, `scope_bridge_proxy`, `scope_router`, `sse_ngauge`, `stoq_bridge`, `stoq_listener`, `tls`

## Key Features

The gateway binary currently uses the resilience stack and path routing below and loads its certificate from files. `TlsProvider`, SNI routing (`DomainRouter`), rate limiting, load balancing, cross-scope routing and federation are library modules with tests that `main.rs` does not call; `crate-status.toml` lists the state of each.

### TLS
- `TlsProvider` supports three certificate sources: File (PEM/DER), TrustChain (currently falls back to a self-signed certificate), SelfSigned (rcgen)
- Multi-domain SNI routing for `*.hypermesh.online` wildcard

### Authentication
- Optional bilateral PoS handshake on the STOQ listener (`StoqAuthMode::FullStoqPos`); the default `HttpProxy` mode accepts connections without one
- HTTP/3 requests are not authenticated, so only requests that change nothing are passed on to a backend; the rest get `403`

### Cross-Scope Routing
- `ScopeRouter` routes between Device and Network blockchain scopes
- `ScopeBridgeProxy` tracks cross-scope transfers through Pending -> InProgress -> Completed | Failed
- `RouteDecision`: Direct | ViaGateway | ViaFederation | Denied

### Rate Limiting and DDoS Protection
- Token bucket algorithm: per-IP (100 rps, 200 burst), per-identity (200 rps, 400 burst), global (10K rps)
- Payload limit: 10 MB
- Connection limit: 50 per IP

### Load Balancing
- RoundRobin, LeastConnections, WeightedRoundRobin, HealthAware

### Federation
- `FederationBridge` with trust levels: Full, Conditional, Untrusted
- Max peers limit, policy gates per trust level

### Resilience
- Connection pool (up to 10 pooled connections per backend; a cached connection is reused without a liveness check, so `/health` can report a stopped backend as up)
- Circuit breaker (opens after 5 failures, 30s cooldown)
- Automatic retry with exponential backoff (3 attempts)
- CORS middleware and request ID propagation

## Domain Routing

| Domain/Path | Backend |
|-------------|---------|
| `/api/v1/trustchain` | TrustChain |
| `/api/v1/blockmatrix`, `/api/v1/hypermesh`, `/api/v1/stoq` | BlockMatrix |
| `/api/v1/caesar` | Caesar |
| `/api/v1/catalog` | Catalog |
| `/api/v1/ngauge` | NGauge |
| `/`, `/index.html`, `/dashboard*` | Gateway internal (onboarding page) |
| `/health` | Gateway internal: asks all backends at once, answers within about 2 s |
| `/api/v1/bootstrap` | Gateway internal: the way into the network, read from the node beside it |

Only TrustChain speaks HTTP/3 behind the gateway today; the other backends give no answer. The binary routes by path prefix only; `DomainRouter` (routing by SNI or Host) is not wired in.

## Quick Start

```bash
cargo build -p gateway --release
cargo test -p gateway
```

## Letting nodes in

Set `node_socket` and `stoq_public_endpoint` in `config/gateway.toml`. A node then joins with

```bash
hypermesh --gateway <host>:8443 connect public
```

It checks the gateway's certificate, takes the network and node id from the answer, and connects to no other node than the one named. Details: [docs/guides/PUBLIC_ENDPOINTS.md](../docs/guides/PUBLIC_ENDPOINTS.md#joining-through-the-gateway). `tests/e2e/run.sh` runs this and the forwarding (scenarios `gateway`, `backends`).

## Recent Changes
- **Way in** (2026-12-27): `GET /api/v1/bootstrap` replaces the unused token handler; forwarding no longer panics and passes on lookups only
- **STOQ bridge wired into main.rs**: optional STOQ accept loop next to HTTP/3 (connections are accepted and logged; nothing is forwarded yet)
- **Real PoS authentication**: bilateral PoS handshake on the STOQ listener in `full-stoq-pos` mode, using the node's FALCON-1024 identity
- **TOML config loader**: `--config <file>` reads a TOML file; without it, environment variables override the built-in defaults

## Configuration

- `GatewayMode`: Bootstrap | InboundProxy | OutboundProxy | InterNetwork (library type; not a `GatewayConfig` field)
- `CertificateSource`: File | TrustChain | SelfSigned (used by `TlsProvider`; `GatewayConfig` takes `cert_path` and `key_path`)
- Outbound proxy allowlist rules (`OutboundRule`; library only: `OutboundProxy` checks requests but forwards nothing)
- Privacy-mode-aware route decisions (`ScopeRouter` denies cross-scope routing in Anonymous mode)

## License

Business Source License 1.1
