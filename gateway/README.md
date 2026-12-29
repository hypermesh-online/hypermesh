# Gateway

The way from the ordinary internet into a HyperMesh network. HTTP/3, and HTTPS for browsers if `web_addr` is set.

It lets new nodes into its network, shows browsers how to connect, and answers questions about names and certificates from the node beside it. `trust.hypermesh.online` runs it. How to run one: [Running a public node, and a gateway](../docs/guides/PUBLIC_ENDPOINTS.md).

## Four Roles

The first works. The others are partly built, as said below.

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

## Modules

`config`, `dashboard_server`, `domain_router`, `entry`, `error`, `federation`, `gateway_mode`, `limits`, `load_balancer`, `middleware`, `onboarding`, `outbound`, `pool`, `proxy`, `remote_proxy`, `router`, `scope_router`, `server`, `sse_ngauge`, `stoq_bridge`, `stoq_listener`, `tls`, `web`

## Key Features

The gateway binary uses the limits, the resilience stack and the path routing below. SNI routing (`DomainRouter`), load balancing, cross-scope routing and federation are library modules with tests that `main.rs` does not call; `crate-status.toml` lists the state of each.

### TLS
- Certificate and key from files (`cert_path`, `key_path`); a file that is missing or empty is named and stops the start

### Authentication
- Optional bilateral PoS handshake on the STOQ listener (`StoqAuthMode::FullStoqPos`); the default `HttpProxy` mode accepts connections without one
- HTTP/3 requests are not authenticated, so only requests that change nothing are passed on to a backend; the rest get `403`

### Cross-Scope Routing
- `ScopeRouter` routes between Device and Network blockchain scopes
- `RouteDecision`: Direct | ViaGateway | ViaFederation | Denied

### Limits
`[limits]` in `config/gateway.toml`. A caller is an IPv4 address or an IPv6 /64, because one home has a whole /64.

| Limit | Shipped | Beyond it |
|---|---|---|
| Requests per caller | 20 a second, 100 at once | `429`, `Retry-After: 1` |
| Requests of all callers | 2,000 a second | `429` |
| Connections per caller, of all | 32, 2,000 | refused; from half of either on, an address first has to show that it is its own |
| Streams of measurements per caller, of all | 4, 200 | `429` |
| Body, head | 16 KiB, 16 KiB | `413`, `431` |
| Time to finish a request | 10 s | `408` |
| A connection that asks nothing | 60 s | closed |

A caller's own share is counted first, so one that asks for too much takes nothing from the others. Refusals are logged as one number every ten seconds.

### Load Balancing
- RoundRobin, LeastConnections, WeightedRoundRobin, HealthAware

### Federation
- `FederationBridge` with trust levels: Full, Conditional, Untrusted
- Max peers limit, policy gates per trust level

### Resilience
- One connection per backend, kept alive; when the backend goes away, the next request connects again
- Circuit breaker (opens after 5 failures, 30s cooldown)
- Automatic retry with exponential backoff (3 attempts)
- Request ID propagation; other websites may read the answers only if named under `[cors]`, none by default

## Domain Routing

| Domain/Path | Backend |
|-------------|---------|
| `/api/v1/trustchain/{status,certificates,dns/resolve}` | Gateway internal: read from the node beside it |
| `/api/v1/trustchain`, the rest | `trustchain-http3-server` |
| `/api/v1/blockmatrix`, `/api/v1/hypermesh`, `/api/v1/stoq` | BlockMatrix |
| `/api/v1/caesar` | Caesar |
| `/api/v1/catalog` | Catalog |
| `/api/v1/ngauge` | NGauge |
| `/`, `/index.html`, `/dashboard*` | Gateway internal (onboarding page) |
| `/health` | Gateway internal: greets every backend and asks the node, at most every 2 s; `degraded` when no node can join |
| `/api/v1/bootstrap` | Gateway internal: the way into the network, read from the node beside it |
| `/api/v1/address` | Gateway internal: the address the caller comes from |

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

It checks the gateway's certificate, takes the network and node id from the answer, and connects to no other node than the one named. Details: [docs/guides/PUBLIC_ENDPOINTS.md](../docs/guides/PUBLIC_ENDPOINTS.md#joining-through-the-gateway). `tests/e2e/run.sh` runs this and the forwarding (scenarios `gateway`, `backends`, `limits`).

## Recent Changes
- **Page for browsers** (2026-12-28): `web_addr` serves the page, `/health` and the lookups over HTTPS on TCP too, with the same limits; `/api/v1/address`
- **Measurements** (2026-12-28): `/api/v1/ngauge/stream` sends how busy the node beside the gateway is, if that node is public; otherwise `503`
- **TrustChain lookups** (2026-12-27): the root, the certificate log, single certificates and names come from the node beside the gateway; before, they came from a server that made them up or had none
- **Limits** (2026-12-27): see above; an orderly stop on SIGTERM; lookups work again after TrustChain was restarted; the invented measurements of `/api/v1/ngauge/stream` are gone (`503`)
- **Way in** (2026-12-27): `GET /api/v1/bootstrap` replaces the unused token handler; forwarding no longer panics and passes on lookups only
- **STOQ bridge wired into main.rs**: optional STOQ accept loop next to HTTP/3 (connections are accepted and logged; nothing is forwarded yet)
- **Real PoS authentication**: bilateral PoS handshake on the STOQ listener in `full-stoq-pos` mode, using the node's FALCON-1024 identity
- **TOML config loader**: `--config <file>` reads a TOML file; without it, environment variables override the built-in defaults

## Configuration

- `GatewayMode`: Bootstrap | InboundProxy | OutboundProxy | InterNetwork (library type; not a `GatewayConfig` field)
- An unknown name anywhere in `gateway.toml` stops the start
- Outbound proxy allowlist rules (`OutboundRule`; library only: `OutboundProxy` checks requests but forwards nothing)
- Privacy-mode-aware route decisions (`ScopeRouter` denies cross-scope routing in Anonymous mode)

## License

Business Source License 1.1
