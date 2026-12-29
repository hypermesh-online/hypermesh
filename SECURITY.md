# Security

## Telling us about a hole

Please do not open a public issue for it. Use one of these:

- **Report a vulnerability** on the [Security page](https://github.com/hypermesh-online/hypermesh/security/advisories/new) of the repository
- security@hypermesh.online

Say what you did, what happened, which version it was, and what somebody could do with it. A script that shows it helps most.

We answer within 48 hours and tell you what we make of it within 7 days. What lets an attacker read private data, act as somebody else or run code we repair first, within 30 days. Please give us that time before you tell others. We name you with the repair, if you like.

You may attack `trust.hypermesh.online` and your own nodes. What to aim at, and the rules: [Break it](docs/guides/BREAK_IT.md).

## Which versions

The newest release, and `main`. There are no repairs for older ones. HyperMesh is a beta: nobody outside the project has audited it.

## What counts

- **Nodes** (`node`, `blockmatrix`, `stoq`, `lib`): the handshake and the encrypted links, proofs and signed histories, private assets and their keys, what a peer can make a node do
- **Certificates and names** (`trustchain`)
- **The gateway** (`gateway`): what it lets through, its limits, its page
- **Payments** (`caesar`, `caesar-sdk`): paying twice, or a price that nobody paid. HyperMesh holds no money
- **Packages and types** (`catalog`): paths that lead out of their folder, content that is not what was published
- **The installer and the releases** (`scripts/install.sh`, `scripts/release/`)

What each key protects, and what it does not: [docs/PQKD.md](docs/PQKD.md). Code that no program calls, such as the kernel filter in `hypermesh-ebpf`, is worth an ordinary issue.
