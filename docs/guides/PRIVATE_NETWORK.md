<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Setting Up a Private HyperMesh Network

This guide covers connecting multiple devices into a private HyperMesh network without any clearnet dependency.

## Overview

A private network connects your own devices — family computers, home servers, company workstations — without relying on external services or the public internet. It is tested between nodes on one machine (`tests/e2e/run.sh`); a run between two machines is not recorded yet.

Every HyperMesh node runs a **Device blockchain** locally from the moment it boots. This chain operates independently and requires no network connectivity. Connected nodes with the same `--network-id` tell each other, by default, of the assets they stored: each asset has its own signed chain, and its owner presents that chain to every connected peer. There is no shared network blockchain to converge on. What else a node records (messages, invites, names) stays with it.

The privacy mode for private networks is **Private** (bounded, tracked). Every peer that completes the handshake with your node learns its node ID, FALCON-1024 public key and matrix coordinate (`stoq/src/protocol/bilateral.rs`). Private mode does not refuse inbound connections from addresses outside your peer list: the accept loop refuses only above 50 peers (`blockmatrix/src/network/accept_loop.rs`), and peer messages are accepted only from peers with the same network ID (`blockmatrix/src/network/peer_auth.rs`). Keep the STOQ port firewalled to your own devices.

## Step 1: Install on All Devices

Install HyperMesh on every device that will join the network. Follow the [Installation Guide](INSTALL.md) on each machine.

Minimum device requirements:

- 1 Mb/s network connectivity (between devices)
- 50 GB available storage
- 4 GB RAM
- 2-core CPU at 1 GHz

These are protocol minimums. More resources allow the node to contribute more to the mesh and handle larger assets.

## Step 2: Configure Privacy Mode

On each node, start the node with `private` as the argument to `connect`:

```bash
hypermesh connect private
```

`connect` takes the privacy mode as its argument (default `public`) and overrides the global `--privacy` flag (`node/src/dispatch.rs`), so `hypermesh --privacy private connect` runs in public mode. The config file `~/.hypermesh/config.toml` has a `network.privacy` key, but the node does not read it. The packaged unit `systemd/blockmatrix.service` runs `connect public --foreground` with `--network-id trustnet-test`; for a private network, change `connect public` to `connect private` in its `ExecStart`, and give every node the same `--network-id` of your own, since nodes reject peer messages from a different network ID.

In private mode the node uses the local TrustChain (`local://trustchain`): it signs its own X.509 certificate and contacts no external CA (`stoq/src/transport/certificates/trustchain_client.rs`). The certificate is not FALCON-signed; FALCON-1024 is the node's identity key in the handshake.

## Step 3: Network Discovery

### Local network (same subnet)

There is no automatic discovery in private mode. A private node dials only the peers in its bootstrap list (`blockmatrix/src/network/peer_discovery.rs`); with no peers it starts no network stack and no STOQ listener, and runs as a local-only device (`node/src/commands/connect.rs`). Every node needs at least one peer entry, including nodes on the same subnet.

### Remote devices (across subnets or VPN)

List each node's peers in `~/.hypermesh/config.toml`, or in a file passed with `--config`:

```toml
[network]
bootstrap_nodes = [
    "[fd12:3456:789a::1]:9292",
    "[fd12:3456:789a::2]:9292",
]
```

Or pass one `-b` flag per peer before the subcommand; flags replace the config list (`node/src/config.rs`):

```bash
hypermesh -b '[fd12:3456:789a::1]:9292' -b '[fd12:3456:789a::2]:9292' connect private
```

Use IPv6 addresses with the port. Write `<node id>@[address]:port` to accept only that node there. An entry that does not parse is skipped with a warning in the log (`node/src/commands/node_transport.rs`). If your devices connect over a VPN, use the VPN-assigned IPv6 addresses.

### Through a gateway of your own

