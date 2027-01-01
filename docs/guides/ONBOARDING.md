<!-- Copyright (c) 2026 Hypermesh Foundation. All rights reserved. -->

# How to Connect

From nothing to a node on the public network, a file stored, and one given to somebody else. Ten minutes.

This is a beta. Keep another copy of whatever matters to you.

## What you need

- A 64-bit Linux machine, x86 or ARM.
- **IPv6.** Nodes speak nothing else. `curl -6 https://trust.hypermesh.online/api/v1/address` answers with your address if you have it. If it does not, look for IPv6 in the settings of your router, or ask your provider.
- No open port. To let strangers' nodes call yours, see [Running a public node](PUBLIC_ENDPOINTS.md).

## 1. Install

```bash
curl -sSfL https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | sudo bash
```

It checks our signature before it unpacks anything, and starts nothing. It puts the programs `hypermesh` and `gateway` in `/usr/local/bin`, and where there is systemd it adds a user `hypermesh` and two services, both switched off. Other ways, and how to remove it: [Installing HyperMesh](INSTALL.md).

## 2. Connect

**Your node lends 10 % of this disk to the others from the first minute**, as they lend theirs to you. If you want another share, or none, say so first ([more about it](#5-what-you-lend)):

```bash
hypermesh config set lend.storage 5GB
```

Then:

```bash
hypermesh --gateway trust.hypermesh.online:8443 connect public
```

The gateway tells your node which network it is and whom to connect to; your node checks the gateway's certificate and then accepts only the node that was named. `Connected to the network` tells you that it worked. From then on `hypermesh connect public` is enough: the node goes back there by itself, also when the gateway is away.

The node runs in this terminal until you stop it with Ctrl-C or `hypermesh disconnect`. Use a second one for everything below, or run it [as a service](INSTALL.md#as-a-service).

The first start makes your node's identity. It stays on your machine, in `~/.blockmatrix`.

```bash
hypermesh status          # your node id, how many peers, what you lend
hypermesh peer list       # who they are
hypermesh disconnect      # stops the node
```

## 3. Store a file and get it back

**What you store cannot be deleted yet**, neither from your node nor from those that keep pieces of it. Others can always read what you stored as public.

```bash
hypermesh store letter.txt --privacy private     # answers with its asset_id: write it down
hypermesh fetch <asset-id> -o copy.txt
```

| | Who can read it | What others see |
|---|---|---|
| `--privacy private` | You, and those you share it with. It is encrypted before it leaves your machine | Nothing. The nodes that keep its pieces see sealed pieces that came from you, and not what they are of |
| `--privacy public` | Everybody | Everything |
| `--scope device` | Nobody else learns of it, and no pieces leave your machine | Nothing |

`hypermesh asset list` shows ids, and names where your node knows them: of what you stored and of what was shared with you. The network does not learn names. The list also has what the node writes about itself: the types it knows, your processor, memory, disk and network card. Those stay on your machine.

Without `--privacy` a file is as private as the mode the node runs in: a node started with `connect public` stores in the clear.

A file is split into pieces, and any 4 of 6 bring it back (10 of 14 from 1 MB on). Your node keeps all of them and gives each to a peer. About once an hour it asks the peers for a proof that they still have theirs, and gives what is lost to another. One file can be up to about 335 MB.

## 4. Give it to somebody

Something private goes straight from your node to theirs, so the two have to be linked. Two people at home do it like this. Each of you asks what address the world sees, and tells the other:

```bash
curl -6 https://trust.hypermesh.online/api/v1/address
```

Then each dials the other:

```bash
hypermesh peer connect '[<their address>]:9292'
```

Your router lets answers in, but not calls. Whoever dials first is told that nobody answers, and their node goes on calling. Once the other has dialled too, each call looks like an answer, and the nodes link within a minute. They find each other again after a restart; `hypermesh peer list` shows whom a node is still calling. If it does not work, one of you allows UDP port 9292 to the node in the router. Addresses at home change; when the link does not come back, exchange them again.

Now send it. `hypermesh peer list` shows their node id:

```bash
hypermesh share send <asset-id> --with <node-id>
```

It tells them the name of the file too. `hypermesh share list` shows who may open what.

They answer with:

```bash
hypermesh share inbox
hypermesh share accept <invite-id>
hypermesh fetch <asset-id> -o letter.txt
```

Their key is good for 24 hours, and their node then asks yours for a new one. `--valid-for 7d` changes that. After `hypermesh share revoke <asset-id> --with <node-id>` they get no new key: **the one they have works until it runs out**, so choose a short time if you may change your mind. What somebody has read, they can keep. How the key is handed over: [Post-Quantum Key Distribution](../PQKD.md).

Public files need none of this: whoever is on the network can `fetch` them by their id.

Two linked nodes can also write to each other. Only the two of you can read it:

```bash
hypermesh message send --to <node-id> "Did the letter arrive?"
hypermesh message inbox
```

## 5. What you lend

Others keep pieces of their files on your disk, as you do on theirs.

```bash
hypermesh config set lend.storage 25%             # up to 100%, or a size such as 50GB; 0 lends nothing
hypermesh config set lend.peers '["<node id>"]'   # only to these; [] is every peer
```

- It is 10 % of the disk unless you say otherwise, and a change counts from the next start.
- The last 5 % of the disk, or the last 10 GB of a large one, are never lent.
- On the public network nobody gets more than an eighth of it, so that one person cannot take it all. Whoever `lend.peers` names is not held to that.
- What others have stored stays until its owner no longer needs it, or has not asked for it for 30 days (`lend.keep`).

## Settings

`hypermesh config init` writes `~/.hypermesh/config.toml`, unless you have one; `hypermesh config show`, `get` and `set` work on it. Options on the command line come before the file.

| Option | Without it | |
|---|---|---|
| `connect public`, `private` or `anonymous` | `public` | `private` encrypts what you store. `anonymous` waits to be dialled, and tells peers neither of your assets nor how busy you are. It does not hide you: they see your node id, and keep the pieces of what you store, readable unless you give `--privacy private` |
| `--gateway <host:port>` | the one used last | Join through this gateway. `none` starts without one |
| `--bootstrap '[address]:port'` | none | Keep a link to this node; `<node id>@[address]:port` accepts only that one. More than one is fine |
| `--network-id <name>` | `mesh` | Nodes of another network get nothing from yours |
| `--stoq-port <port>` | `9292` | UDP |
| `--data-dir <folder>` | `~/.blockmatrix` | Where the node lives |
| `--reflector` | off | Tell peers of each other's assets too, and pass the pieces of them on, as public nodes do. That uses your line |
| `network.gone_after` (file) | `24h` | How long a peer may be away before its pieces go to another |
| `--json` | off | Answers for programs |

`hypermesh --help`, and `--help` after any command, list the rest: names, messages, types, packages, payments, certificates.

## Your data

Everything is in the data folder, and other users of the machine cannot open it. `identity/` is who your node is: keep a copy somewhere else, together with `identity/recovery_secret`. Nobody can give you a lost identity back, and only it opens your private files.

`hypermesh destroy` deletes all of it, after asking. Stop the node first. Pieces of your files that others keep stay with them until they have not been asked for them for 30 days; the private ones nobody can open then.

## When something is wrong

| What you see | Why, and what to do |
|---|---|
| `This machine has no IPv6 connection` | See [What you need](#what-you-need) |
| `gateway ... did not let this node in` | The reason follows. `https://trust.hypermesh.online` shows whether nodes can join just now |
| `the server refused to accept a new connection` | That node is full: it takes 1,000 others, and 100 from one home. Yours keeps trying |
| 0 peers | Outgoing UDP to port 9292 has to be allowed. `hypermesh --debug connect ...` says what fails |
| `waiting` after `share send` | The other node is not linked to yours: see [step 4](#4-give-it-to-somebody). Once it is, the invite goes out by itself |
| `answers only its own user and root` | The node runs [as a service](INSTALL.md#as-a-service): put `sudo` before the command |
| `keeps no more for you` or `lends no more storage to you` | One person gets an eighth of what a node keeps for others: about 1,200 files it knows of, 8 MB of messages (some 2,500 short ones, which cannot be deleted yet), 8 MB of invites. Other nodes are not concerned. `hypermesh status` shows under `not_listed_by` who no longer lists your files |
| `a message has up to 65536 bytes` | Store the text as a file and share that |
| `was written by an alpha version` | This version does not read that data folder, and has not touched it. Move it away to begin anew |
| `Chain integrity violation` | The data on disk was damaged. Restore your copy of the folder, or begin anew |

Tell us at <https://github.com/hypermesh-online/hypermesh/issues>. If it is about security, [write to us first](../../SECURITY.md).

## Next

- [A network of your own](PRIVATE_NETWORK.md)
- [Running a public node, with or without a gateway](PUBLIC_ENDPOINTS.md)
- [Try to break it](BREAK_IT.md)
- [Write assets from a Rust program](SDK.md)
- [Types and packages](PRIVATE_CATALOG.md), [payments](PAYMENTS.md)
