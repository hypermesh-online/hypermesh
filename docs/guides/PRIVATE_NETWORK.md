<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# A Network of Your Own

Your own machines, linked directly to each other. Nothing outside is needed: no gateway, no name service, no certificate authority, no internet.

## Set it up

1. [Install](INSTALL.md) HyperMesh on every machine.
2. Give the network a name, and each node the address of at least one other:

   ```bash
   hypermesh --network-id cedarlane -b '[fd12:3456:789a::2]:9292' connect private
   ```

   The node runs until you stop it, so use a second terminal for the commands below.
3. Keep UDP port 9292 open between your machines, and **closed to everybody else**.

**The name is not a password.** A node takes messages only from nodes that give the same name, but whoever knows the name and reaches the port can link to yours. The firewall is what keeps others out.

A private node looks for nobody by itself. Without the address of another node it does not use the network at all, not even to listen. Which of two nodes dials the other makes no difference.

Instead of options you can write `~/.hypermesh/config.toml`; options come first:

```toml
[network]
bootstrap_nodes = ["[fd12:3456:789a::1]:9292", "<node id>@[fd12:3456:789a::2]:9292"]
```

With `<node id>@` only that node is accepted there. Machines in different places can use the addresses of a VPN, or their public ones as in [How to connect](ONBOARDING.md#4-give-it-to-somebody).

### As a service

`sudo systemctl edit --full blockmatrix`: in `ExecStart`, change `connect public` to `connect private` and `mesh` to your name, add the `-b` options, and take `--reflector` away or leave it (with it, the node tells its peers of each other's assets, and passes the pieces on).

### With a gateway of your own

Then only one address has to be known, and nobody needs a list. See [Running a gateway](PUBLIC_ENDPOINTS.md#joining-through-the-gateway).

```bash
hypermesh --gateway gate.lan:8443 --gateway-cert gateway.pem connect private
```

## See that it works

```bash
hypermesh peer list            # on every node: who it is linked to
hypermesh store report.pdf     # on one
hypermesh asset list           # on another: within seconds, the asset and its owner
```

There is no common ledger. Every node has its own history, and shows its peers the part that is about assets on the network.

A node started with `connect private` encrypts what it stores. The others keep the pieces, and learn that the file is there, its size, when it was stored and whose it is, but not its name or content. To let somebody read it, [share it](ONBOARDING.md#4-give-it-to-somebody).

## Certificates for your services

Every node is the certificate authority of its own assets. To give a service a name and a certificate that ordinary TLS programs understand:

```bash
# on the owner of the asset
hypermesh dns register shop.cedarlane --addr fd12:3456:789a::2 --asset <asset-id>
hypermesh share send <asset-id> --with <node-id>
# on the machine that runs the service, after accepting the share
hypermesh trustchain issue <asset-id> --from <owner's node id> --name shop.cedarlane --address fd12:3456:789a::2
```

The last command says where the certificate, its key and the owner's root lie. The service uses the first two, and its clients trust the third. The certificate is good as long as the share, 24 hours unless `--valid-for` says otherwise.

`hypermesh trustchain certs` lists what the node issued and has, `validate <file>` asks the issuer whether a certificate still stands, `log [node]` shows everything a node issued and revoked.

## Letting somebody go

```bash
hypermesh peer disconnect <node-id>                      # on every node
hypermesh share revoke <asset-id> --with <node-id>       # on the owner, for each asset
```

The first ends the link, and refuses the node until you `peer connect` to it again. The second gives it no new key and revokes its certificates for the asset. What it has read, it can keep; a key it holds works until it ends. A TLS client that does not ask the issuer takes a revoked certificate until that ends too.

## When something is wrong

| What you see | What to look at |
|---|---|
| 0 peers | IPv6 on both machines, UDP 9292 between them, the same `--network-id`, and an address on at least one of the two. `hypermesh --debug ...` says what fails |
| A file is stored, but the other node does not list it | `hypermesh peer list` on both. A file stored with `--scope device` is told to nobody |
| `waiting` after `share send` | The two are not linked at this moment. The invite goes out by itself once they are |

## Next

- [Types and packages](PRIVATE_CATALOG.md)
- [What each key protects](../PQKD.md)
- [Connecting networks with each other](../plans/network-federation.md): a plan, not built
