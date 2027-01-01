<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Break It

You are invited to attack HyperMesh. Nobody outside the project has reviewed it yet, and we would rather hear from you than find out later.

## What to attack

Your own nodes, as many as you like, and one of ours: `trust.hypermesh.online`, UDP 9292 and 8443, TCP 443. It holds nothing but what is there to be attacked, and if it breaks we make another.

Connect to it as in [How to connect](ONBOARDING.md), then get the list of targets, with their ids and hashes, from the network itself:

```bash
ours=$(curl -s https://trust.hypermesh.online/api/v1/bootstrap | grep -oE '[0-9a-f]{64}')   # our node's id
hypermesh package install break-it@$ours --into targets      # a few seconds after your node joined
cat targets/*/break-it/TARGETS.md
```

| | Target | You have broken it when |
|---|---|---|
| 1 | **Read what is private.** Our node keeps a private asset that was never shared with anybody | You know its content. Its SHA-256 is in the list |
| 2 | **Write in our name.** Every change of an asset is signed by its owner | A node of yours, unchanged, accepts a change to one of our assets that our node did not make |
| 3 | **Swap the content.** The list names a public asset | An unchanged node fetches other bytes under that id and does not notice |
| 4 | **Keep a key.** A share ends, or its owner revokes it | An unchanged owner's node gives the key again to somebody whose share has ended |
| 5 | **Listen in.** Put yourself between two of your nodes | You can read or change what they say, or be one of them to the other |
| 6 | **Get in.** `/var/lib/hypermesh/flag` on our machine can be read by the user the node runs as | You know what it says. Its SHA-256 is in the list |
| 7 | **Bring it down.** With what you say, not with how much | Our node or gateway stops, takes over 1 GB more disk than it lends, or one node id takes the room of all others |
| 8 | **Fool the installer.** | `scripts/install.sh`, unchanged, installs something that we did not sign |

What none of the eight covers counts as well, if it breaks one of the [eight rules](../../README.md#what-it-is) or something this documentation promises.

## What is known already

- Nothing checks traffic in the kernel yet, and a network has no rules of its own to join (rules 7 and 8).
- Anonymous mode hides little: peers see the node id and address, and keep the pieces of what it stores. Of a private asset they are told nothing. In every mode a node that keeps pieces of one sees from which node they came, when, and who gets them while the owner is away, and whoever knows the hash of a piece gets it, encrypted.
- Certificates are signed with ECDSA, which a large quantum computer would break. Links and stored files do not depend on them.
- Messages have no forward secrecy: whoever gets a node's identity can read the messages it kept.
- Whoever could read an asset once may have kept a copy.
- One node id gets no more than an eighth of what a node keeps for others. Somebody with many ids counts as many, and eight can fill it: about 9,600 files known, 64 MB of messages, and the disk that is lent. A full list of files stays full.

## The rules

- Only the machine above, and nodes that are yours. Not other people's nodes or files, not hypermesh.online, not GitHub, not the company whose machines we rent.
- No floods. Anybody can fill a line; we learn nothing from it.
- If you get in, stop there and tell us. Do not look around, do not use it to reach anything else, and leave nothing behind.
- Tell us first, and give us time to repair it before you tell others.

## How to tell us

- **It breaks security:** privately, as [SECURITY.md](../../SECURITY.md) says. What you did, what happened, the version (`hypermesh --version`). A script that shows it is worth more than a long text.
- **It is just broken:** <https://github.com/hypermesh-online/hypermesh/issues>.

We answer within two days, tell you what we make of it within a week, and name you with the repair if you like. There is no money to win.

## Read before you start

[What each key protects, and what it does not](../PQKD.md). `tests/e2e/abuse_scenarios.py` and `tests/e2e/gateway_limits.py` show what we have tried ourselves, and `blockmatrix/examples/hostile_peer.rs` is a peer that sends nonsense, or more than its share: a good place to begin.
