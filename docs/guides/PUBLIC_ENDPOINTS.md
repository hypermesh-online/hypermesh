<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Exposing Services via Public Gateway

This guide covers what the HyperMesh gateway does with clearnet HTTP/3 traffic today, and how to run a node that other nodes can reach.

## Overview

HyperMesh services communicate over STOQ (a QUIC-based protocol over IPv6; its eBPF path is not usable yet, see `stoq/crate-status.toml`). The gateway is designed to bridge the clearnet (HTTP/3) and the mesh (STOQ) so that browsers, API consumers and monitoring tools can reach services without running a HyperMesh node. In this checkout the gateway binary answers `/health`, serves a landing page, and streams stub NGauge frames; requests it forwards to backends cannot complete (`gateway/crate-status.toml`). The public deployment at `trust.hypermesh.online` is unverified since 2026-11-09: health probes on 8443 timed out (`reports/alpha-exposure-2026-11-09.md`).

The gateway is designed for four roles; none is complete in this checkout:

1. **Clearnet Bootstrap**: Provides initial connection information so new nodes can join the mesh. No route issues it: `BootstrapHandler` has no route
2. **Inbound Proxy**: Routes clearnet HTTP/3 requests to internal services by path; forwarding cannot complete (see below)
3. **Outbound Proxy**: Bridges HyperMesh resources to non-HyperMesh clearnet endpoints. `OutboundProxy` forwards nothing and has no caller in the gateway binary
4. **Inter-Network Gateway**: Bridges between federated/private/public HyperMesh networks (STOQ-to-STOQ). The federation bridge has trust-level types but relays nothing

## How SNI Routing Works

The gateway does not route by SNI. It serves one certificate and selects a backend by request path only (`gateway/src/router.rs:232-351`); `DomainRouter::route_by_sni` has no caller.

```
Client requests https://trust.hypermesh.online:8443/api/v1/ngauge/... over HTTP/3
  -> Gateway selects the NGauge backend by the /api/v1/ngauge prefix
  -> Forwards over HTTP/3 (not STOQ) to ngauge-server at [::1]:9296
  -> No response: once a backend connection exists, forwarding panics on an
     invalid header name (gateway/src/proxy.rs:32-55), and release builds
     abort on panic (Cargo.toml:284)
```

The same applies to `/api/v1/trustchain`, `/api/v1/blockmatrix`, `/api/v1/hypermesh`, `/api/v1/stoq`, `/api/v1/caesar` and `/api/v1/catalog`; the services behind ports 9292, 9294, 9295 and 9296 do not speak HTTP/3 in any case. Only the SSE paths `/api/v1/ngauge/stream` and `/api/v1/blockmatrix/ngauge/stream` are answered by the gateway itself, with stub frames (`gateway/src/sse_ngauge.rs:51-53`). Of the hostnames below, only `trust.hypermesh.online` was observed resolving (to 35.208.78.211, on 2026-11-09). The gateway terminates TLS and forwards over HTTP/3; it does not translate HTTP/3 to STOQ.

## Available Public Endpoints

| Endpoint | Port | Service | Status |
|----------|------|---------|--------|
| `trust.hypermesh.online` | 8443/udp | Gateway: `/health`, landing page at `/` (first hour after start; then 404) | Unverified: probes on 8443 timed out on 2026-11-09 |
| `ngauge.hypermesh.online` | 8443 | NGauge analytics and metrics | Not routed: the gateway has no SNI routing |
| `caesar.hypermesh.online` | 8443 | Caesar EVP network access | Future |
| `catalog.hypermesh.online` | 8443 | Public asset catalog | Future |

### Health check

The gateway listens on HTTP/3 (QUIC over UDP) only, so curl needs HTTP/3 support:

```bash
curl --http3-only -k https://trust.hypermesh.online:8443/health
```

### Bootstrap endpoint

The gateway has no bootstrap endpoint: `/bootstrap` matches no route and returns 502 (`gateway/src/router.rs:348-350`, `gateway/src/main.rs:330-336`). A new node joins by dialing a known peer's STOQ port directly; bootstrap entries must be an IPv6 socket address with a port:

```bash
hypermesh -b '[<peer-ipv6>]:9292' connect public
```

STOQ reachability and admission on UDP 9292 at `trust.hypermesh.online` are untested (`reports/alpha-exposure-2026-11-09.md`).

## Running a Public Node

There is no verified public mesh to join (see Overview). A node runs in public mode and accepts peers as follows.

### Configure privacy mode

Start the node with `public` as the argument to `connect`:

```bash
hypermesh connect public --foreground
```

`connect` takes the privacy mode as its argument (default `public`) and overrides the global `--privacy` flag (`blockmatrix/src/bin/node/dispatch.rs:48-49`). The config file `~/.hypermesh/config.toml` has a `network.privacy` key, but the node does not read it. The packaged unit `systemd/blockmatrix.service` already runs `connect public --foreground` as a reflector on STOQ port 9292 with network ID `trustnet-test`.

### Configure the gateway

The packaged unit starts the gateway with `--config /etc/hypermesh/gateway.toml` (`systemd/gateway.service:13`). Start from `gateway/config/gateway.toml`: every key in it is required, and the gateway refuses to start on a file that lacks one (`gateway/src/config.rs:484-490`). The keys that matter here:

```toml
listen_addr = "[::]:8443"
trustchain_addr = "[::1]:8444"
blockmatrix_addr = "[::1]:9292"
caesar_addr = "[::1]:9294"
catalog_addr = "[::1]:9295"
ngauge_addr = "[::1]:9296"

cert_path = "/etc/hypermesh/certs/server.crt"
key_path = "/etc/hypermesh/certs/server.key"

# stoq_listen_addr is omitted, so the gateway's own STOQ listener stays off
# and port 8444 is left to trustchain-http3, the CA the gateway connects to.
```

