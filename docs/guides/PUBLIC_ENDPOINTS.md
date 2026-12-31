<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Running a Public Node, and a Gateway

A node that others can call helps everybody who cannot be called: it keeps pieces of files, and tells its peers of each other's public assets. A gateway beside it lets new nodes in that know nothing but its name.

## The node

It needs a machine with a public IPv6 address and UDP port 9292 open. [Install](INSTALL.md) HyperMesh, then:

```bash
sudo ufw allow 9292/udp
sudo systemctl edit --full blockmatrix     # add: --gateway trust.hypermesh.online:8443
sudo systemctl enable --now blockmatrix
```

The shipped unit already runs a public node with `--reflector`: it tells its peers of each other's assets and passes the pieces of them on. It keeps no copy of those. What is on its way has a fixed room in memory, and one home gets no more than a quarter of that; the rest waits its turn. With 950 links from ten homes, all of which stop halfway, a node took 640 MB. Our own public node may use 1,200 MB in all (`MemoryMax` in `scripts/deploy/public-node/node.conf`). Everybody it links to learns its node id, its address and its place in the matrix. It lends 10 % of its disk unless you [change that](ONBOARDING.md#5-what-you-lend).

## The gateway

It needs a name, a certificate for that name, and these ports:

| Port | For |
|---|---|
| 8443/udp | Nodes that join, and everything else over HTTP/3 |
| 443/tcp | The page for browsers, if you switch it on |
| 80/tcp | Only to get the certificate, with certbot |
| 9292/udp | The node beside it |

In `/etc/hypermesh/gateway.toml`:

```toml
node_socket = "/run/hypermesh/public.sock"           # the node beside it
stoq_public_endpoint = "mesh.example.org:9292"       # where others reach that node
web_addr = "[::]:443"                                # leave it out for no browsers
cert_path = "/etc/hypermesh/certs/server.crt"
key_path = "/etc/hypermesh/certs/server.key"
```

The gateway runs as the user `hypermesh-gateway`, who has to be able to read the certificate and its key. The node tells it only what it tells anybody: started by hand, it does that with `--public-socket <file>`.

Without `stoq_public_endpoint` it lets nobody in. A setting it does not know stops it from starting. It reads the certificate once, so restart it after a renewal.

```bash
sudo systemctl enable --now gateway
curl https://mesh.example.org/health
```

## A machine that sets itself up

`trust.hypermesh.online` is such a machine. On Google Cloud:

```bash
scripts/deploy/deploy-to-gcp.sh new my-node mesh.example.org
```

This creates a Debian machine that does the rest itself: it fetches the newest release and checks its signature, makes its own identity and first block, gets its certificate, and from then on installs new releases and Debian's updates. Nobody logs in and nothing secret is sent there. It keeps its log for seven days. The addresses it needs open are in the script's first lines.

Elsewhere, copy `scripts/deploy/public-node/` and `scripts/install.sh` into one folder of a fresh Debian machine and run `sudo bash setup.sh mesh.example.org` there. It deletes that folder when it is done.

The identity is the machine's alone. If it was broken into, delete it and make another: a gateway names its node to whoever asks, so a new one is found under the same name. What was stored under the old identity is gone, unless peers keep it.

## Joining through the gateway

```bash
hypermesh --gateway mesh.example.org:8443 connect public
```

The node asks `GET /api/v1/bootstrap`:

```json
{"network_id":"mesh","node_id":"<64 hex digits>","stoq_endpoint":"mesh.example.org:9292"}
```

- The gateway's certificate has to be valid for its name and come from a public authority. For a gateway of your own, name its certificate with `--gateway-cert file.pem`. To make one for the name `gate.lan`:

  ```bash
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 365 -subj "/CN=gate.lan" \
      -addext "subjectAltName=DNS:gate.lan" -addext "basicConstraints=critical,CA:FALSE" \
      -keyout server.key -out server.crt
  ```
- The node links only to the node that was named. If another one answers there, it refuses.
- With `--network-id`, it refuses a gateway of another network.
- It remembers the answer and the certificate you named, and starts again when the gateway is away.

A node can do without a gateway: `hypermesh --bootstrap '[<address>]:9292' connect public`, or `'<node id>@[<address>]:9292'` to accept only that one.

## What a gateway answers

| Request | Answer |
|---|---|
| `/` | The page that says how to connect |
| `GET /health` | Whether nodes can join (`lets_nodes_in`), the version, how long it has been running. `backends` are separate servers behind the gateway: `down` is normal for all but `blockmatrix`, because the node does their work itself |
| `GET /api/v1/bootstrap` | See above |
| `GET /api/v1/address` | The address you are calling from |
| `GET /api/v1/ngauge/stream` | How busy the node is, as it changes (HTTP/3 only) |
| `GET /api/v1/trustchain/status` | The node's id, its root certificate, the size of its certificate log |
| `GET /api/v1/trustchain/certificates?from=<n>` | The log from entry `n` on, with its signed head. An entry about an asset that is not public shows only its hash |
| `GET /api/v1/trustchain/certificates/<serial>` | That certificate, and whether it was revoked |
| `POST /api/v1/trustchain/dns/resolve` with `{"domain": "<name>"}` | Address, asset and owner of a public asset's name |

It cannot tell who is asking, so nothing that changes something gets through: such a request is answered with `403`.

One caller, which is an IPv4 address or an IPv6 /64, may ask only so much, and so may all together. The limits are in `[limits]` of `gateway.toml` and explained in [gateway/README.md](../../gateway/README.md#limits).

## Not there yet

One gateway for several networks, passing requests on between networks, and serving your own dashboards to browsers.