One node with a [gateway](PUBLIC_ENDPOINTS.md#joining-through-the-gateway) beside it can let the others in, so that they need no list of peers:

```bash
hypermesh --gateway '[fd12:3456:789a::1]:8443' --gateway-cert gateway.pem connect private
```

### Mixed environments

Local and remote devices are configured the same way, through the bootstrap list. It does not matter which of two nodes dials the other: assets are presented both ways, and a node that joins later learns of what is already there.

## Step 4: Verify the Mesh

Once all devices are running and configured, check each node.

### Check connected peers

```bash
hypermesh status
```

With the daemon running, this shows:

- Your node's ID and matrix coordinate
- The number of connected peers (a count, not a list)
- The chain height
- The privacy mode (`scope: Bounded, tracked: true` for Private) and uptime

`hypermesh peer list` names the peers, their addresses and matrix cells.

`status` reaches the daemon through its IPC socket (`$HYPERMESH_SOCK`, else `$XDG_RUNTIME_DIR/hypermesh/ctl.sock`, else `~/.hypermesh/ctl.sock`; `blockmatrix/src/ipc/protocol.rs`), so run it as the user that started the node. Without a reachable daemon it reports the calling user's own data directory, creating a new node identity there if none exists (`node/src/main.rs`).

### Check blockchain synchronization

Store a file on one node and look for its id on another:

```bash
hypermesh store ./report.pdf          # on node A, prints the asset id
```

Within a few seconds node B lists it, with A as its owner:

```bash
hypermesh asset list                  # on node B
```

 Chain heights are not expected to match: each node has its own chain.

### Check from another node

Run `hypermesh status` on each device in the network. Every node should report at least one connected peer.

## Certificate Management

In private mode, certificates work as follows:

1. **Node startup**: The node signs its own X.509 certificate through `local://trustchain` and keeps a FALCON-1024 identity key in its data directory
2. **First connection**: TLS encrypts with a post-quantum hybrid key exchange (X25519MLKEM768) but accepts any certificate; the two nodes then run the bilateral handshake, which binds each node ID to its FALCON-1024 key and to this one connection
3. **Trust establishment**: A node that completes the handshake is kept in an in-memory table of authenticated peers (node ID, public key, coordinate, network ID); its certificate is not stored, and the entry expires after one hour (`blockmatrix/src/network/peer_auth.rs`)
4. **Ongoing**: Certificates are not rotated: the rotation check has no caller outside a test (`stoq/src/transport/certificates/mod.rs`)

There is no central certificate authority in a private network, and certificates carry no trust: peer identity comes from the bilateral handshake. This is the P2P trust model (`local://trustchain`). What each key protects is in [Post-Quantum Key Distribution](../PQKD.md).

### Inspecting certificates

The certificates above only encrypt the links between nodes. For a service of your own, get one for the asset behind it. Every node is the authority of its own assets:

```bash
# on the owner
hypermesh dns register shop.cedarlane --addr fd00::2 --asset <asset-id>
hypermesh share send <asset-id> --with <node-id>
# on the node that runs the service
hypermesh trustchain issue <asset-id> --from <owner's node-id> --name shop.cedarlane --address fd00::2
```

The last command prints where the certificate, its key and the owner's root lie; a TLS server reads the first two, its clients trust the third. The certificate is good as long as the share (24 hours unless `--valid-for` says otherwise). `hypermesh trustchain certs` lists what this node issued and holds, `validate <file>` asks the issuer whether a certificate stands, and `log [node]` shows what a node issued and revoked.

### Dropping a peer

```bash
hypermesh peer disconnect <node-id>
```

The node ends the connection, dials that peer no more and refuses it when it calls, also after a restart, until you `hypermesh peer connect '[address]:9292'` again. It holds for the node you run it on, so run it on every node. What the peer already has, it keeps: shards, the list of assets it learned of, and keys until they expire. End what you shared with it as well: `hypermesh share revoke <asset-id> --with <node-id>`.

That also revokes its certificates for the asset; `hypermesh trustchain revoke <serial>` revokes a single one. A TLS client that does not ask the issuer accepts a revoked certificate until it ends. A node's identity cannot be revoked.

## No Clearnet Required

A private HyperMesh network operates entirely without clearnet access:

- **No DNS**: Nodes address each other by IPv6 directly
- **No external CA**: Each node signs its own certificate through `local://trustchain`
- **No gateway registration**: The node dials only its bootstrap list, and contacts a gateway only when started with `--gateway`
- **No public blockchain**: Asset chains go only to connected peers with your network ID
- **No CAESAR rewards**: No shipped path pays CAESAR rewards in any mode

If you later want to bridge your private network to another network or the public mesh, see the [Private Network Integration](PRIVATE_INTEGRATION.md) guide; it is a design target, and federation is not implemented.

## Troubleshooting

### Nodes cannot reach each other on the local network

- Verify IPv6 is enabled on all interfaces
- Check that every node has at least one bootstrap peer; a private node without one starts no STOQ listener
- Ensure port 9292/udp is open between devices

### Remote peers fail to connect

- Verify the peer address and port are correct, in `[ipv6]:port` form
- Confirm STOQ port 9292 is reachable from the remote device
- Check that both nodes were started with `connect private` and the same `--network-id`

### A node does not learn of an asset

- Run `hypermesh status` on both nodes: they must report a connected peer, and use the same `--network-id`
- Restart the lagging node: `sudo systemctl restart blockmatrix`
- Check logs for errors: `journalctl -u blockmatrix --no-pager -n 50`

## Next Steps

- [Running a Private Catalog](PRIVATE_CATALOG.md) — design target; its commands do not exist yet
- [Private Network Integration](PRIVATE_INTEGRATION.md) — design target; federation is not implemented