There are no `[gateway]`, `[tls]` or `[rate_limit]` tables: `GatewayConfig` has no mode, certificate-source or rate-limit settings (`gateway/src/config.rs:92-158`).

### Open the gateway port

```bash
sudo ufw allow 8443/udp
sudo ufw allow 9292/udp
```

8443/udp carries the gateway's HTTP/3. 9292/udp is the node's STOQ port; open it if other nodes should connect to yours. Keep 8444/udp closed: in the shipped TrustChain configuration it is the trustchain-http3 CA API, bound on all interfaces (`trustchain/config/trustchain-http3.toml:99-100`). Ports 8445, 9294, 9295 and 9296 bind to `[::1]` only.

### Verify public access

From an external machine, with an HTTP/3-capable curl:

```bash
curl --http3-only -k 'https://[<your-ipv6-address>]:8443/health'
```

## TrustChain Certificates

The gateway does not use TrustChain certificates. It serves the certificate and key files named by `cert_path` and `key_path`, loaded once at startup (`gateway/src/main.rs:105`); the library's TLS provider with a TrustChain source is unused.

### Alpha phase (current)

The shipped configuration reads `/etc/hypermesh/certs/server.crt` and `server.key` (`gateway/config/gateway.toml:22-23`), which `scripts/deploy/setup-tls.sh` fills from a Let's Encrypt certificate for `trust.hypermesh.online` (`setup-tls.sh:58-59`). With that certificate, clients verify without `-k`; with a self-signed certificate in those files, clients must use `-k` (or equivalent). Which certificate the public alpha serves is unverified.

### Production phase (future)

The STOQ Public certificate strategy targets the TrustChain CA at `quic://trust.hypermesh.online` (`stoq/src/transport/certificate_strategy.rs:376-377`), but the node binary self-signs in Public mode (`blockmatrix/src/bin/node/commands/node_transport.rs:60-62`). FALCON-1024 signed X.509 certificates are planned and need upstream post-quantum signature support in rustls and Quinn (`stoq/crate-status.toml:67`).

Certificate rotation is not automatic. The gateway loads its certificate once, so a new certificate takes effect after a restart (`setup-tls.sh:61` reloads or restarts the gateway), and STOQ's rotation check has no caller outside a test (`stoq/src/transport/certificates/mod.rs:56`).

## CAESAR Rewards

No shipped path pays CAESAR rewards for running a node. `PrivacyMode::caesar_multiplier` defines the multipliers below (`lib/src/types.rs:223-229`), but its only consumer, `CaesarRewardCalculator`, is built only by `PrivacyManager`, which nothing constructs.

| Privacy Mode | Reward Multiplier | Tracking |
|-------------|-------------------|----------|
| Anonymous | 0.0x (no rewards) | None |
| Private | 0.5x | Within group |
| Public | 1.0x (maximum) | Full transparency |

No shipped path measures these contributions or calculates rewards from them:

- **Storage contributions**: Hosting shards for other nodes
- **Network relay**: Forwarding STOQ packets through the mesh
- **Compute**: Processing asset operations for the network
- **Uptime**: Consistent availability increases reward weight

Caesar keeps its packet and settlement records in local storage, not on a blockchain, and no shipped path writes them (`caesar/crate-status.toml:35`).

### Check your rewards

```bash
hypermesh caesar rewards
```

This reports lifetime earnings and settled count from local Caesar storage, which stay zero (`caesar/crate-status.toml:40`). `hypermesh caesar balance` reports the value of packets in transit, not a wallet balance (`blockmatrix/src/ipc/handlers/caesar.rs:160-170`).

### View contribution history

```bash
hypermesh caesar transactions
```

This lists recent settlement records (default limit 10); none are written on a shipped path, so the list is empty. There is no `caesar history` command.

## Privacy Implications

Running a public node exposes:

- **Identity**: Every peer that completes the bilateral handshake with your node learns its node ID, FALCON-1024 public key and matrix coordinate (`stoq/src/protocol/bilateral.rs:12-13`)
- **Contributions**: No shipped path records storage, compute or network contributions
- **Asset hosting**: Public and Anonymous assets are stored as cleartext content-addressed shards; only Private (bounded) assets are encrypted (`blockmatrix/src/assets/pipeline/orchestrator.rs:203-220`)
- **Transactions**: Caesar records stay in local storage; none are published on a chain

Public mode does not hide identity or content. If you need assets encrypted, use [Private mode](PRIVATE_NETWORK.md) instead.

## Load Balancing

The gateway library has four load balancing strategies (`gateway/src/load_balancer.rs:15-21`), but the gateway binary never constructs a `LoadBalancer`: each backend is one fixed address.

| Strategy | Behavior |
|----------|----------|
| Round Robin | Equal distribution across backends |
| Least Connections | Routes to the backend with fewest active connections |
| Weighted Round Robin | Distributes based on configured weights |
| Health-Aware | Prefers backends passing health checks |

`GatewayConfig` has no load-balancer setting, so there is nothing to configure in `/etc/hypermesh/gateway.toml`.

## DDoS Protection

The gateway library includes a rate limiter, but nothing in the gateway binary calls it, so no request is rate-limited. Its defaults (`gateway/src/rate_limiter.rs:33-40`):

- **Per-IP**: 100 requests per second
- **Burst**: 200 tokens per bucket
- **Global**: 10,000 requests per second total
- **Payload limit**: 10 MB maximum per request
- **Connection limit**: 50 concurrent connections per IP

These values are not configurable in `gateway.toml`.

## Next Steps

- [Installing HyperMesh](INSTALL.md) — prerequisite setup
- [Private Network Integration](PRIVATE_INTEGRATION.md) — federation design target; federation is not implemented
