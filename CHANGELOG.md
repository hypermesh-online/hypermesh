# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.2.0-beta.1] - 2026-12-31

The short version is in [docs/releases/v0.2.0-beta.1.md](docs/releases/v0.2.0-beta.1.md). An entry
here records a change, not a verified capability: what holds is in the README's table of rules.

### Added

- A private asset is private: nobody learns that it exists but whom its owner shares it with. Until now
  every linked peer got its record, and only the content was sealed. A node now shows, announces and
  looks for nothing that is not public. Whoever an asset is shared with gets its record and the list of
  who keeps its pieces from the owner, sealed with the key, and asks only those nodes; a reflector on
  the way sees sealed bytes. Before they are sealed, private files are padded, so that their pieces do
  not tell their size. Older programs cannot open what is shared this way; scenario `unseen`
  (2027-01-01)
- A node on a slow machine is no longer turned away by its gateway with `Remote reset: 0x0`: the answer
  counts, also when it comes before the node has finished asking (2026-12-30)
- The released programs are loaded at another address each time, as they should have been: the builds
  on GitHub always sat at the same one. `scripts/release/package.sh` refuses such a program (2026-12-30)
- The gate drives a node through the C library, as Python loads it; scenario `library`. Deploying a
  dashboard, browsing types and asking for a package had never worked through it, and now do
  (2026-12-30)
- `hypermesh update` installs a newer release if its makers signed it, restarts the service, and puts
  the old programs back if the new node does not stay up. `hypermesh-update.timer` or the installer's
  `--auto-update` does so without being asked. It replaces the daemon's `system.apply_update`, which
  no node could use (2026-12-30)
- A public node makes itself: `scripts/deploy/deploy-to-gcp.sh new` creates a machine that fetches the
  signed release, makes its own identity and certificate, and keeps itself up to date. Nobody logs in,
  no secret goes there, and `trust.hypermesh.online` publishes each release over HyperMesh as well.
  `tests/e2e/public_node.sh` (2026-12-30)
- `scripts/check-traces.sh`, in CI: no public file names somebody's computer, project or login
  (2026-12-30)
- `hypermesh trustchain new-key`: a node changes the key it signs with and stays the same node, with
  its assets, shares, certificates and names. Peers that met it with the new key refuse the old one.
  Every key and signature names its algorithm, so that FIPS 206 can come as a second one; scenario
  `rekey` (2026-12-30)
- A running node gives up what it does not need before it talks to anybody: files outside its own
  folder, other programs, TCP, other programs' sockets (Landlock and seccomp, on Linux). It says at
  its start if the system cannot hold it to that. With `--kernel-filter` it keeps its rights
  (2026-12-30)
- `--public-socket`: a second socket for the gateway, which tells only what a node tells anybody. The
  installed gateway runs as a user of its own, and neither it nor the node can read the other's keys
  (2026-12-30)
- Scenarios `garbled` and `odd`: peers whose messages arrive damaged, or are signed with one odd value
  in each, at random and different on every run (2026-12-30)
- `store` answers once the linked peers have heard of the asset. `known_by` says how many know it,
  and a warning that none does. A node that comes back is asked for what its peers lack, not to show
  everything again; scenario `leaving` (2026-12-30)
- A node that is linked to nobody asks the gateway it joined through again, and finds the node behind
  it also when that is another by now. If the gateway's name is not found it goes by the last address
  (2026-12-30)
- A gateway can answer browsers over HTTPS (`web_addr`), with a page that says how to connect. `GET
  /api/v1/address` tells a caller its address, so that two people at home can dial each other
  (2026-12-28)
- A node makes its root key when it first starts, before it ever goes online, and proves it its own
  with a state proof. `trustchain sign` signs a text file with both, `trustchain verify` checks who
  signed one, long afterwards too (2026-12-29)
- Releases are signed by such a node of their owner. GitHub builds a draft and records where it comes
  from, `scripts/release/sign.sh` signs it, and `scripts/install.sh` installs nothing without that
  signature. `--archive` installs one from the disk (2026-12-29)
- The status is eight rules in `crate-status.toml`; one holds only if it names the scenarios of the
  beta gate that show it (2026-12-28)
- `scripts/deploy/public-node/`: a public node and gateway on a machine of their own, with certificate,
  renewal and updates; targets for whoever wants to attack it, `docs/guides/BREAK_IT.md` (2026-12-28)
- Scenario `homes`: two nodes behind routers that let nothing in link when both dial (2026-12-28)
- A Linux release holds the gateway, its settings and the units of both; `scripts/release/package.sh`
  packs it, and `tests/e2e/installer.sh` tries it on a machine of its own. `gateway --version` and
  `--help` (2026-12-28)
