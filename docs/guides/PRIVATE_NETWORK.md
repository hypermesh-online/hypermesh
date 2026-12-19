<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Setting Up a Private HyperMesh Network

This guide covers connecting multiple devices into a private HyperMesh network without any clearnet dependency.

## Overview

A private network connects your own devices — family computers, home servers, company workstations — without relying on external services or the public internet. Sharing assets between two installations has not been demonstrated yet (`PLAN.md:133-135`).

Every HyperMesh node runs a **Device blockchain** locally from the moment it boots. This chain operates independently and requires no network connectivity. Connected nodes exchange blocks over STOQ, but this does not yet produce a shared **Network blockchain**: blocks are pushed only to the peers a node dialed at startup, peers that connect later receive none, and nodes with different genesis blocks do not converge (`blockmatrix/crate-status.toml:90`).

The privacy mode for private networks is **Private** (bounded, tracked). Every peer that completes the handshake with your node learns its node ID, FALCON-1024 public key and matrix coordinate (`stoq/src/protocol/bilateral.rs:12-13`). Private mode does not refuse inbound connections from addresses outside your peer list: the accept loop refuses only above 50 peers (`blockmatrix/src/network/accept_loop.rs:41`), and peer messages are accepted only from peers with the same network ID (`blockmatrix/src/network/peer_auth.rs:167`). Keep the STOQ port firewalled to your own devices.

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

`connect` takes the privacy mode as its argument (default `public`) and overrides the global `--privacy` flag (`blockmatrix/src/bin/node/dispatch.rs:48-49`), so `hypermesh --privacy private connect` runs in public mode. The config file `~/.hypermesh/config.toml` has a `network.privacy` key, but the node does not read it. The packaged unit `systemd/blockmatrix.service` runs `connect public --foreground` with `--network-id trustnet-test`; for a private network, change `connect public` to `connect private` in its `ExecStart`, and give every node the same `--network-id` of your own, since nodes reject peer messages from a different network ID.

In private mode the node uses the local TrustChain (`local://trustchain`): it signs its own X.509 certificate and contacts no external CA (`stoq/src/transport/certificates/trustchain_client.rs:43-57`). The certificate is not FALCON-signed; FALCON-1024 is the node's identity key in the handshake.

## Step 3: Network Discovery

### Local network (same subnet)

There is no automatic discovery in private mode. A private node dials only the peers in its bootstrap list (`blockmatrix/src/network/peer_discovery.rs:43-59`); with no peers it starts no network stack and no STOQ listener, and runs as a local-only device (`blockmatrix/src/bin/node/commands/connect.rs:111`). Every node needs at least one peer entry, including nodes on the same subnet.

### Remote devices (across subnets or VPN)

List each node's peers in `~/.hypermesh/config.toml`, or in a file passed with `--config`:

```toml
[network]
bootstrap_nodes = [
    "[fd12:3456:789a::1]:9292",
    "[fd12:3456:789a::2]:9292",
]
```

Or pass one `-b` flag per peer before the subcommand; flags replace the config list (`blockmatrix/src/bin/node/config.rs:43-45`):

```bash
hypermesh -b '[fd12:3456:789a::1]:9292' -b '[fd12:3456:789a::2]:9292' connect private
```

Use IPv6 addresses with the port. An entry that does not parse as a socket address is dropped without an error (`blockmatrix/src/bin/node/commands/node_transport.rs:72-78`). If your devices connect over a VPN, use the VPN-assigned IPv6 addresses.

### Mixed environments

Local and remote devices are configured the same way, through the bootstrap list. Peers are not treated equally: a node pushes blocks only to the peers it dialed at startup, not to peers that connected to it (`blockmatrix/crate-status.toml:90`), so list every peer on every node.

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

`status` reaches the daemon through its IPC socket (`$HYPERMESH_SOCK`, else `$XDG_RUNTIME_DIR/hypermesh/ctl.sock`, else `~/.hypermesh/ctl.sock`; `blockmatrix/src/ipc/protocol.rs:189-204`), so run it as the user that started the node. Without a reachable daemon it reports the calling user's own data directory, creating a new node identity there if none exists (`blockmatrix/src/bin/node/main.rs:90-137`).

### Check blockchain synchronization

There is no `status --blockchain` option; `hypermesh status` reports one chain height. Do not expect heights to match across peers: blocks reach only the peers a node dialed at startup, and nodes with different genesis blocks do not converge (`blockmatrix/crate-status.toml:90`).

### Check from another node

Run `hypermesh status` on each device in the network. Every node should report at least one connected peer. Matching chain heights are not expected (see above).

## Certificate Management

In private mode, certificates work as follows:

1. **Node startup**: The node signs its own X.509 certificate through `local://trustchain` and keeps a FALCON-1024 identity key in its data directory
2. **First connection**: TLS accepts any server certificate, and servers request no client certificate; the two nodes then run the bilateral handshake, which binds each node ID to its FALCON-1024 key with a nonce challenge
3. **Trust establishment**: A node that completes the handshake is kept in an in-memory table of authenticated peers (node ID, public key, coordinate, network ID); its certificate is not stored, and the entry expires after one hour (`blockmatrix/src/network/peer_auth.rs:18-49`)
4. **Ongoing**: Certificates are not rotated: the rotation check has no caller outside a test (`stoq/src/transport/certificates/mod.rs:56`)

There is no central certificate authority in a private network, and certificates carry no trust: peer identity comes from the bilateral handshake, whose signature is not yet bound to the QUIC session and whose replay controls are an open gate (`stoq/crate-status.toml:17`). This is the P2P trust model (`local://trustchain`).

### Inspecting certificates

There is no command that lists peer certificates. `hypermesh trustchain certs` calls `trustchain.certificates`, which the daemon does not register (`blockmatrix/src/bin/node/dispatch.rs:502`).

### Revoking a peer

There is no revocation. `hypermesh trustchain revoke <cert_id>` calls `trustchain.revoke`, which the daemon does not register (`blockmatrix/src/bin/node/dispatch.rs:522`), and nothing broadcasts revocations. If a device is lost or compromised, remove it from every node's bootstrap list and block its address at your firewall; the network ID is the only other membership check.

## No Clearnet Required

A private HyperMesh network operates entirely without clearnet access:

- **No DNS**: Nodes address each other by IPv6 directly
- **No external CA**: Each node signs its own certificate through `local://trustchain`
- **No gateway registration**: The node dials only its bootstrap list and does not contact the public gateway at `trust.hypermesh.online`
- **No public blockchain**: Blocks go only to peers on your bootstrap lists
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

### Blockchain sync stalls

- Run `hypermesh status` to check the chain height; heights are not expected to converge (Step 4)
- Restart the lagging node: `sudo systemctl restart blockmatrix`
- Check logs for errors: `journalctl -u blockmatrix --no-pager -n 50`

## Next Steps

- [Running a Private Catalog](PRIVATE_CATALOG.md) — design target; its commands do not exist yet
- [Private Network Integration](PRIVATE_INTEGRATION.md) — design target; federation is not implemented
