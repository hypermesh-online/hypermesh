# HyperMesh

Computers that share storage, names and payments directly with each other, with no company and no central ledger in between. What you store is split, spread over other people's machines, and still yours: you decide who can read it and for how long.

**This is a beta.** It runs, and `trust.hypermesh.online` runs it. Keep another copy of whatever matters to you.

## Run a node

You need 64-bit Linux and IPv6.

```bash
curl -sSfL https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | sudo bash
hypermesh --gateway trust.hypermesh.online:8443 connect public
hypermesh store letter.txt --privacy private
```

[How to connect](docs/guides/ONBOARDING.md) goes on from there: getting the file back, giving it to somebody, what you lend. [Installing](docs/guides/INSTALL.md) has the other ways, and how to check our signature.

**[Break it](docs/guides/BREAK_IT.md).** Nobody outside the project has reviewed it yet. There are targets on the public node for you to attack.

## What it is

Eight rules. This table is the status: a rule holds when nodes that do what a user does show it, on every change ([`tests/e2e/run.sh`](tests/e2e/run.sh)).

<!-- rules: written by scripts/quote-status.py from crate-status.toml -->
| | | Holds | What to know |
|---|---|---|---|
| 1 | An asset is its content plus its own signed history. There is no central ledger. | yes | An asset can be up to about 335 MB. |
| 2 | Every peer checks the proof itself. Nobody votes, and nobody has to be believed. | yes | That a forged history is refused is tested between two connections in one program, not yet between separate nodes. |
| 3 | Nodes meet over one encrypted transport, and each proves who it is. | yes | Over IPv6 only: a home without it cannot join. |
| 4 | Content is split and spread over peers, found again, and repaired when one of them is gone. | yes | While the owner is away nothing is repaired. |
| 5 | The owner decides who can read an asset, and for how long. | yes | Who has read an asset can keep a copy: a key that ends stops the next reading, not the memory of the last. |
| 6 | Names and certificates belong to the asset, not to a machine. | yes | A name is known to the peers who may know of the asset. There is no directory of the whole network. |
| 7 | A network is defined by its first block, and joining it means adopting that block. | **not yet** | A network is a name today. Nodes that give the same name meet; there are no rules of the network to adopt. |
| 8 | Traffic is checked at the port, before any program sees it, and what cannot be checked is dropped. | **not yet** | The kernel filter exists and is off: nodes do not yet send what it wants to see. The checks are made in the program instead. |
<!-- /rules -->

[VISION.md](VISION.md) says where this comes from and where it goes.

## What you can do with it

| | |
|---|---|
| Store and fetch | `hypermesh store`, `fetch`; private or public, for the network or this device only |
| Share | `hypermesh share send`, for as long as you say; `share revoke` ends it |
| Write to somebody | `hypermesh message send`, encrypted, to a node you are linked with |
| Names and certificates | `hypermesh dns register`, `trustchain issue`: every node is the authority of its own assets |
| Your own types | `hypermesh catalog publish` a JSON Schema, `asset write` values that are held to it |
| Packages | `hypermesh package publish` a folder in versions, `package install` it with what it needs |
| Payments | `hypermesh caesar`: the owner's own provider moves the money, HyperMesh holds nothing, and what was paid for what becomes a price ([guide](docs/guides/PAYMENTS.md)) |
| A network of your own | [Private networks](docs/guides/PRIVATE_NETWORK.md) |
| Write programs for it | [Rust SDK](docs/guides/SDK.md) |

## How it is put together

| Folder | What it does |
|---|---|
| [node](node/) | The `hypermesh` program: starts everything below, and the commands |
| [blockmatrix](blockmatrix/) | Assets and their histories, storing and spreading, peers, sharing, messages |
| [stoq](stoq/) | The encrypted transport: QUIC over IPv6, and the handshake in which both sides prove who they are |
| [trustchain](trustchain/) | Certificates, their log, and names |
| [catalog](catalog/) | Types and packages |
| [ngauge](ngauge/) | Splitting into pieces, and how busy nodes are |
| [caesar](caesar/), [caesar-sdk](caesar-sdk/) | Payments and prices; what a provider has to answer |
| [gateway](gateway/) | Lets new nodes in, and shows browsers how to connect |
| [lib](lib/) | The types all of them share, and the proofs |
| [hypermesh-sdk](hypermesh-sdk/), [hypermesh-ffi](hypermesh-ffi/) | For programs in Rust, and in C |
| [hypermesh-ebpf](hypermesh-ebpf/), [base](base/) | Rule 8 and what is below it: not used by a node yet |
| [ui](ui/), [desktop](desktop/), [mobile](mobile/), [sdk](sdk/) | Experiments, not part of the beta |

What protects what:

| | |
|---|---|
| Who a node is, and every change it signs | FALCON-1024 |
| Links between nodes | X25519 with ML-KEM-768, and no other |
| Private files | Kyber-1024 and AES-256-GCM, before they leave your machine |
| Handing over the key of a shared file | ML-KEM-1024, with a key used once |
| Certificates for names | ECDSA P-256: the one part that a large quantum computer would break |

[Post-Quantum Key Distribution](docs/PQKD.md) has the details, and what none of this protects.

## Working on it

Rust (stable), clang, lld and pkg-config. [CONTRIBUTING.md](CONTRIBUTING.md) has the rules.

```bash
cargo build -p hypermesh-node -p gateway -p trustchain -p hypermesh-sdk --bins --examples
cargo build -p blockmatrix --example hostile_peer
tests/e2e/run.sh target/debug/hypermesh     # real nodes, about a minute, no root needed
```

`tests/e2e/two_host.py` does the same between machines. **14 workspace crates** | **1,138 Rust source files** | **296,067 lines of Rust** | **4,308 test functions**. What each crate can do, and what is being worked on, is noted in its `crate-status.toml`.

Holes in security: [SECURITY.md](SECURITY.md). Everything else: [issues](https://github.com/hypermesh-online/hypermesh/issues).

## License

Business Source License 1.1; it becomes the Apache License 2.0 on February 16, 2030. See [LICENSE](LICENSE).