- Payments: `caesar request`, `pay`, `cancel`, `list`, `show` and `prices`. A node asks another for
  money, the other pays through its owner's own provider, both sign what moved, and that is a price
  others can see if both agreed. Caesar holds nothing. `[payments]` names the provider: the sandbox,
  which moves nothing, or a program of the owner's. In the Rust SDK and the C library with its five
  bindings too (2026-12-28)
- Packages: `package publish`, `install`, `info` and `list`. A node publishes a folder of files under
  its name, in versions; another installs it with what it needs, in versions that go together, and
  `package.lock` keeps them. A file that seems to hold a key or password is not published; a folder
  changed by hand is not touched; `[packages]` in the configuration says whose packages may be
  installed. In the Rust SDK too (2026-12-28)
- An asset of another node cannot unpack to more than its owner said it is, or 1 GiB if it was not
  said; `store` refuses a larger public asset for the network (2026-12-28)
- Nodes measure how busy they are and tell their linked peers; a peer without room is asked last to
  keep a shard; `n-gauge capacity` and `traffic` show measured figures, and a gateway beside a public
  node streams that node's (`[limits]` `streams`) (2026-12-28)
- A node sees to it that peers keep the shards of its assets: it asks them, lets them prove it, and
  gives what one has lost, or kept until it was gone (`network.gone_after`, 24 h), to another. What was
  stored without a peer goes out when one connects. `asset info` shows who keeps each shard
  (2026-12-28)
- Lent space comes back: the owner says what a peer need not keep any more, and what nobody has asked
  for in `lend.keep` (30 days) is given up (2026-12-28)
- Certificates per asset: every node is the authority of its own assets. `trustchain issue`,
  `validate`, `revoke`, `log`; an append-only RFC 6962 log with signed heads, revocations in it;
  names of assets with `dns register --asset`, asked of connected peers; the gateway answers public
  lookups from the node beside it; typed calls in the Rust SDK (2026-12-27)
- `tests/e2e/two_host.py`: the beta gate's scenarios with every node on a machine of its own, over
  SSH; without hosts it boots three throwaway VMs, without root (2026-12-27)
- `tests/e2e/run.sh`: the beta gate. Drives real `hypermesh` daemons through starting together,
  store, fetch, share, message, DNS, sync, restart and offline use in private and public mode
  (2026-12-27)
- Sync by default: each node presents the chains of the assets it stored to every connected peer of
  its network, and peers keep and serve them while the owner is away (2026-12-27)
- Post-quantum key distribution, `docs/PQKD.md`: STOQ accepts X25519MLKEM768 and nothing else; the
  key of a shared asset is handed over to a one-time ML-KEM-1024 key, expires, and is renewed;
  `share send --valid-for` and `share revoke` (2026-12-27)
- Catalog in every node, on the node's own chain: twelve system types written before the hardware,
  `catalog publish`, `browse`, `search` and `info`, types known to connected peers, values held to
  their JSON Schema (2026-12-27)
- Typed assets: `asset write`, `read`, `list`, `info`; `--privacy` and `--scope` per asset, for
  `store` too; the reply says which shard went to which cell of the matrix (2026-12-27)
- A public asset can be fetched by any peer that learned of it, without an invite (2026-12-27)
- `peer list`, `connect` and `disconnect` on a running node; a dropped peer stays out until
  connected to again (2026-12-27)
- Joining through a gateway: `hypermesh --gateway host:port`, answered by `GET /api/v1/bootstrap`;
  the node connects only to the node the gateway named. `--bootstrap <node id>@[address]:port` does
  the same by hand (2026-12-27)
- CI runs the beta gate (job `gate` in `ci.yml`), with a new scenario, `crash`, in which nodes are
  killed (2026-12-27)
- `hypermesh-sdk` works against the daemon: every typed call is run by the beta gate through its two
  examples; `docs/guides/SDK.md` (2026-12-27)
- `fetch` and `dns.register` IPC methods; `message.send`, `inbox`, `history` and `read` on real
  delivery; receipts for share invites and messages; each node's Kyber key, signed, in the
  handshake metadata (2026-12-27)
- Real FALCON-1024 signed state proofs and a bilateral Proof of State handshake over QUIC;
  network sync between nodes (shared `network_id`, block propagation, cross-genesis sync);
  PoS-gated peer access; shard distribution to peers (March)
- FALCON-1024 identity registered as a genesis asset, key-rotation entries, DNS propagation
  through the chain, CA enrollment after the handshake (March)
- X25519MLKEM768 QUIC tunnel configuration through aws-lc-rs (March); in effect since 2026-12-27
- `hypermesh ping`, WAN transport support, torrent-model block propagation (March)
- Streaming-first asset pipeline: segments, Zstd, per-segment encryption, async streaming I/O;
  privacy-scoped deduplication (March)
- P2P file sharing (share invites, key wrapping, inbox, CLI), private messaging, the unified
  `asset.register` IPC method and Catalog type publishing (March)
