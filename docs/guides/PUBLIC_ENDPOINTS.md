<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Exposing Services via Public Gateway

This guide covers what the HyperMesh gateway does with clearnet HTTP/3 traffic today, and how to run a node that other nodes can reach.

## Overview

HyperMesh services communicate over STOQ (a QUIC-based protocol over IPv6; its eBPF path is not usable yet, see `stoq/crate-status.toml`). The gateway is designed to bridge the clearnet (HTTP/3) and the mesh (STOQ) so that browsers, API consumers and monitoring tools can reach services without running a HyperMesh node. In this checkout the gateway lets nodes into its network, answers `/health`, serves a landing page, passes lookups on to TrustChain, and streams stub NGauge frames (`gateway/crate-status.toml`). The public deployment at `trust.hypermesh.online` is unverified since 2026-11-09: health probes on 8443 timed out (`reports/alpha-exposure-2026-11-09.md`).

The gateway is designed for four roles; the first works, the others are not complete:

1. **Clearnet Bootstrap**: Tells a node that knows only the gateway which network it is on and which node to connect to (see [Joining through the gateway](#joining-through-the-gateway))
2. **Inbound Proxy**: Passes clearnet HTTP/3 requests on to internal services by path. Only TrustChain speaks HTTP/3, and only requests that change nothing are passed on (see below)
3. **Outbound Proxy**: Bridges HyperMesh resources to non-HyperMesh clearnet endpoints. `OutboundProxy` forwards nothing and has no caller in the gateway binary
4. **Inter-Network Gateway**: Bridges between federated/private/public HyperMesh networks (STOQ-to-STOQ). The federation bridge has trust-level types but relays nothing

## How Requests Are Routed

The gateway does not route by SNI. It serves one certificate and selects a backend by request path only (`gateway/src/router.rs`); `DomainRouter::route_by_sni` has no caller.

```
Client requests https://trust.hypermesh.online:8443/api/v1/trustchain/status over HTTP/3
  -> Gateway asks the node beside it (`node_socket`), which is the authority of its own assets
  -> Passes the answer back; 503 if the node does not answer
```

What the node answers to anybody, under `/api/v1/trustchain`:

| Request | Answer |
|---|---|
| `GET status` | The node's id, its root certificate and the size of its log |
| `GET certificates?from=<n>` | The certificate log from entry `n` on, one page, with the signed head. An entry about an asset that is not public shows only its hash |
| `GET certificates/<serial>` | That certificate, and whether it was revoked |
| `POST dns/resolve` with `{"domain": "<name>"}` | Address, asset and owner of a public asset's name; `404` for any other |

Other paths under the prefix go to `trustchain-http3` at `[::1]:8444`. The gateway cannot tell who is asking, so it passes on `GET` requests and one lookup sent as `POST` (`ocsp`). Anything else gets `403`: certificates cannot be issued or revoked from outside. The routes `/api/v1/blockmatrix`, `/api/v1/hypermesh`, `/api/v1/stoq`, `/api/v1/caesar`, `/api/v1/catalog` and `/api/v1/ngauge` exist, but the services behind ports 9292, 9294, 9295 and 9296 do not speak HTTP/3, so they get no answer. Only the SSE paths `/api/v1/ngauge/stream` and `/api/v1/blockmatrix/ngauge/stream` are the gateway's own; they give `503` until real measurements feed them. Of the hostnames below, only `trust.hypermesh.online` was observed resolving (to 35.208.78.211, on 2026-11-09). The gateway terminates TLS and forwards over HTTP/3; it does not translate HTTP/3 to STOQ.

## Available Public Endpoints

| Endpoint | Port | Service | Status |
|----------|------|---------|--------|
| `trust.hypermesh.online` | 8443/udp | Gateway: `/health`, landing page at `/`, `/api/v1/bootstrap` | Unverified: probes on 8443 timed out on 2026-11-09 |
| `ngauge.hypermesh.online` | 8443 | NGauge analytics and metrics | Not routed: the gateway has no SNI routing |
| `caesar.hypermesh.online` | 8443 | Caesar EVP network access | Future |
| `catalog.hypermesh.online` | 8443 | Public asset catalog | Future |

### Health check

The gateway listens on HTTP/3 (QUIC over UDP) only, so curl needs HTTP/3 support:

```bash
curl --http3-only -k https://trust.hypermesh.online:8443/health
```

`/health` answers within about two seconds, also when backends are down.

### Joining through the gateway

A node needs to know nothing but the gateway:

```bash
hypermesh --gateway trust.hypermesh.online:8443 connect public
```

The node asks `GET /api/v1/bootstrap` and gets the network's id, the id of the node behind the gateway and its STOQ address:

```json
{"network_id":"trustnet-test","node_id":"<64 hex digits>","stoq_endpoint":"trust.hypermesh.online:9292"}
```

- The gateway's certificate must be valid for its name and come from a public certificate authority. For a gateway of your own, give its certificate, or its issuer's, with `--gateway-cert file.pem`.
- The node connects only to the node that was named. If another one answers at that address, the link is refused.
- With `--network-id`, a gateway of another network is refused.
- The answer is kept in the data folder, so the node starts again when the gateway is away.

This is tested on one machine (`tests/e2e/run.sh`, scenario `gateway`), not against the public host. Without a gateway, a node joins by dialing a peer's STOQ address, optionally with the id it expects there:

```bash
hypermesh -b '[<peer-ipv6>]:9292' connect public
hypermesh -b '<node id>@[<peer-ipv6>]:9292' connect public
```

STOQ reachability and admission on UDP 9292 at `trust.hypermesh.online` are untested (`reports/alpha-exposure-2026-11-09.md`).

## Running a Public Node

There is no verified public mesh to join (see Overview). A node runs in public mode and accepts peers as follows.

### Configure privacy mode

Start the node with `public` as the argument to `connect`:

```bash
hypermesh connect public --foreground
```

`connect` takes the privacy mode as its argument (default `public`) and overrides the global `--privacy` flag (`node/src/dispatch.rs`). The config file `~/.hypermesh/config.toml` has a `network.privacy` key, but the node does not read it. The packaged unit `systemd/blockmatrix.service` already runs `connect public --foreground` as a reflector on STOQ port 9292 with network ID `trustnet-test`.

### Configure the gateway

The packaged unit starts the gateway with `--config /etc/hypermesh/gateway.toml` (`systemd/gateway.service`). Start from `gateway/config/gateway.toml`: every key in it except `node_socket`, `stoq_public_endpoint` and the `[limits]` table is required, and the gateway refuses to start on a file that lacks one or has one it does not know (`gateway/src/config.rs`). The keys that matter here:

```toml
listen_addr = "[::]:8443"

# Lets nodes in: the node to ask who it is, and where others reach it.
# Leave out stoq_public_endpoint to let nobody in.
node_socket = "/run/hypermesh/ctl.sock"   # set in systemd/blockmatrix.service
stoq_public_endpoint = "trust.hypermesh.online:9292"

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

What a caller may ask is set in `[limits]`; the shipped values are listed in [gateway/README.md](../../gateway/README.md#limits).

### Open the gateway port

```bash
sudo ufw allow 8443/udp
sudo ufw allow 9292/udp
```

8443/udp carries the gateway's HTTP/3. 9292/udp is the node's STOQ port; open it if other nodes should connect to yours. Keep 8444/udp closed: in the shipped TrustChain configuration it is the trustchain-http3 CA API, bound on all interfaces (`trustchain/config/trustchain-http3.toml`). Ports 8445, 9294, 9295 and 9296 bind to `[::1]` only.

### Verify public access

From an external machine, with an HTTP/3-capable curl:

```bash
curl --http3-only -k 'https://[<your-ipv6-address>]:8443/health'
```

## TrustChain Certificates

The gateway does not use TrustChain certificates. It serves the certificate and key files named by `cert_path` and `key_path`, loaded once at startup (`gateway/src/tls.rs`).

### Alpha phase (current)

The shipped configuration reads `/etc/hypermesh/certs/server.crt` and `server.key` (`gateway/config/gateway.toml`), which `scripts/deploy/setup-tls.sh` fills from a Let's Encrypt certificate for `trust.hypermesh.online` (`setup-tls.sh`). With that certificate, clients verify without `-k`; with a self-signed certificate in those files, clients must use `-k` (or equivalent). Which certificate the public alpha serves is unverified.

### Production phase (future)

The STOQ Public certificate strategy targets the TrustChain CA at `quic://trust.hypermesh.online` (`stoq/src/transport/certificate_strategy.rs`), but the node binary self-signs in Public mode (`node/src/commands/node_transport.rs`). FALCON-1024 signed X.509 certificates are planned and need upstream post-quantum signature support in rustls and Quinn (`stoq/crate-status.toml`).

Certificate rotation is not automatic. The gateway loads its certificate once, so a new certificate takes effect after a restart (`setup-tls.sh` reloads or restarts the gateway), and STOQ's rotation check has no caller outside a test (`stoq/src/transport/certificates/mod.rs`).

## CAESAR Rewards

No shipped path pays CAESAR rewards for running a node. `PrivacyMode::caesar_multiplier` defines the multipliers below (`lib/src/types.rs`), but its only consumer, `CaesarRewardCalculator`, is built only by `PrivacyManager`, which nothing constructs.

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

Caesar keeps its packet and settlement records in local storage, not on a blockchain, and no shipped path writes them (`caesar/crate-status.toml`).

### Check your rewards

```bash
hypermesh caesar rewards
```

This reports lifetime earnings and settled count from local Caesar storage, which stay zero (`caesar/crate-status.toml`). `hypermesh caesar balance` reports the value of packets in transit, not a wallet balance (`blockmatrix/src/ipc/handlers/caesar.rs`).

### View contribution history

```bash
hypermesh caesar transactions
```

This lists recent settlement records (default limit 10); none are written on a shipped path, so the list is empty. There is no `caesar history` command.

## Privacy Implications

Running a public node exposes:

- **Identity**: Every peer that completes the bilateral handshake with your node learns its node ID, FALCON-1024 public key and matrix coordinate (`stoq/src/protocol/bilateral.rs`)
- **Contributions**: No shipped path records storage, compute or network contributions
- **Asset hosting**: Public and Anonymous assets are stored as cleartext content-addressed shards; only Private (bounded) assets are encrypted (`blockmatrix/src/assets/pipeline/orchestrator.rs`)
- **Transactions**: Caesar records stay in local storage; none are published on a chain

Public mode does not hide identity or content. If you need assets encrypted, use [Private mode](PRIVATE_NETWORK.md) instead.

## Load Balancing

The gateway library has four load balancing strategies (`gateway/src/load_balancer.rs`), but the gateway binary never constructs a `LoadBalancer`: each backend is one fixed address.

| Strategy | Behavior |
|----------|----------|
| Round Robin | Equal distribution across backends |
| Least Connections | Routes to the backend with fewest active connections |
| Weighted Round Robin | Distributes based on configured weights |
| Health-Aware | Prefers backends passing health checks |

`GatewayConfig` has no load-balancer setting, so there is nothing to configure in `/etc/hypermesh/gateway.toml`.

## DDoS Protection

The gateway limits what one caller, and all callers together, may ask: requests, connections, sizes and time. A caller is an IPv4 address or an IPv6 /64. The values are in `[limits]` of `gateway.toml` and explained in [gateway/README.md](../../gateway/README.md#limits); `tests/e2e/run.sh limits` shows them at work.

## Next Steps

- [Installing HyperMesh](INSTALL.md) — prerequisite setup
- [Private Network Integration](PRIVATE_INTEGRATION.md) — federation design target; federation is not implemented
