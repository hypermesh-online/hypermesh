<!-- Copyright (c) 2026 Hypermesh Foundation. All rights reserved. -->

# Joining the HyperMesh Network

This guide walks you through joining the public HyperMesh mesh network. By the end, your node will be running and will have tried to connect to the bootstrap node at `trust.hypermesh.online`. That public alpha has not been verified since 2026-11-09: health probes timed out (`reports/alpha-exposure-2026-11-09.md`; see also the [evidence index](../REMEDIATION_EVIDENCE_INDEX.md)), so a successful join is not currently confirmed.

**Time**: ~5 minutes
**Requirements**: Linux x86_64, Rust toolchain (no verified release binary is currently available)

---

## 1. Get the Binary

### Option A: Download release (not currently available)

Verified installation from a published release is not available. Observed on 2026-11-19, the latest published tag `v0.1.0-alpha` carries one legacy archive, `hypermesh-v0.1.0-alpha-x86_64-linux.tar.gz`, and no binary checksum manifest; it has no `hypermesh-linux-x86_64` asset. Build from source (Option B). To install a locally built binary, see the [private offline install](INSTALL.md#private-offline-install).

### Option B: Build from source

```bash
git clone https://github.com/hypermesh-online/hypermesh.git
cd hypermesh
sudo apt install clang lld pkg-config    # Ubuntu/Debian
cargo build --release -p blockmatrix
# Binary at: target/release/hypermesh
```

For a portable static binary (no glibc dependency):

```bash
rustup target add x86_64-unknown-linux-musl
C_INCLUDE_PATH=/usr/include cargo build --release --target x86_64-unknown-linux-musl -p blockmatrix
# Binary at: target/x86_64-unknown-linux-musl/release/hypermesh
```

---

## 2. Start Your Node

### Join the public network

```bash
hypermesh --privacy public --bootstrap "[2600:1900:4001:cf7::]:9292" connect
```

If you know only a network's gateway, name that instead; the node asks it which network this is and
which node to connect to, and accepts no other node there:

```bash
hypermesh --gateway trust.hypermesh.online:8443 connect public
```

(See [Joining through the gateway](PUBLIC_ENDPOINTS.md#joining-through-the-gateway). It is tested on
one machine; the public gateway itself is unverified since 2026-11-09.)

That's it. Your node will:

1. Create a genesis block (your sovereign blockchain starts immediately)
2. Write the system types, then assess your hardware and register CPU/memory/storage/GPU as assets of those types
3. Generate a self-signed TLS certificate (no CA dependency needed)
4. Connect to `trust.hypermesh.online` via STOQ (QUIC/IPv6)
5. Complete a bilateral Proof of State handshake with the bootstrap node
6. Start the IPC daemon (other CLI commands talk to the running daemon)
7. Begin accepting connections from other peers

Steps 4 and 5 need the public alpha to be reachable, which is unverified since 2026-11-09. If the bootstrap node does not answer, the node logs the failure and keeps running locally.

You should see:

```
INFO  No persisted state found, initializing fresh node at (<x>, <y>, <z>)
INFO  Created genesis block: <hash>
INFO  Registered hardware + identity assets in block #1 (hash: <hash>)
INFO  Connected to [2600:1900:4001:cf7::]:9292 with adaptive optimization
INFO  Successfully connected to node <peer_id> at (0,0,0)
INFO  Node running in PrivacyMode { scope: Unbounded, tracked: true } mode
INFO  IPC server listening
INFO  Starting to accept incoming connections
```

### Disconnect

```bash
hypermesh disconnect
```

This gracefully stops the daemon, cleans up the IPC socket, and saves state.

### Run as a background service

Create a systemd unit (optional):

```bash
sudo tee /etc/systemd/system/hypermesh.service << 'EOF'
[Unit]
Description=HyperMesh Node
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/hypermesh --privacy public --stoq-port 9292 --bootstrap "[2600:1900:4001:cf7::]:9292" connect --foreground
Restart=on-failure
RestartSec=5
User=nobody
LimitNOFILE=65536
Environment=RUST_LOG=info

[Install]
WantedBy=multi-user.target
EOF

sudo systemctl enable --now hypermesh
```

---

## 3. Verify Your Connection

Check your node is connected to the mesh:

```bash
# Check status (talks to daemon via IPC)
hypermesh status

# View logs (if running as a service)
journalctl -u hypermesh -f

# You should see periodic status lines:
#   INFO Connected nodes: 1
#   INFO   - Node db27f030 at (0,0,0)
```

---

## 4. Register a DNS Name

Register a name for your node on the blockchain:

```bash
hypermesh dns register my-node --addr fd00::1
```

This records the name on your node's own chain, with or without a running daemon. Peers do not learn of it. To name a node at start-up, pass `--name my-node` before `connect`.

```bash
# List your registered names
hypermesh dns list

# Resolve a name
hypermesh dns resolve my-node
```

---

## 5. Store and Fetch Files

Store a file through the asset pipeline (Compress -> Encrypt -> Shard -> Distribute):

```bash
# Store a file — creates shards (a running daemon also distributes them to connected peers)
hypermesh store /path/to/file.txt

# It prints JSON (asset_id, privacy, scope, shard_count, ...); the log goes to
# standard error. --privacy private|public and --scope network|device decide who
# can read the asset and whether peers hear of it. Without a running daemon it
# is stored for this device only.
```

Fetch it back:

```bash
hypermesh fetch <asset_id> --output /path/to/recovered.txt
```

`fetch` works with or without a running daemon and finds what either of them stored. Without one there is no network, so enough shards must be on this device. Assets stored without a daemon before 2026-12-27 are in `~/.hypermesh/shard_maps/` and are still found there.

A connected peer can `fetch` a public asset right away; a private one has to be shared with it (`hypermesh share send <asset_id> --with <node-id>`).

Private assets are encrypted with Kyber-1024; public ones are stored as cleartext shards. Without `--privacy`, an asset is as private as the mode the node runs in. Reed-Solomon parameters scale with asset size: 4+2 below 1 MB, 10+4 from 1 MB up to 100 MB, and larger sets above that. The erasure code needs any `k` of the `k+m` shards (4 of 6, or 10 of 14), and `hypermesh fetch` uses whichever it can get, from disk or from peers.

---

## 6. Register a Domain

Create a domain that maps to a Network-scope blockchain:

```bash
# Register a top-level domain
hypermesh domain register my-org --privacy public

# Create a sub-domain
hypermesh domain create dev.my-org --privacy private

# List your domains
hypermesh domain list

# Invite a peer to join your domain
hypermesh domain invite my-org --peer <node_id>

# Join a domain (with invitation token)
hypermesh join my-org --invite <token>
```

A domain is recorded as an asset on your node's chain. The network it is meant to stand for is not built yet: registering creates no shared chain, and joining does not check the invitation.

---

## 7. Privacy Modes

HyperMesh supports three privacy modes at the transport layer:

| Mode | `connect` argument | Behavior |
|------|------|----------|
| **Private** | `connect private` | Localhost only, no network unless `--bootstrap` peers are given |
| **Anonymous** | `connect anonymous` | Ephemeral certs, untracked connections; accepts incoming connections only (bootstrap peers are not dialed) |
| **Public** | `connect public` (default) | Full mesh participation, discoverable |

Privacy mode controls transport behavior. Your local blockchain runs regardless of mode. The mode is the argument to `connect`; it replaces whatever the global `--privacy` flag says, and it defaults to `public`.

```bash
# Start in anonymous mode (encrypted but untracked)
hypermesh connect anonymous

# Start in private mode (no network, localhost only)
hypermesh connect private
```

`hypermesh set-privacy <mode>` does not change a running node: the daemon registers no `set_privacy` IPC method, so the command returns an RPC error, and without a daemon the mode it sets is not persisted. Stop the node and start it again with `hypermesh connect <mode>`.

---

## 8. Node Configuration

### TOML config file

Initialize a config file:

```bash
hypermesh config init
# Creates ~/.hypermesh/config.toml
```

View and modify configuration:

```bash
# Show full config
hypermesh config show

# Get a specific value
hypermesh config get network.stoq_port

# Set a value
hypermesh config set network.bootstrap_nodes '["[2600:1900:4001:cf7::]:9292"]'
hypermesh config set network.stoq_port 9300
```

The node reads these keys from the file: `node.coord_x/y/z`, `node.data_dir`, `network.stoq_port`, `network.bootstrap_nodes`, `network.reflector`, `network.gone_after`, `lend.storage`, `lend.peers` and `lend.keep`. A CLI flag set to a non-default value overrides the file. The privacy mode is not read from the file: it is the `connect` argument.

### Storage you lend

Peers store shards of their assets on your disk, and you on theirs. How much, and whose, is up to you:

```bash
hypermesh config set lend.storage 25%      # a share of the disk your data is on, up to 100%
hypermesh config set lend.storage 50GB     # or a size; 0 lends nothing
hypermesh config set lend.peers '["<node id>"]'   # only these nodes; [] is every peer of your network
```

- Without a setting it is 10 %. A change counts from the next start.
- The last 5 % of the disk, or the last 10 GB of a large one, are never lent, whatever you set.
- Your own assets, and those you fetch, do not count.
- `hypermesh status` shows how much is lent (`lending`). A peer that is refused learns that you lend no more, not how full your disk is.
- What peers have already stored stays, even if you lend less, until its owner says it is no longer needed or has not asked for it for 30 days (`lend.keep`, such as `7d`). Owners ask about once an hour, so less than a few hours gives up what they still want.

`hypermesh store` tells you the same from the other side: `distributed` says how many shards your peers keep, and which peers took none and why.

### Who keeps your assets

Your node has every shard of what you store, and gives each to a peer as well. It asks those peers about once an hour whether they still have them, and lets them prove it for a few. What a peer has lost goes to another. So does what it kept, once it has not answered for 24 hours in which others did, or when you disconnect from it:

```bash
hypermesh config set network.gone_after 3d   # wait longer before copying: a number and s, m, h or d
hypermesh asset info <asset id>              # shards_kept_by: which node keeps each shard
```

What you store while no peer is connected goes out within a minute of one connecting.

### Matrix coordinates

By default the node's matrix cell is derived from its device identity. Override it to join a specific position in the 3D matrix topology:

```bash
hypermesh --coord-x 10 --coord-y 20 --coord-z 5 --privacy public \
  --bootstrap "[2600:1900:4001:cf7::]:9292" connect
```

Coordinates affect routing — nodes closer in matrix space are preferred for shard distribution and block relay. Leave all three at `0` (the default) to keep the derived cell.

### Custom STOQ port

```bash
hypermesh --stoq-port 9300 --privacy public \
  --bootstrap "[2600:1900:4001:cf7::]:9292" connect
```

### Data directory

```bash
hypermesh --data-dir /var/lib/hypermesh --privacy public \
  --bootstrap "[2600:1900:4001:cf7::]:9292" connect
```

Node state (genesis block, blockchain, certificates, DNS records) persists to this directory. On restart, the node resumes from where it left off.

### Reflector mode

Run as a public relay that accepts and relays connections:

```bash
hypermesh --reflector --privacy public --stoq-port 9292 connect --foreground
```

Reflector nodes join the Network scope blockchain and participate in block sync coordination.

### JSON output

`--json` is accepted by every command. `status`, `update` and the service commands (`caesar`, `trustchain`, `n-gauge`, `catalog`, `gateway`, `share`, `message`) use it for machine-parseable output; replies from a running daemon are printed as JSON either way. Answers go to standard output and the log to standard error:

```bash
hypermesh --json status
hypermesh --json caesar balance
```

---

## 9. Dashboards

Create and deploy scope-aware dashboards:

```bash
# Scaffold a new dashboard project
hypermesh dashboard init my-dashboard

# Deploy a dashboard
hypermesh dashboard deploy ./my-dashboard

# List deployed dashboards
hypermesh dashboard list

# Get dashboard info
hypermesh dashboard info my-dashboard
```

A dashboard has two scopes: `public` (landing page) and `private` (the full node UI). `list` and `info` need the running daemon. Deploying registers and stores the dashboard on the node; the node no longer serves it over HTTP (see the [Custom Dashboard Guide](CUSTOM_DASHBOARD.md)).

---

## 10. Firewall

HyperMesh uses QUIC (UDP) over IPv6. Allow your STOQ port:

```bash
# If using ufw
sudo ufw allow 9292/udp

# If using iptables
sudo ip6tables -A INPUT -p udp --dport 9292 -j ACCEPT
```

Only expose the STOQ port if you want other nodes to connect to you. Outbound connections work without firewall changes.

---

## CLI Reference

| Command | Description |
|---------|-------------|
| `hypermesh connect` | Connect to the mesh (starts daemon) |
| `hypermesh disconnect` | Disconnect from the mesh (stops daemon) |
| `hypermesh status` | Show node status (blockchain height, connected peers) |
| `hypermesh set-privacy <mode>` | Request a privacy mode change (no lasting effect: the daemon has no `set_privacy` IPC handler and the mode is not persisted) |
| `hypermesh store <path>` | Store a file as a sharded asset; `--privacy`, `--scope` |
| `hypermesh fetch <id> [-o path]` | Fetch and reconstruct an asset; without `-o`, print it |
| `hypermesh asset write <type> <file>` | Write a value of a type from the catalog |
| `hypermesh asset read <id>` | Read a value and check it against its type |
| `hypermesh asset list` | List the assets this node has or has learned of |
| `hypermesh catalog browse`, `search`, `info`, `publish` | List, find, show and publish types |
| `hypermesh peer list` | List connected and dropped peers |
| `hypermesh peer connect <address>` | Connect to a peer; `--node-id` to accept only that node |
| `hypermesh peer disconnect <node-id>` | Drop a peer and keep it out until connected to again |
| `hypermesh share send <id> --with <node-id>` | Share an asset; `--valid-for` sets for how long |
| `hypermesh share inbox`, `accept`, `reject`, `revoke` | Answer invites, or end a share |
| `hypermesh dns register <name>` | Register a DNS name on the blockchain |
| `hypermesh dns resolve <name>` | Resolve a blockchain DNS name |
| `hypermesh dns list` | List all registered DNS names |
| `hypermesh domain register <name>` | Register a domain on this node's chain |
| `hypermesh domain create <name>` | Create a sub-domain |
| `hypermesh domain list` | List registered domains |
| `hypermesh domain nodes <name>` | Show nodes in a domain |
| `hypermesh domain invite <name>` | Generate an invitation token |
| `hypermesh join <network>` | Join a domain network |
| `hypermesh config show` | Show current configuration |
| `hypermesh config get <key>` | Get a config value |
| `hypermesh config set <key> <val>` | Set a config value |
| `hypermesh config init` | Create default config file |
| `hypermesh dashboard init [name]` | Scaffold a dashboard project |
| `hypermesh dashboard deploy <path>` | Deploy a dashboard |
| `hypermesh dashboard list` | List deployed dashboards |
| `hypermesh dashboard info <name>` | Get dashboard details |

### Global options

| Option | Default | Description |
|--------|---------|-------------|
| `--privacy <mode>` | `private` | Privacy mode: private, anonymous, public (replaced by the `connect` argument, which defaults to `public`) |
| `--bootstrap <addr>` | none | Peer to keep a link to: `[ipv6]:port`, or `<node id>@[ipv6]:port` to accept only that node (can repeat) |
| `--gateway <host:port>` | none | Join the network of this gateway ([how](PUBLIC_ENDPOINTS.md#joining-through-the-gateway)) |
| `--gateway-cert <file>` | public authorities | Certificate to trust the gateway by |
| `--network-id <name>` | `trustnet-test` | Network to belong to; peers of another one get nothing |
| `--stoq-port <port>` | `9292` | STOQ listener port (UDP/QUIC) |
| `--coord-x/y/z <n>` | `0` | Matrix cell override (`0` on all three: derive the cell from the device identity) |
| `--reflector` | off | Run as a public relay node |
| `--data-dir <path>` | `~/.blockmatrix` | Persistent state directory |
| `--config <path>` | `~/.hypermesh/config.toml` | Custom config file path |
| `--json` | off | Machine-parseable JSON output |
| `--debug` | off | Enable debug-level logging |

---

## How It Works

### Bootstrap sequence

1. **Genesis**: Your node registers its sovereign Device Identity asset chain with a unique genesis block in its local BlockMatrix index — no network required
2. **Types and hardware**: The system types are written to the chain; then CPU, memory, storage, GPU are detected and registered as sovereign asset chains
3. **Self-signed certificate**: Generated locally via TrustChain — no external CA needed
4. **QUIC connection**: Encrypted tunnel to bootstrap peer using self-signed cert
5. **PoS handshake**: Bilateral Proof of State exchange — your node proves its state, the peer proves theirs
6. **IPC daemon**: Unix socket server starts, enabling CLI commands to talk to the running node
7. **Mesh participation**: Asset chains are presented to peers, shards distribute

TLS provides encryption. Proof of State provides authentication. No certificate authority, DNS server, or external dependency is required to bootstrap trust.

### What gets persisted

| Data | Location | Survives restart |
|------|----------|-----------------|
| Genesis block | `<data-dir>/<node-id>/blockchain/` | Yes |
| Blockchain (all blocks) | `<data-dir>/<node-id>/blockchain/` | Yes |
| Certificate | `<data-dir>/<node-id>/certificate.json` | Yes |
| DNS records | `<data-dir>/<node-id>/dns_records.json` | Yes |
| Domain registrations | `<data-dir>/<node-id>/domain_registrations.json` | Yes |
| Shard maps | `<data-dir>/shard_maps/` | Yes |
| Share invites, messages | `<data-dir>/<node-id>/inbox/`, `<data-dir>/<node-id>/messages/` | Yes |
| Keys: handed out, and borrowed | `<data-dir>/grants/`, `<data-dir>/lent_keys/` | Yes |
| Assets learned of from peers | `<data-dir>/<node-id>/received/` | Yes |
| Dropped peers | `<data-dir>/dropped_peers.json` | Yes |
| What a gateway said last | `<data-dir>/gateway_entry.json` | Yes |
| Shard data | `<data-dir>/<node-id>/shards/` and `<asset_id>/` beside each shard map | Yes |
| Config | `~/.hypermesh/config.toml` | Yes |

`<node-id>` is the device identity in hex; the identity keys are in `<data-dir>/identity/`. Other users of the machine cannot open the data folder.

`<data-dir>/identity/recovery_secret` is made on the first start. Keep a copy away from this machine: your node's chain carries a commitment to it, so that a later version can let you prove the node was yours after its keys are lost. No command does that yet.

### Network architecture

```
Your Node                          trust.hypermesh.online
+------------------+               +------------------+
| Device Blockchain|               | Device Blockchain|
| (sovereign)      |               | (sovereign)      |
|                  |   STOQ/QUIC   |                  |
| STOQ Transport   |<=============>| STOQ Transport   |
|  port 9300       |   IPv6 only   |  port 9292       |
|                  |               |  (reflector)     |
| PoS Handshake    |  bilateral    | PoS Handshake    |
| Asset Chains     |<=============>| Asset Chains     |
| Shard Transport  |               | Shard Transport  |
| IPC Daemon       |               | IPC Daemon       |
+------------------+               +------------------+
```

Every node maintains its own sovereign blockchain. Network participation is voluntary. Your data stays on your machine unless you explicitly distribute it.

---

## Troubleshooting

### "IPv4 connections are not supported - STOQ is IPv6-only"

HyperMesh is IPv6-only. Ensure your system has IPv6 connectivity:

```bash
ip -6 addr show scope global
# Should show at least one global IPv6 address
```

If you only have IPv4, you may need to enable IPv6 on your network or use a tunnel.

### Connection timeout to bootstrap node

Check that UDP port 9292 is reachable:

```bash
# Test IPv6 connectivity
ping6 2600:1900:4001:cf7::
```

If behind a firewall, ensure outbound UDP to port 9292 is allowed.

### "was written by an alpha version" or "by a newer version" on start

The data folder has a format that this version does not read. Nothing in it was changed. Start the version that wrote it, or move the data folder away to begin anew.

### "Chain integrity violation" on restart

A stored block does not match its hash: the data was damaged or changed. To begin anew, clear the node state (this also removes the node identity, and asks for confirmation):

```bash
hypermesh destroy
```

The node will create a fresh identity and genesis block on next start.

### Node connects but shows 0 peers

Your node connected at the QUIC level but the PoS handshake may have failed. Check logs with `--debug`:

```bash
hypermesh --debug --privacy public --bootstrap "[2600:1900:4001:cf7::]:9292" connect
```

---

## Next Steps

- [Setting Up a Private Network](PRIVATE_NETWORK.md) — connect your own devices
- [Running a Private Catalog](PRIVATE_CATALOG.md) — distribute packages within your mesh
- [Exposing Public Endpoints](PUBLIC_ENDPOINTS.md) — make services accessible via gateway
- [Full Installation Guide](INSTALL.md) — private offline install of a locally built binary, plus multi-service reference notes