- Threshold CA (Shamir secret sharing), distributed CA key shares with CRL/OCSP propagation,
  identity key rotation, browser namespace and distributed DNS (March)
- NGauge intelligence-loop wiring and a 10 to 50 node simulation harness (March)
- IPC handlers for Caesar, NGauge, TrustChain and STOQ; UI modules wired to the daemon (March, May)
- CA federation with OCSP and CRL, cross-network transfer protocol and chain-scan recovery,
  reserved domains, matrix hardening with a 20-node harness, release feed and update IPC,
  light node mode with FALCON-signed capability tokens, capability middleware and
  `RemoteDashboardProxy` (May)
- Five language SDKs (TypeScript, Python, Go, C#, C++), cross-platform release workflow,
  `install.sh`, `install.ps1` and `docs/RELEASING.md` (May)
- Tauri 2 desktop shell and React Native + Expo mobile shell (May)
- `base` substrate crate: link and carrier management, `DefaultSubstrate` (June)
- Stable C ABI in `hypermesh-ffi` (July)
- Device-authentication invariant, transmission-payload retrieval, configurable gateway modes,
  eBPF kernel gate, NGauge reconciler, dual-CA split, in-process publish and proof-verification
  seam (July)
- Mirror and sharding correction: Reed-Solomon sharding moved into NGauge, two-layer mirror
  retrieval, `share.send` wire delivery, on-chain shard registration at publish and
  interest-scoped registration on fetch (July)
- FALCON-signed authorization envelope on every block entry (July)
- Proof of State consolidated into `hypermesh-lib`; magnitude guard
  `scripts/check-no-pos-magnitude.sh` (July)
- Durable block persistence, deterministic genesis, `AssetChainIndex`, authenticated per-asset
  lineage, mirror attestations, asset-chain accept path (July)
- Node ≡ asset ≡ index foundation and `PlacementLease` with placement locality from QUIC
  round-trip time (July)
- `VISION.md`, the architecture of record (July)
- `storage_pointer` and `registration` bound into the block hash and FALCON envelope;
  canonical bincode `proof_hash` (`8f4e5125`)
- CRL request and response handlers (`652de40b`); gateway library and binary split, Caesar
  lock validation, NGauge API (`f3f6faaf`)
- Catalog reads and writes versions on the asset chain; NGauge decision seam with BlockMatrix
  as executor; handoff live in the daemon (`4762f110`, `c5d54c08`, `a5bf105f`, `5ac8ff5b`,
  `c25c6c89`)
- Twelve typed Catalog system payload contracts (`27bd37a4`, `8cdc1633`)
- Guarded private offline installation of a local artifact (`01017579`)
- Demonstration gate for guest STOQ traffic with XDP packet attribution (`2cca6bac`), bounded
  XDP diagnostics (`75bf5949`), demonstration write-up (`012e30bd`)
- Kernel XDP binding gate on IPv6/UDP 9292: a claim passes only in conjugate equilibrium with
  the bound state for its session, commitment, direction and epoch; claimless packets spend a
  zero bootstrap budget; qualified in a guest kernel only (`7cfe6679` to `193075cc`)
- Rust binding admission lifecycle with verified attachment and kernel-checked deadlines
  (`19043f3c` to `15f1dabc`); nothing in stoq or blockmatrix calls it
- Shared contracts in hypermesh-lib: logical asset identity, network genesis, proof exchange,
  exact authorization, bilateral context (`dd333af6`, `8d63914d`, `bd2657f7`)
- S2.2 contextual-authorization slices: shared context seam, scoped authority and owner-signed
  grants, bounded replay table, fail-closed verifier key (`947d9882`, `4e9d0d3b`, `93a8b53a`,
  `7f504cb3`, `d316f73d`, `b3a1e0cf`, `6c52870d`); constructed only by tests
- Disposable KVM guest harnesses for STOQ/XDP and Aya admission qualification (`c72ac44c`,
  `bc99c481`, `bfec380a`, `d2ccb7d5`)

### Changed

- A node opens no file that somebody names. The command, or the program that uses the SDK, reads and
  writes it, and the bytes go over the node's socket after the request (`"bytes"`). So `sudo hypermesh
  store /home/…` now works with the installed service. `store` takes `name` and the bytes, `fetch`
  gives them back, `package.publish` takes a bundle, and `package.resolve` replaces `package.install`
  (2026-12-30)
- A node starts no program: it asked `df` for the size of the disk with every proof. The owner's
  payment program is run by a helper process that can run nothing else (2026-12-30)
- The public network is called `mesh`; it was `trustnet-test` (2026-12-28)
- The units run the node and the gateway with no rights they do not need (2026-12-28)
- No peer is given more shards of an asset than the asset can lose, if there are peers enough. Before,
  one could get all of them although others were linked (2026-12-28)
- Names below a generic one, such as `cedarlane.shop`, can be registered; only the generic name itself
  is reserved (2026-12-28)
- No source file with code in the shipped programs is longer than 500 lines: larger ones were split by
  subject and their tests put in files beside them, without changing the code. Files that no program
  ships yet are as they were (2026-12-28)
- `domain invite`, `domain nodes`, `join` and `domain.join` say that a domain has no network of its own
  yet; they reported success and did nothing. Anyone could have made an invitation: its key was the
  node's public id (2026-12-28)
- `domain`, `dns` and `dashboard` commands answer in JSON, the same with a running node and without;
  a command logs warnings only, `connect` its whole log; the program calls itself `hypermesh`
  (2026-12-28)
- Caesar is part of every node; the build option `caesar` is gone. The node no longer opens the packet
  protocol's storage, which it did in the folder it was started from (2026-12-28)
- Licence: the whole repository is under the Business Source License 1.1, in its official text, and
  becomes Apache License 2.0 on February 16, 2030; it named the GPL before. The crates inherit the
  licence from the workspace; most had said "MIT OR Apache-2.0" (2026-12-28)
2026-12-28:

- The id of a private asset is no longer the hash of its content but one only its owner can compute.
  Private assets stored before keep their old id
- `fetch` asks all connected peers at once which shards they have and gets four at a time; it had
  tried six peers in no particular order, one shard after the other

2026-12-27. The first two mean that nodes built before and after do not connect:

- STOQ handshake 2.0.0: the FALCON-1024 signatures cover the TLS session, so a relayed handshake is
  refused
- STOQ no longer accepts a classical key exchange
- A data folder carries a format number. Data of an alpha version, which has none, is refused: move
  the folder away to begin anew
- The kernel packet filter is off by default, in the node and in every other STOQ server; `hypermesh
  --kernel-filter` turns it on. Switched on it keeps other nodes out, because STOQ sends no binding
  claim. The deploy script no longer installs it and `systemd/blockmatrix.service` grants no
  capabilities
- Share invites carry no key. Invites received before this and not yet accepted must be sent again
- Only the owner of an encrypted asset can share it
- The `hypermesh` program is a crate of its own, `node/`: build it with `-p hypermesh-node`
- Commands print their answer on standard output and the log on standard error; `store` without a
  daemon prints JSON instead of the bare id; `asset.list` and `status` have new fields
- The gateway passes on only requests that change nothing; the rest get 403
- `hypermesh-sdk` calls were renamed and retyped to match what the daemon answers
- `systemd/blockmatrix.service` puts the node's socket at `/run/hypermesh/ctl.sock`
- The gateway, TrustChain, Catalog and NGauge servers use the aws-lc-rs provider and prefer the
  hybrid exchange; browsers without it still connect

Earlier:

- Proof of State is authorization, never a magnitude: stake amounts, proof-of-work difficulty
  and capacity admission gates removed across the workspace (July)
- Engauge renamed NGauge (`025ac246`)
- The "worlds" reification removed; network-scoped placement kept (`349b7f0f`)
- Network identity retyped from `String` to `NetworkId`; index re-keyed per network
  (`9597e2bb`, `b9c84c45`)
- Status files reconciled against the full-system audit (`6bb85def`)
- GNU targets build for a portable default CPU (`88dd3454`)
- rustfmt applied to the workspace and the generated C header synchronized (`7fd2d4b7`)
- Dependency separation: redis removed, caesar decoupled from the default blockmatrix, catalog
  and root graphs (opt-in feature `caesar`), TLS declarations isolated (`4dfb9227`, `744a4f4e`,
  `494666a8`)
- All 17 crate-status.toml files reconciled with branch code; a feature counts as working only
  where the tests it names passed (`04818bc7` to `a32f9db9`, `73e860ee`, `4452aeab`, `d44e889c`)
- The Caesar staking handler returns zeros and an empty lock-period list instead of fixed APY
  figures (`63e74bf8`)
- BlockMatrix comments, one CLI help line and the multi-node example's log text describe
  per-asset chains and node indices (`982e96d7`); gateway DoH and adversarial-simulation
  comments corrected (`f20a2b1c`)
- Agent state and session worktree directories ignored (`c1f6be99`)
- Status records: the status generator and the hypermesh-ebpf auxiliary C programs recorded,
  the caesar staking item moved from planned to in development, three texts corrected
  (`7bd1e04d`); code metrics regenerated (`02c7e53b`)

### Removed

- `hypermesh set-privacy`, which changed nothing: stop the node and `connect` in the other mode
  (2026-12-28)
- `caesar wallet`, `balance`, `transactions`, `rewards`, `route` and `governor`, their daemon methods and
  C functions: Caesar holds nothing, and they answered zeros or not at all (2026-12-28)
- Catalog's `versioning.rs` and `validation/dependency.rs`, which nothing used and packages now do
  right (2026-12-28)
- `ngauge.throttle`, `ngauge.routing` and `stoq.performance`, which answered invented figures, and
  `ngauge marketplace`, `metrics` and `leases`, which asked for methods that do not exist
  (2026-12-28)
- `HYPERMESH_ACCEPT_UNSIGNED_BLOCKS`, which let received entries through without a signature
  (2026-12-28)
- 42,310 lines that nothing used, after a file-by-file review, and about 4,500 lines of module files
  that only held them together; all are kept on the branch
  `archive/unused-2026-12`, with the tests and examples that covered nothing else (2026-12-27)
- `trustchain.request_cert`, which signed any bytes with the node's identity key; the older name
  messages, which told any caller every name, those of private assets too; the certificate
  enrollment nothing called; the table of invented addresses for `*.hypermesh.online`; Google and
  Cloudflare as default name servers (2026-12-27)
- Exchange of whole blocks between nodes, which would have shown peers the messages, invites and
  names a node recorded for itself (2026-12-27)
- HTTP listener in the node; IPC handlers bridge to the STOQ API (March)
- Mock UI API client and 80 unused UI files (March)
- Redundant Kyber-AES tunnel over STOQ (May)
- `retrieval/` module and the unmounted isolation and taxonomy modules (`5b454b60`, `11444640`)
- Stale Caesar artifacts: `caesar/src/gate.ts`, `caesar/src/solana` and three JSON files under
  `caesar/sqlite::memory:` (`2d0fa211`)

### Fixed

2026-12-31, found by many programs at once on nodes that were killed, frozen and cut off meanwhile:

- `TransportConfig.congestion_control` was only written to the log: every link used CUBIC, which takes
  each lost packet for a full line. It holds now, and its default is `Sparing`, CUBIC that lets up to
  two lost packets in a hundred pass while nothing queues. 10 MB over 20 Mbit/s with one packet in a
  hundred lost: 3 s to fetch, not 27. `CongestionControl::Bbr2` is gone; it never was BBR. Scenario `lossy`
- A program could not tell why a node refused: nearly everything had the code -32603, and a name, an asset or a
  block nobody knows was reported as a success. Now what is not known is an error, and four codes say what a
  program can do about it (`docs/guides/SDK.md`, Errors; `SdkError::why`). A request's `id` may be a text, and
  the command line says why without the name of the call. Scenario `mistakes`
- `hypermesh share list` and `share.list` show who may open which of your assets. `asset list` shows what
  a file is called, if it was stored here or shared with this node, and an invite carries that name. The
  network does not learn names. Scenario `keys`
- On a full disk `peer disconnect` did nothing. It now counts at once, and says that a restart will not know of
  it. Scenario `full`
- The SDK's `share().inbox()` left out all but the newest 50 invites
- Two nodes that had disconnected from each other never got back together, even if both users asked: each
  refused the other until its own call was let in. Found by the storm, in which peers now part as well.
  Scenario `peers`
- A link made with `peer connect` was gone after a restart, and a call that nobody answered was given up after ten
  seconds: two people behind routers had to call each other within the same minute, again after every restart.
  Now a node goes on calling whomever its user named, until `peer disconnect`, which takes an address too;
  `peer list` shows whom it calls in vain. The node that answered is the only one accepted there from then on.
  Scenarios `peers` and `homes`
- Something shared with a node that is not linked at that moment had to be sent again by hand. Now the invite
  waits, over a restart too, and goes out once the two are linked; `share send` answers `waiting`, and
  `share revoke` takes it back. Scenarios `absent` and `homes`
- A folder that a node made at the very moment it opened its public socket could never be entered again, not
  even by the node: the file mask of the whole process took that right away for that moment
- A node does not start while its machine's clock is not set (before 2024 or after 2034), and says so. It ran
  before, but nobody took its proofs, and its certificate authority stayed shut until the next start. Who is
  refused a certificate because two clocks disagree is told so, and by how much
- Somebody linked only to the public node could not open files whose owner had other peers too. A reflector
  now passes on the pieces of the assets it tells of, by way of at most one more reflector
- A node that could not write something told whoever had sent it the path of the file on its own machine,
  and with it, as a rule, its user's name. Others now hear that there is no room, or that it failed
- The first `fetch` of anything took 0.3 s longer than needed, and 5 s if nobody had it: the node waited
  for more answers when all had answered
- With a full disk a node left asset chains unanswered. They were sent again every two seconds, and its log
  grew with each. It now says once that it has no room
- Whoever stored on a node with a full disk got the path of a file for an answer. Now it is told that the disk
  is full
- Peers that asked for pieces and took none, or began large messages and never ended them, could make a node
  use any amount of memory. What is on its way has a fixed room now, a home gets a quarter of it at most, and
  who does not go on for ten seconds is let go. The more links a node has, the less may a new one send before
  it is read, and the node says how much; scenario `stalled`
- `store` waited for peers that answer nothing, up to 45 s. They are asked last, and not waited for
- On a slow line, or one that loses packets, `store` gave up after ten seconds and placed nothing. It goes on
  for as long as anything moves; scenario `slow`
- A node that knows its network waits 3 s at its start for a gateway that is away, not 10

2026-12-29, found by two testers who had only the documents:

- A parameter that a command does not know was ignored, so `"privcy": "private"` stored a file for
  everybody to read. Every command now refuses it and names those it takes
- When another node has no room to list all your files, `store` and `status` say so (`warning`,
  `not_listed_by`). Before, it looked as if they had arrived
- A node goes back to the network it joined last. Restarted without `--gateway` it was alone;
  `--gateway none` starts it so. `HYPERMESH_GATEWAY` names the gateway too, for the service in
  `/etc/hypermesh/node.env`
- Commands find the installed service, or say that it needs `sudo`. Only `connect` makes a node:
  `store` made one in the home folder where there was none
- A node whose neighbour in the same folder had crashed ran without its socket. It takes over a dead
  socket, and stops if it cannot have one
- `destroy` left the root key, shard maps and a certificate behind, so that the next node could not
  sign for its assets. It deletes all of the node, and refuses while it runs
- `config init` keeps settings that are there. `share send` and `message send` refuse what is no node id
- Publishing the same type again is no error. Options may stand after `connect`. A mistyped gateway, a
  file not yet accepted and a share that did not arrive are explained
- At a terminal `connect` writes a few plain lines; the log is there with `--debug`

2026-12-29:

- One person's ordinary use could fill a node for everybody: it knew 1,024 files of others, whoever came
  first, for good, and after that nobody on the public network could find a new one. Files known, messages,
  invites and, on the public network, lent disk now have one rule: nobody gets more than an eighth
- About 16 messages of 3 MB could use up the memory of a small node, and every message rewrote all the
  others on disk. A message has up to 64 KB now, everything but shards and asset chains up to 1 MB, and
  messages and invites are kept one to a file
- A peer could name shards, networks and nodes that do not exist without end, and a node remembered them all
- After every new link a node wrote two lines for each file into its log. It writes one for all of them
- The gateway refused a request that was too large and hung up while the caller was still sending, so that
  the caller now and then saw a broken connection and not the 413. It now reads the rest, up to 4 MiB, first

2026-12-28:

- A machine without IPv6 was told that a name could not be looked up, or nothing. Now it is told that it
  has no IPv6, and that nodes speak nothing else
- Every command opened the data folder of the running node a second time, beside it. Next to a loop of
  `hypermesh status`, 19 to 82 of 300 writes to the node failed, and the commands themselves now and then.
  A node now locks its folder; commands ask the running node, wait up to a minute for one that is
  starting, and name the socket of one that answers elsewhere
- A node answered commands just before it had written the record of its own dashboard; now that comes first
- A node's memory and files grew with every asset more than they had to. An asset's key was written as a
  list of numbers inside a list of numbers: 197 KB on disk for each private asset, now 12, and about
  95 KB of memory, now 23. Files written before are still read
- A node counted every request for a shard again every 10 seconds. A shard asked for once was soon said to
  need more copies, and the list behind it grew for as long as the node ran
- The release workflow could not build for ARM: the C compiler `cross` brings is too old for the
  FALCON-1024 code. Both Linux archives are built with zig now
- The release workflow showed a release before any archive was in it. It stays a draft until both Linux
  archives and the manifest are there
- A command under a service made an identity of its own in the caller's home; `status` makes none any more
- `fetch` tried the caller's files when the node had answered with an error
- The installers: a missing manifest or hash was a warning, and on Windows a program whose hash did not
  match was installed; they looked for GitHub's "latest", which leaves betas out. The release archive
  held neither the gateway nor its units, and the units asked for servers a release does not have
- Links to `hypermesh-online/core`, which does not exist
- Every test of the workspace compiles with all features again. Repairing them showed that Catalog's older
  bridge could not read sizes such as `256Mi`, that Catalog's older package distribution could only listen
  on STOQ's own port, and that the Linux check for eBPF rights said yes to everybody
- The lint command of CI passes for the whole workspace, all targets and all features; it reported 252
  before. A text record of more than 255 bytes in a TrustChain DNS answer is split as DNS wants it
- CI runs the tests of `base`, `hypermesh-ffi` and the workspace's own `tests/` too, and the doc tests in
  one job: cargo refuses them for a package without a library, so the job for the node could not pass
- A node could hear of a package before the package's files, and an install at that moment failed.
  Assets are now presented in the order of their newest entries, and a version written while a node is
  presenting waits for the next round, after its files
- An older version of a type was described with the newest one's text, licence and dependencies
- A dashboard with a link or an unreadable file in it was deployed without that file and without a word;
  now it is refused
- The reports nodes sent about their load could not be read by any node, and said 0 % processor on
  Linux; `ngauge.capacity`, `ngauge.traffic`, `stoq.stats` and `stoq.connections` showed zeros nobody
  had measured

2026-12-27, each shown by the beta gate unless noted:

- `store` reported a shard as sent once it was on its way; now once the peer says that it keeps it, and
  otherwise `distributed.reasons` says why not. What a peer refuses goes to another, and a peer that
  has crashed is noticed after 5 seconds
- The command line gave up on `store` and `fetch` after 30 seconds, however large the asset
- A node held every shard in memory; they are read from disk when asked for
- After TrustChain was restarted, or 30 quiet seconds, the gateway kept using the dead connection and
  lookups failed until the gateway itself was restarted
- The gateway stops in order on SIGTERM; `/health` no longer reports a stopped backend as up, and says
  `degraded` when no node can join; an unknown path is 404 instead of 502
- `/api/v1/ngauge/stream` showed invented measurements; it answers 503 until there are real ones
- A typing error in `config.toml` started a node with the defaults, and the next `config set` wrote
  them over the file; `config set` accepted settings that do not exist. Both are refused now
- A node lost its certificate at the first restart after meeting a peer, and made a new one
- Connections that are closed are released; before, a node kept a record of every one it ever had
  (unit test)
- Dialling gives up after `connection_timeout`, 10 s by default, instead of the idle time (unit test)
- An asset learned of from a peer could be lost if the node stopped within two seconds: it was
  acknowledged before it was on disk, and the peer did not present it again
- A node that stops tells its peers before it exits, and one that is killed is noticed within about
  40 s. Before, peers could keep the dead connection for two minutes and wait on it
- A node registers the storage its own data is on; in a container it registered none, or the wrong
  one. A disk that is mounted in several places is registered once
- A node that dials an address and finds another node there leaves before that node counts it as a peer
- The chain's index and metadata are replaced as a whole: a crash while they were written could
  leave a node that does not start (not shown by a test)
- Two nodes that dial each other no longer deadlock at startup; a restarted node is reconnected to
- Shards, invites and other peer messages over 64 KB arrive (cap now 16 MiB)
- One node identity on disk instead of two; keys wrapped for the former one still open (unit test)
- Store and fetch use the same files with and without a daemon; relative paths work through it
- Share invites, messages and registered names survive a restart
- An asset whose last data shard is missing is rebuilt exactly instead of padded with zeros (unit test)
- A request passed on by the gateway no longer crashes it; its landing page no longer answers 404
  after an hour, and `/health` answers while backends are down
- The gateway stores an owner's dashboard under the scope that reads it (unit test)
- STOQ sockets are IPv6-only: the option was set after bind, which Linux refuses (unit test)
- CLI service commands exit non-zero when the daemon is offline or answers with an error (no test)

Earlier:

- Chain integrity violation on restart caused by a second genesis (April)
- XDP section name and BTF emission for the aya loader (July)
- The DNS type that every node publishes names the asset a name stands for (2026-12-28)
- UTF-8 identity mismatch diagnostics (`e767abad`)
- Syscall-exit tracepoint context in eBPF (`49d48cf7`)
- Verified shards retained for active mirror claims (`3490c597`)
- Loopback acceleration isolated; accept loop stops on shutdown (`53f64c0a`)
- Peer sessions isolated; demand authorized before commit (`da451595`)
- STOQ DNS resolution bound to an immutable network context (`52d037f3`)
- NGauge keeps canonical indexed provider identities (`b04b391e`)
- Guard scripts fail closed on scan errors (`93d4c607`)
- QUIC examples use pinned TLS and IPv6 loopback (`7ca926c3`)
- Kernel fallback boundaries enforced (`75bf5949`)
- stoq eBPF integration tests no longer collide on port 9292 (`47698752`); 23 strict Clippy
  errors in hypermesh-ebpf (`888d0503`); quality-gates report with a read-only token
  (`4769bee5`); strict XDP attach and detach isolation (`53260cad`, `b7d10800`)

### Security

- Every node told whoever dialled it the size of its disk and how full it is, to the byte, before the
  caller had shown who it is. It now tells the size only, rounded to a power of two (2026-12-28)
- Peers saw the hash of a private asset's content and could confirm a guess at what it is (2026-12-28)
- Callers without a handshake could name themselves as having any shard, and ask who has it; both now
  take one (2026-12-28)
- TrustChain's web server issued on a proof it made for the caller, answered lookups with invented or
  empty values, read bodies of any size and went on with half a body after an error; it now refuses
  what it cannot answer (2026-12-27)
- Any linked peer could fill a node's disk and memory with shards. A node now lends 10 % of its disk,
  or what `lend.storage` says, to its peers or those `lend.peers` names, and never the last 5 % or
  10 GB (2026-12-27)
- The gateway took any number of requests, connections and bytes from anybody. It now holds each caller
  (an IPv4 address or an IPv6 /64) and all together to the `[limits]` of `gateway.toml` (2026-12-27)
- The gateway told the public its inner error text and the state of its connections, and gave every
  website leave to read its answers with the visitor's credentials (2026-12-27)
- One 41-byte message from a linked peer ended a node built for release: the length in it was added up
  before it was checked. Three more message types did the same with text cut in the middle of a
  character. A hostile peer now runs in the beta gate (2026-12-27)
- An anonymous node sent its id, chain height and number of shards to every peer every 30 seconds,
  marked public. It now reports nothing (2026-12-27)
- A caller that began a connection and fell silent kept every other node out for as long as it
  liked, without a key. Each caller's handshake now runs by itself; with many under way, a caller
  must first show that it receives replies; who has not proven an identity after 10 s is cut off
  (2026-12-27)
- A public node let in about 50 others and nobody after them, though the gateway sends every newcomer to it. It now
  takes 1,000, and at most 100 from one home (an IPv6 /64), so that one home cannot take every place;
  `tests/e2e/newcomers.py` lets 120 strangers join at once (2026-12-29)
- STOQ refuses callers over `max_connections`; the setting had no effect (2026-12-27)
- Gossip and metrics were also taken from callers that skipped the handshake; such callers are now
  refused (2026-12-27)
- Dependencies with known holes updated, among them `quinn-proto` (a remote peer could exhaust a
  node's memory without authenticating), `rustls`, `rustls-webpki`, `serde_json` and the DNS library,
  which moved from `trust-dns` 0.23 to `hickory` 0.26. The CI checks had found holes and passed all
  the same; now they fail. Exceptions and their reasons: `.cargo/audit.toml` (2026-12-27)
- The folders with a node's secret keys, private data and certificates are closed to other users of
  the machine; they were readable by all of them (2026-12-27)
- Every node commits to a recovery secret of its own, `identity/recovery_secret`. Before, all nodes
  used the same published phrase. No command recovers an identity yet (2026-12-27)
- `trustchain-http3-server` authenticates nobody and can issue and revoke certificates, so it
  refuses to listen on any address but `::1`; the shipped configuration listened on all
  (2026-12-27)
- Share invites, direct messages, gossip and metrics are taken only from authenticated peers; an
  invite or message must come from the sender it names, be addressed to this node, carry a valid
  signature and not reuse an id (2026-12-27)
- A peer-supplied asset id can no longer name a file outside the shard-map directory, and a
  peer-supplied shard index can no longer panic the decoder (2026-12-27)
- Bilateral Proof of State verification enforced on peer connections (March)
- Handshake proof signer bound to the peer identity; `localhost-testing` removed from release
  builds (July)

### Known open

- Both STOQ guest qualifications under the 9292 gate FAILED because STOQ sends no binding claim
  (PLAN.md)

## [0.1.0-alpha] - 2026-02-25

### Added

- Block-MATRIX node with dual-scope blockchain (Device local-only, Network synchronized)
- STOQ QUIC transport with eBPF integration and adaptive bandwidth tiers (176 tests)
- TrustChain FALCON-1024 certificate authority with binary authentication (95% complete)
- Caesar EVP gold-gram protocol with conservation invariant and PID governor (220 tests)
- Catalog asset package registry with DHT distribution and STOQ API (264 tests)
- Gateway HTTP/3 + STOQ dual-listener with 4 roles: bootstrap, inbound proxy, outbound proxy, inter-network (155 tests)
- ngauge analytics with streaming metrics, differential privacy, and resource marketplace (130 tests)
- caesar-sdk with IngressAdapter and EgressAdapter traits for external integration
- hypermesh-ebpf XDP packet processing with AF_XDP zero-copy I/O and policy sync
- IPv6 asset addressing with AssetAddress and TransferEngine
- Privacy model: PrivacyMode (Anonymous/Private/Public) independent from BlockchainScope (Device/Network)
- Quantum-resistant cryptography throughout: FALCON-1024 signing, Kyber-1024 encryption, BLAKE3 hashing
- Proof of State four-proof authentication: PoSpace, PoStake, PoWork, PoTime
- Asset pipeline: Compress (Brotli), Encrypt (Kyber-1024), Shard (Reed-Solomon 10+4), Distribute (tensor)
- Remote proxy/NAT system with IPv6-like addressing for resource access
- Tensor-based routing and resource allocation using Block-MATRIX topology
- Instruction-based retrieval (send maps, not files)
- hypermesh-lib shared types crate as single source of truth for all workspace members

[Unreleased]: https://github.com/hypermesh-online/hypermesh/compare/v0.2.0-beta.1...HEAD
[0.2.0-beta.1]: https://github.com/hypermesh-online/hypermesh/compare/v0.1.0-alpha...v0.2.0-beta.1
[0.1.0-alpha]: https://github.com/hypermesh-online/hypermesh/releases/tag/v0.1.0-alpha
