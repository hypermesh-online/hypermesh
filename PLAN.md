# Secure alpha, durable storage, and reproducibility remediation plan

**Status: planning baseline plus bounded execution; only Richard signs off.** This document is not a blanket implementation lease. Current native records supersede dated availability/execution assertions below; dated ledgers remain historical evidence, not current instructions.

## Beta gate and deep analysis — 2026-12-27 (uncommitted changes over `d12a44f2`)

First **integrated** evidence on this branch: `tests/e2e/run.sh` drives the real `hypermesh`
binary (debug build) as separate daemons, each run in its own network namespace on one host.
Nothing here is guest, multi-host or deployed evidence, and nothing here is signed off. Logs:
`/usr/lib/hypermesh/verification/beta_baseline-d12a44f2/` (`logs/gate.txt` before,
`after/gate.txt` after).

| Scenario (private and public) | `d12a44f2` | With the changes |
|---|---|---|
| startup: two nodes that name each other | FAIL | pass |
| share: store, fetch, share, message, DNS | FAIL | pass |
| restart: chain, assets, messages, invites, names, reconnect | FAIL | pass |
| offline: store and fetch without a daemon | not tested | pass |
| sync: a peer and a late joiner learn of a stored asset | FAIL | **FAIL** |

- **Why sync fails:** each node starts from its own genesis and refuses any block that does not
  extend its own chain. No fix within the current design exists; it needs decision 3 below
  (presented asset chains or one network genesis). The receive side for presented chains is
  built and nothing sends them.
- **Workspace tests, default features:** 30 fail, the same 30 before and after.
- **CI lint gate:** passes for the seven bottom crates, fails above them (root
  `crate-status.toml`).
- **Not looked at here:** the Step 05 gate (below) still stands, so a node with the XDP object
  installed would still drop handshakes.

Claude Opus 5.6 - f3a1ec55

## Sync, key distribution and beta scope — 2026-12-27, second entry (uncommitted, over `d12a44f2`)

**Owner decisions (2026-12-27)**, in answer to the questions of the entry above:

- Nodes sync by default. This settles decision 3 below in favour of presented asset chains; there is
  no shared network genesis. A connected peer of the same network therefore learns that a Private
  asset exists, which also settles the pending discoverability question of 2026-11-10 for peers
  inside the network. Read by me from "shouldn't they by default?"; correct it if that is too wide.
- Post-quantum key distribution is to be tested and documented for ephemeral asset exchange. A
  session that rolls or refuses keys is a later example.
- The beta contains Catalog (system types must initialise), the gateway (first connection and
  binding) and a base SDK (write assets, dispatch them, test network controls), besides the node.
  Caesar, UI, desktop, mobile and FFI stay alpha.

**Evidence, integrated:** `tests/e2e/run.sh`, debug build, one host, private and public.

| Scenario | Result |
|---|---|
| startup, share, restart, offline | pass |
| sync: a peer and a late joiner learn of a stored asset and of nothing private | pass (failed in the entry above) |
| absent: a peer serves an asset while its owner is away, also after its own restart | pass (new) |
| transport: OpenSSL connects with X25519MLKEM768 and is refused with anything else | pass (new) |
| keys: handover, use, expiry, renewal, refusal, revocation | pass (new) |

**Evidence, component:** blockmatrix, all 66 test programs pass (2,110 tests). stoq, trustchain,
gateway and catalog fail the tests they failed before, and one more by name: stoq
`test_connection_pooling`, in a program that used to hang before reporting. It passes alone; its
tests compete for port 9292. Logs: `/usr/lib/hypermesh/verification/beta_baseline-d12a44f2/`
(`sync1/`, `keys1/`).

**Found on the way:** the STOQ handshake could be relayed by a third party, because TLS accepts any
certificate and the signatures did not cover the TLS session. Fixed (handshake 2.0.0).

**Next, in this order:** Catalog in the running node, the gateway, the SDK. Then CI green, the XDP
gate against STOQ's handshake, unused code, file sizes, and a run between two machines.

Claude Opus 5.6 - f3a1ec55

## Catalog, writing, SDK and gateway — 2026-12-27, third entry (uncommitted, over `d12a44f2`)

Line-out and state per track: [plans/beta-catalog-gateway-sdk.md](plans/beta-catalog-gateway-sdk.md).

**Evidence, integrated:** `tests/e2e/run.sh`, debug build, one host: 14 scenarios, private and
public, 28 of 28 pass. New since the entry above: types, write, peers, sdk, gateway, backends.
Logs: `/usr/lib/hypermesh/verification/beta_baseline-d12a44f2/gateway1/`.

**Evidence, component:** full suites of twelve crates. sdk, node, base, ngauge, ffi, lib and
blockmatrix pass. 30 tests fail in the other five (stoq 16, trustchain 9, gateway 2, catalog 2,
caesar 1), the ones named in the entries above. The two in gateway are fixed since. hypermesh-ebpf
and caesar-sdk were not run again.

**Found on the way:**

- Any forwarded request crashed the gateway. Repairing that would have opened TrustChain's certificate
  issue and revoke to the internet, since its HTTP/3 server authenticates nobody; the gateway now
  passes on lookups only. TrustChain's own port must stay closed to the outside.
- The node's identity registration uses the constant recovery phrase `default-recovery-phrase`
  (`build_identity_asset_registration`). Not fixed.
- The packaged node's socket is now `/run/hypermesh/ctl.sock`, where the gateway looks for it.

**Open before a stable beta, in this order:** CI green (lints, 17 test files that do not compile,
the remaining failing tests, the licence check, which CI skips over), the XDP gate against STOQ's handshake, unused code, file sizes, a run
between two machines, a version number, the release itself. PDL, PRS and `.context` do not carry
any of this: the first cannot be reached, the other two refuse without a Correspondent proof.

Claude Opus 5.6 - f3a1ec55

## Carrying out the beta plan — from 2026-12-27, fourth entry (branch `pdl/trunk-integration`)

Owner, 2026-12-27: "execute", on the fourteen-item plan. Local commits only; pushing, merging,
releasing and deleting unused code each wait for a yes of their own.

| Item | State |
|---|---|
| 1. Save the work | done, `20029686` to `cb81c11c` |
| 2. Pin dependencies | done, `Cargo.lock` tracked (`6b17aa40`) |
| 3. Kernel packet filter off by default | done; needs a reviewer other than me |
| 4. Unused code | reviewed case by case, 144,600 lines; 42,310 of the 50,220 for the archive have moved, 7,910 follow with the step that reworks the files still using them; the rest is integrated, finished or kept (owner, below) |
| Build order for item 4 | A to G done, each with its entry below |
| 5. Lints | done 2026-12-28: the exact command of `ci.yml` passes |
| 6. Tests that do not compile | done 2026-12-28 (`316e9f37`) |
| 11. Oversized files | done 2026-12-28 for all that ships; what no program ships stays as it is |
| 14. Release | prepared: archives for x86_64 and ARM, installer and its test, a second candidate that passes both and ran between two real machines; workflow run, tag and publishing open and wait for the owner |
| 7. Failing tests | done; the last 8 tested a client nothing answered and are replaced by those of step C |
| 8. CI honest | done, the lint gate too; no run on GitHub yet |
| 9. Identity gaps | done, with one more found on the way; needs a reviewer other than me |
| 10. Format number | done; needs a reviewer other than me |
| 12. Scenarios between machines | between three VMs, and between this machine and the cloud machine, done |
| 13. 24-hour run | `tests/e2e/long_run.py`; the first run, on an earlier build, began 2026-12-27; the one on the second candidate 2026-12-28 |

**Owner's answers, 2026-12-27:**

- Unused code is not thrown away because it is unused. Case by case: what it was written for, how good
  it is, what its live counterpart does better; then integrate, consolidate or finish it. Plug-ins and
  monitoring are needed, through Catalog and NGauge.
- TrustChain is the certificate authority, the certificate transparency log and the DNS resolver for a
  given asset, and nothing else.
- Caesar becomes a fully integrated payment portal, not a currency.
- Caesar holds nothing: A sends X, B receives Y, and the pair is recorded as a price point for the
  asset exchanged in the real world.
- A node lends 10 % of its disk by default; its user decides, up to 100 %.
- The 50,220 lines the review marked for the archive move to the local branch
  `archive/unused-2026-12` and leave this one. Everything else reviewed stays.
- Licence: Business Source License, then Apache.
- `trust.hypermesh.online` may serve as the second machine. Looked at, not touched: the virtual machine
  is switched off (`TERMINATED`), its firewall opens 9292/udp and 8443, not 8444.
- The review by someone else happens separately.

**Evidence for item 3 and 12:** `tests/e2e/two_host.py` boots three VMs on one host, each with its own
kernel, network card, disk and root user, and runs twelve scenarios in private and public mode. In
`packet_filter` the compiled filter lies where the node looks for it: a node loads nothing and is
reached; with `--kernel-filter` the filter is on the card and the other node stays out; without it
the other node is back. Logs: `/usr/lib/hypermesh/verification/beta_baseline-d12a44f2/vm1/`. This is
evidence between kernels, not between physical machines, and nothing here is deployed.

**Item 9:** each node has a recovery secret of its own and TrustChain's web server refuses an outside
address. Found on the way: every local user could read a node's secret keys, because folders were
made with the default permissions; they are now closed on every start. **Item 10:** blocks already
had a format byte, but an unknown one was read as if it were raw data, and a placeholder accepted
format 2; the data folder as a whole had no number. Data without a number is refused, not converted:
nobody has shown that this version reads alpha data correctly.

**Item 8:** the gate runs in `ci.yml`, in a container; audit, licence and source checks fail the build
instead of being ignored. Today's advisory list named 44 holes; 28 were closed by updates, 16 are
listed with reasons in `.cargo/audit.toml`: 13 only in Caesar, one not compiled, two not reached. Trying the job in its container
made the gate fail now and then, for faults of the product, all fixed: an asset acknowledged
before it was on disk was lost if the node stopped within two seconds; a stopping node exited before
telling its peers, which kept the dead connection for up to two minutes; a node refused as the wrong
one counted the caller as a peer for a moment. A fourth came up in a container without a disk of its
own: the node registered no storage. The new scenario `crash` fails on the build before and
passed 12 of 12 after; `absent`, which failed 1 of 72 under load before, passed 72 of 72 after.

**Item 7:** most tests failed because they expected something no longer true or all took port 9292,
but behind them were faults of the product, now fixed. STOQ finished one caller's handshake before it
looked at the next, so one caller that sent a first packet and fell silent kept every other node out
(45 s and more, without a key); the limit on connections and the time limit for a handshake were read
by nothing; a closed connection was never released; a caller that never said who it is stayed
connected; a refused one too; and gossip and metrics were taken from callers without a handshake. The
scenario `silent` (50 silent callers) fails on the build before. TrustChain's server and client still
turned the packet filter on, which item 3 had missed. One test was removed: it was named after replay
attacks and tested none. The last 8, in
`trustchain/tests/hypermesh_integration_tests.rs`, tested against a mock a client that asks HyperMesh to
approve certificates; no program answers that request. Step C replaced both.

**Step A, gateway limits (2026-12-27):** the gateway took any number of requests, connections and bytes
from anybody. It now holds each caller (an IPv4 address or an IPv6 /64) and all together to the
`[limits]` of `gateway.toml`. Found on the way, all fixed: after TrustChain was restarted lookups
failed until the gateway was restarted too; `/health` reported a stopped backend as up; inner error
text went to the public; the gateway did not stop in order; `/api/v1/ngauge/stream` showed invented
figures (503 until step E); a library call for unread bodies panics, which ends a release build. The
new scenario `limits` and the crash in `backends` fail on the build before. Gate 38 of 38, debug build,
one host. Not looked at: load from many addresses at once, and the limits behind a real network card.
`gateway/tests/endpoint_validation.rs`, `src/bin/test_week1_endpoints.rs`, `test_week1_endpoints.sh` and
`WEEK1_ENDPOINTS_IMPLEMENTATION.md` test or describe a BlockMatrix HTTP/3 server that no longer exists
(the tests skip themselves and count as passed); the review did not cover them, so they wait for the
owner.

**Step B, storage you lend (2026-12-27):** any linked peer could fill the disk and the memory of a node.
A node now lends 10 % of its disk unless its user says otherwise (`lend.storage`, up to 100 % or a
size; `lend.peers`), and keeps the last 5 %, at most 10 GB, free: with a disk nearly full, 10 % of it
is more than what is left. The 5 % is my choice, not the owner's. `store` waits for the peer's word
before it calls a shard sent. That showed that the gate had been passing on a false "sent": in
`hostile` all shards had gone to a peer that had left. What a peer does not take now goes to another
(scenario `gone`, fails on the build before), and a peer that answers nothing for 5 s counts as gone. Shards are read from disk instead of held in memory. New scenario
`lend`, fails on the build before. Open: lent space is never given back, and the chain names the peer
chosen first, even if another took the shard (step D).

**Step C, TrustChain (2026-12-27):** a node could not get a certificate for an asset from anybody, the log
was no tree, and names stayed on the node. Now every node is the authority of its own assets: whoever an
asset is shared with orders a certificate for its own key, with an answer to the owner's challenge and
all four proofs; the owner enters it in an append-only log with signed heads; the asset's names are told
to peers who may know of the asset. The asset is named by a URI, so no object identifier has to be
registered. Found by the new scenario `certificate` (fails on the build before): the signed head did not
cover revocations, so one could be taken out unnoticed; they are entries of the log now. The gateway
reads the public lookups from the node: the separate TrustChain server had answered them with a random
node id, zeros and empty lists. Taken out, kept on the archive branch: `trustchain.request_cert`, which
signed any bytes with the node's identity key; the older name messages, which told any caller every
name, those of private assets too; `ca_enrollment.rs`; the table of invented addresses. Gate 44 of 44,
debug build, one host; 2,773 tests of the seven crates touched pass. The C library was tried by hand
through Python. Open: a name moved to another asset leaves earlier certificates valid until they end; a
TLS client that does not ask the issuer accepts a revoked one; whether the beta still ships the two
TrustChain servers, which issue nothing. The certificates are ECDSA, as TLS clients require.

**Step D, finding and keeping shards (2026-12-28):** once stored, nobody looked after an asset: a peer
that left took its shards with it, lent space was never given back, `fetch` tried six peers in no
particular order, and the id of a private asset was the hash of its content. Now the owner writes down
who keeps which shard, asks them, checks a proof over a few, and gives what is lost or was with a peer
that is gone to another; there is no vote and no gossip, because the owner has every shard. Absence is
counted only while other peers answer, so a computer that was off for a week does not take everybody for
gone. New scenarios `departed`, `parted`, `crowd` and `secret`; each fails on the build before. From the unused code: the pause between moves and the count of copies
(`distribution/rebalancing`), last seen and one limit instead of three states (`network/cluster`), one
list of all who have a shard (`network/shard_locate.rs`). Those files are now superseded and still in the
tree, until the owner decides. The replication loop finds its source now, but has nothing to do before
peers report demand (step E). My choices: 24 h until a peer is gone (as planned), 30 days until a lent
shard is given up. Open: holders without a link to the one who fetches; no evening out when a new peer
comes; the size of a private asset still shows in its shards. Gate 52 of 52, debug build, one host;
all 134 test programs of the workspace pass (4,144 tests). A node with data of the build before starts
with this one, finds out who keeps its older assets within a minute and still opens them (tried by hand,
both modes, not in the gate). Step C had left Catalog's tests not compiling, unnoticed because only the
seven crates touched were run then: the published DNS type did not name the `asset` field. It does now.

**Step E, measurements (2026-12-28):** nodes sent a report about themselves every half minute that no
node could read, and it said 0 % processor. Now each measures its processor, memory and network
interfaces, what it keeps for others and what it would still keep; tells its linked peers through
NGauge's privacy filter; and asks a peer without room last. One figure decides that order, room: to
pass over busy peers would have put all shards on the few idle ones. The same report goes to everyone,
so that asking often does not average the noise out; an anonymous node tells nobody; a peer can speak
only for itself. A gateway beside a public node streams that node's report. New scenario `load`; it, and
the changed `anonymous` and `limits`, fail on the build before. Taken out: four places that read the
same files under /proc, the loop that weighed blocks nobody sends, IPC methods and commands that
answered invented figures or nothing. Windows, macOS and BSD say `null` or the memory only for what is
not measured there; that code was not compiled. A unit test failed once
in a parallel run and led to `HYPERMESH_ACCEPT_UNSIGNED_BLOCKS`, a switch from the alpha that let entries
without a signature through; it is gone. Gate 54 of 54, 939 checks, debug build, one host; all 134 test
programs of the workspace pass (4,114 tests).

**Step F, packages (2026-12-28):** a node publishes a folder of files under its name, in versions;
another installs it with what it needs, in versions that go together, and `package.lock` keeps them.
A package goes into `<first 16 characters of the publisher's id>/<name>`, the same on every machine.
Links, paths that lead out of the folder and a folder changed by hand are refused; so is publishing a
file that seems to hold a key or password, unless told otherwise. `[packages]` names the publishers that
are allowed or blocked. Seen on the way and fixed: an older version of a type was described with the
text, licence and needs of the newest; a few bytes from another node could unpack to more than fits in
memory (now no more than its owner said, or 1 GiB); two orphaned files are gone (`versioning.rs`,
`validation/dependency.rs`, both in the archive branch). Open: public packages only; no command to
uninstall; a peer keeps 1,024 received chains, so about 500 packages (since 2026-12-29 about 1,500 chains of one author); the check for keys knows the common
kinds. A node that runs as a service reads and writes the files itself, so it cannot reach a user's home
(`docs/guides/INSTALL.md`). New scenario `package`, which fails on the build before. Gate 56 of 56,
1,001 checks, debug build, one host; all 134 test programs of the workspace pass (4,125 tests).

**Step G, payments (2026-12-28):** one node asks another for money; the other pays through its owner's
own provider, a program or the sandbox; each signs what its own provider said, and the three statements
are a price others can see if both agreed. Caesar holds nothing (owner, 2026-12-27). Every step is on
the node's chain before it counts. If a node is killed while its provider pays, it asks what became of
the payment before anybody can pay again. The seller's account and the note are not in a published
price, only their hash. `caesar` is part of every node now, and the daemon no longer opens the packet
protocol's storage. The old commands (`wallet`, `balance`, `rewards` and so on) are gone from the CLI,
the C library and its five bindings. Seen on the way and fixed: a node could hear of a package before
its files, so assets are presented in the order they were written. Open: no ready-made provider for a
bank, card processor or wallet; a price proves that two nodes signed it, not that they traded; the
HTTP parts of the five language SDKs still ask for Caesar endpoints that nothing answers; the packet
protocol (`protocol`, `governor`, `settlement`, `holding`, `conservation` and others) is used by no node
and waits for the owner's word. New scenario `payment`, which fails on the build before. Gate 58 of 58,
1,079 checks, debug build, one host; all 134 test programs of the workspace pass (4,149 tests).

**Items 5 and 6, lints and tests that did not compile (2026-12-28):** tests whose code went to the
archive went with it, among them the plug-in suite `blockmatrix/tests/integration/` and
`multi_node_integration.rs`; the rest is repaired. `test_multi_node.rs` compiles, but its nodes are
simulated in one process, so it stays ignored and `tests/e2e/run.sh` is what counts. Of the 252 lints
most were noise. Three were not: a method that held a lock while it waited (no program could start it;
the node has its own loop), a DNS text record that could not be longer than 255 bytes, and names left
over from archived code. CI tested neither `base`, `hypermesh-ffi` nor the root `tests/`, and its
doc-test step could not pass for the node; both are changed, neither has run on GitHub. By hand, as in
`ci.yml`: formatting, lints and doc tests pass; with all features 132 test programs, 4,267 passed, 0
failed, 29 ignored.

**Packages before their files, the rest of it (2026-12-28):** step G fixed this for the first version of
a package only. The gate failed on it once (1,076 of 1,079 checks): a peer heard of a new version up to
2 s before its files, or for good if the publisher stopped in between. Measured on the build before: of 48
versions installed the moment they were heard of, 44 failed; now none, in four runs. Two causes, both in
`asset_presenter.rs` and `present.rs`: an asset kept the place of its first entry, and a chain was read
later than the list it was on. The `package` scenario now installs every version as soon as it is heard
of, and fails on the build before.
Shipped features: 131 test programs, 4,212 passed, 0 failed. Gate 58 of 58, 1,081 checks, debug build,
one host.

**One node per folder, and an archive that installs (item 14 prepared, 2026-12-28):** trying the release
archive on a machine with systemd showed what the gate had not: every command, `hypermesh status` too,
opened the node's folder itself before it asked the running node, and cleared up and replayed that
node's files under it. Measured on the build before, beside 8 loops of `status`: 19, 38 and 82 of 300
writes failed, and up to 1,032 commands; nothing acknowledged was lost. Now a node locks its folder and
commands ask it: 0 of 900 writes and 0 of 109,000 commands failed. New scenario `clients`, which fails on
the build before (8 of 20 checks). `domain invite`, `domain nodes` and `join` refuse, as planned; they had
reported success and done nothing. `set-privacy` did nothing either and is gone.
The archive for Linux now holds the gateway, its settings and two units; `scripts/release/package.sh` packs
it and `tests/e2e/installer.sh` installs it with `scripts/install.sh` on a machine of its own (podman,
systemd, no network): its 12 checks pass
with release builds of both programs. Not tried then: the ARM build (below), the workflow itself, `install.ps1`.
The workspace's version is now the release's, `0.2.0-beta.1`; it was 1.0.0, and a node compares releases
with it.
131 test programs, 4,214 passed; one of them, in `caesar-sdk`, failed in the full run (it started a
script another test still held open), was corrected and passed alone. Lints clean. Gate 60 of 60, 1,121
checks, debug build, one host.

**Oversized files (item 11, 2026-12-28):** of 195 source files of over 500 lines, 74 were split, and
none of the 121 left has code in the two shipped programs: checked by looking for each file's module
among the symbols of both. They were split by subject and their tests moved beside them, one crate per
commit (`32c62665` to `8ff82ac8`), by tools that only move text; the words before and after were
compared, and the gate ran after each step, with hypermesh-ebpf and ngauge together. The 121 are split
when their code is taken into use. The long functions written on this branch are shortened
(`run_connect` had 230 lines); about 95 older ones of over 50 lines ship and stay. With a build running
beside the gate one check failed: a command gives up on a node that needs over 5 seconds to start. It
now waits up to a minute if the lock file names the socket it asks, and else says which socket that is.
Tried with a node held up for 12 seconds: refused before, answered now.

**The ARM build and the release's build steps (item 14, 2026-12-28):** the workflow could not have built
for ARM. `cross` 0.2.5 brings a C compiler too old for the FALCON-1024 code, and no clang, which
`.cargo/config.toml` names. Both Linux targets are now built with zig (`cargo-zigbuild`). The build
steps, taken from `release.yml` as they are written, ran on a bare Ubuntu 24.04 for both targets, and
those programs were tested: for x86_64 the archive installs (12 checks) and the gate passes, 60 of 60
runs, 1,121 checks; for ARM the gate passes in full on programs built the same way on this machine,
under emulation (`qemu-aarch64`). No ARM hardware was used, and the rest of the workflow has not run on
GitHub.

Being slow, the emulator showed a gap in the fix above: a command that looked just before the node
locked its folder, and tried to open the folder just after, still gave up after 5 seconds. Looking and
locking are now repeated until one of them settles it. With a node held still for 7 seconds at that
moment, 2 of 432 commands failed before, and 0 of 978 now.

The full test run on a clean build found one failure among 4,214, `test_pipeline_with_large_data`: it
demanded 100 MB/s, which a busy machine does not give. It no longer asks for a speed; that crate's tests
passed again.

**What the first 24-hour run showed after 9 hours (item 13, 2026-12-28):** no check had failed, but node
a's memory had gone from 45 to 74 MB and its log from 1 to 58 MB. Three causes, all fixed. (1) The log:
one line for every shard that wanted more copies, every 30 seconds; it fell away with the shortening of
`poll.rs`. (2) Those shards did not need the copies: the demand feed counted all requests again every 10
seconds, so the count followed the time, not the demand, and each count left an entry that was never
dropped. The status files had said so (W1-35/W1-47). (3) Most of the memory: an asset's key was written
as a JSON list of numbers, encrypted, and written as a list of numbers again, 197 KB for every private
asset. As base64 it is 12 KB; the older form is still read. Two nodes that shared 2,000 and 1,000 assets
of 20 KB: 95 KB and 68 KB of memory per asset before, 23 and 16 now, most of it the signed entries of
the chain, which a node keeps in memory. `long_run.py` now also fails if the log grows twice as fast as
at first; it looked only at memory, open files and threads.

**Second candidate (2026-12-28, `51de93f7`):** both archives come from the workflow's build steps on a
bare Ubuntu 24.04. x86_64: installer test 12 of 12, gate 60 of 60 runs, 1,121 checks. ARM, under
emulation: the same gate, the same result. The two gateways are byte for byte those of the first
candidate, built an hour earlier. Its 24-hour run began the same morning beside the first one.

**Between two real machines (item 14, 2026-12-28):** node a on the cloud machine, b and c on the
development machine, linked by the public IPv6 internet; the programs were those of the
second candidate. All 12 scenarios of `tests/e2e/two_host.py` passed in both privacy modes, 454 checks.
The gateway scenario needed a second run in private mode: the test had fixed the gateway's address
before it knew node a's. b and c sit behind a router that lets nothing in, so only a could be dialled.
The cloud machine's own old services kept its ports; the test ran in a network namespace with a second
address of that machine. It was stopped before and is stopped again.

**First CI run of the branch (PR #7, 2026-12-28):** GitHub builds with Rust 1.101, here it is 1.98.1.
Found and fixed: four lints of the newer Clippy; a disk test that asked for 100 GB on an SSD, whatever
the machine had; a node that answered commands just before it had written the record of its own
dashboard, so that a slow machine counted 61 blocks for 60 assets (1 of 1,121 gate checks); one failed
test job cancelled the others; the compilation gate had 10 minutes for a build that takes longer without
a cache. With the fixes, here: the gate 1,121 of 1,121, the four changed crates 2,604 tests, Clippy
1.101 clean. These changes came after the second candidate, so the release will not be that build byte
for byte.

**Second CI run (`0cec4d1a`):** the CI pipeline is green: lint, 15 test suites, doc tests, audit, 14
release builds and the beta gate. Of the quality gates, compilation, security, performance and
documentation pass; coverage was cut off after 15 minutes, and could not have passed, because it looked
for its figure in the wrong file and took none for 0 %. Repaired and measured here: 57.9 % (38,842 of
67,096 lines) of the 60 % it asks for. That counts unit and integration tests, not `tests/e2e`, so
`node` shows 2 % and `hypermesh-sdk` 4 %.

**The gate's lines count too (owner's decision, 2026-12-28):** `tests/e2e/coverage.sh` runs the gate with
instrumented programs, `scripts/coverage.py` joins its lines with those of the unit and integration
tests. Which lines can run is still what tarpaulin says, so the gate adds hits and no lines, and the
threshold stays 60 %. Joined: 64.7 % of 67,096 lines (64.5 % in CI's container), tests alone 58.0 %; `node` 66.5 %, `hypermesh-sdk`
97 %, `gateway` 76 %, `blockmatrix` 70 %. Lowest now: `catalog` 49 %, `hypermesh-ffi` 49 %, `trustchain`
56 %, and `desktop`, whose 76 lines nothing runs.

**Open, seen on the way:** `PosTokenValidator` (called by no program) keeps its answer by token id
only, so a forged token with a known id would pass; to be fixed or removed before it is used.

**Self-signing, fourth candidate (2026-12-29, `548c1098`):** the owner asked that signing come from a
node's own proof at its first start, not from a separate key. A node now makes its root before it goes
online and proves it with its own state proof (`trustchain/src/ca/asset/own_proof.rs`). The same root and
a state proof made for the file sign text files: `trustchain sign`, `verify`. One such node on the
owner's machine signs releases, and `scripts/install.sh` names it. A node of an earlier build gets its
proof on the next start and keeps id and root. Also: the gateway answered a request that was too large
and hung up while the caller was still sending, so 4 of 60 callers lost the 413 (seen in CI); it now reads
the rest first. Gate 64 of 64 runs, 1,201 checks; 4,296 tests; Clippy clean; installer 16 of 16, with a
release signed by a node made for the test. `trust.hypermesh.online` runs this build; a fresh node here
joined it, installed from it and was refused the private file. The 24-hour run of the third candidate was
stopped after an hour, the one of this build began.

**Release workflow, first trial on GitHub (run 52455292896):** both Linux archives build, and the x86_64
one passes the installer test there. macOS and Windows do not compile: `hypermesh-ebpf` needs `aya`, which
is for Linux only; Windows had not even begun, because its shell could not read the command. An ARM Mac
was waited for for 40 minutes. A release therefore builds for Linux only; a run on a branch still tries
the others.

**Check `silent` compares now:** on a slow machine at GitHub, with instrumented programs, node b needed 5.7
and 6.5 s of the 5 it had, about 4 of them to start at all. The check now starts b once without the silent
callers and allows 5 s more with them. It still fails on a program that has the fault (one of 27 December,
before the repair): there b does not get through at all. The plain gate took as long as before.

**Two more checks depended on the machine, the program did not change:** `limits` asked four times whether a
second address of a home is refused while the first one floods, and now and then a request fell into a gap of
the flood and was rightly answered. It now lets both flood and adds up what they get: about 140 here, one home's share, where
a gateway that counts every address alone gives 140 to each and fails. `load` compared a share digit for
digit with what the gateway had read and written again; the 17th digit may differ (5 of 24 runs on two cores;
0 of 24 since). The whole gate then passed four times on one and a half to two cores (1,201 of 1,201 each).
That takes a minute and shows such checks before GitHub does: `systemd-run --user --scope -p CPUQuota=200%
tests/e2e/run.sh …`.

**A public node let in about 50 others and nobody after them (found 2026-12-29, before an announcement):** the
gateway sends every newcomer to the same node, and homes cannot be dialled, so the public network held about 50
nodes. No scenario had more than ten. Of 120 newcomers at once 57 got in and 63 had nobody. Two limits, 50 peers in
the node and 100 connections in STOQ, are one now: 1,000, and 100 from one home, so that one home cannot take every
place. `tests/e2e/newcomers.py`, with the public node on two cores like the cloud machine: 400 joined within 3 s, each
stored a file, the last one heard of all 400 after 13 s, and the public node held 141 MB. CI runs it with 70. The
program changed, so the 24-hour run begins again with this build (`candidate5`).

**Known, not changed:** `trust.hypermesh.online` lends 2.1 GB, 10 % of its disk, and is every newcomer's only peer
until two people dial each other. When that is full, files stay on their owner's node alone.

**One person could fill a node for everybody (found and repaired 2026-12-29):** the 24-hour run of `candidate2`
passed 1,541 of 1,542 checks. The one that failed was real: the log grew from 61 to 140 KB an hour, because all
asset chains are shown again after every new link and each wrote two or three lines. Behind it was worse. A node
kept 1,024 chains of others, first come, first served, for good: after 1,080 files by six people a new file was
found by nobody, neither then nor by who joined later. And messages had no limit: each of 3 MB cost the receiver
117 MB of memory, so about 16 would have ended the public node. Now one rule, `blockmatrix/src/fair_share.rs`:
nobody gets more than an eighth of the chains (64 MiB, about 12,000), the messages (64 MB), the invites (64 MB) and,
on a network that anybody may join, the lent disk; peers named in `lend.peers` are not held to it. A message has up
to 64 KB, and what a peer says up to 1 MB unless it is a shard or a chain. Announced shards, gossip and heartbeats
are bounded too. New scenario `greedy`: a peer sends all of it, and is told; the build before does not get through it
in 70 s. The same 1,080 files again: everybody finds the new one, a late newcomer after 13 s; and the large messages:
35 MB at most where it was 732. Gate 1,227 of 1,227, also on two cores; 120 newcomers 8 of 8. The release build of
`971c7737` (`candidate6`) runs on `trust.hypermesh.online`; a fresh node here joined it and had the list of targets
2.5 s later. The 24-hour run began again with it, and that of `candidate5` was stopped after 3.7 hours.

**Known, not changed:** an eighth is of a node id, and ids cost nothing, so eight of them can still fill a node
(`docs/guides/BREAK_IT.md` says so). Received chains never expire. All are shown again at every new link, one after
another, about 50 a second on one machine and 16 KB each; that is what a newcomer waits for.

**The 24-hour run of `candidate6` ended clean (2026-12-30, 07:32):** 1,542 of 1,542 checks in 24.5 hours; memory of
node a 27.5 to 33 MB, its log 55 KB an hour at first and 44 at the end. It is not the build that gets released: the
one with the repairs from two testers is `candidate7`, and its run decides.

**A node that comes back stops when names cannot be looked up (found 2026-12-30, not repaired):** every half hour a node
here goes back to `trust.hypermesh.online`, stores, leaves, and a stranger fetches. Round 28 failed: this computer had no
name lookup for some five seconds, and the node ended with exit 1. Reproduced with the release program and no network:
exit 1 after 10 s; nothing is lost, and `--gateway none` starts it. `node/src/gateway_entry.rs` says a node starts again
without its gateway, but it remembers the public node's name and not its address, and looks it up again (line 88).
The systemd unit starts it again after 5 s; by hand one has to. In the release notes; first repair after the release:
remember the address, and go on dialling. A repair now would change the program and begin the 24 hours again.

This closes the way "Step 05" below could break a deployed node. STOQ still sends no binding claim,
so the filter protects nothing yet.

**Security pass before anybody is invited to break in (owner, 2026-12-30; the release waits for it).** Done on the
branch: one place for signatures, each names its algorithm, and a node can change its key and stays the same node
(FIPS 206 is still a draft); a node gives up its other rights at start; node and gateway have users of their own;
damaged and odd input on every change; `hypermesh update`, with the old version back if the new one does not run; a
public node that makes itself, with nobody logging in (`scripts/deploy/deploy-to-gcp.sh new`); no public file names a
person's computer, project or login. The two faults of `candidate7` and `candidate8` in the entries above are repaired:
a node goes by the last address when a name is not found, and asks its gateway again while it is linked to nobody.

**`candidate10` (2026-12-31, commit `84642856`) is rejected too**, see below. Checking `candidate9` had shown that the
programs built on GitHub sat at the same address on every start; `scripts/release/package.sh` refuses that now. A
machine squeezed onto two processors showed that a gateway's early answer was taken for a refusal; repaired in node and
gateway. Gate 1,607 of 1,607 with its programs, installer 28 and public node 17 of 17 on GitHub. Its 24-hour run began
on 2026-12-30 at 23:32. The first gate on those programs had 1,605: on a fast machine the scenario `garbled` stored so
much that a node, rightly, kept no more for one author. The scenario is bounded now; the programs are unchanged.

**A node stood still for good when several programs stored at once (found and repaired 2026-12-31).** Four at once were
enough, after 60 to 300 files: `store`, `status` and `asset list` never answered again, until a restart; nothing stored
was lost. `1de95f5a` of the day before had brought it in, so `candidate8` on the public node does not have it. The loop
that tells peers of new assets ran its rounds with them inside its own task; one that had been handed the lock on the
chain while the loop waited for the same lock was never run again. Each round is a task of its own now. No scenario had
seen it, because all store one after another. New: a test at that loop, which the old code fails every time; 16 programs
at once in the scenario `clients`; and 16 at once every hour in the 24-hour run. That of `candidate10` was stopped after
2 hours, with 133 of 133 checks, as it can decide nothing any more.

**The release has no date any more (owner, 2026-12-31: "I don't care about the current release with the problems we
have").** First the faults that the tests could not see, because in them one thing happened after another. New scenario
`storm` (`tests/e2e/storm_scenario.py`): 24 hands at four nodes store, fetch, share, write and ask, while nodes are
killed, stopped, frozen and cut off, packets get lost and a disk is full. Afterwards all that was said to be done has to
be so. It found, on its first day: an answer to strangers that named the path of a file, and so the user, of this
machine; 0.3 s of waiting for nothing in every first `fetch` (304 ms before, 1 to 3 ms now); and a full disk that made
the others send the same again every two seconds. All repaired. It reproduces the standstill of `candidate10` too.
Six storms of a minute, up to one packet in ten lost, about 300 faults: nothing that was accepted was missing.
With 24 nodes around one public node it found the gravest so far, which needs no load at all: an owner spreads the
shards over all its peers, so a node linked only to the public one knew of every file and could open none of ten.
A reflector now passes shards on (`network/passing_on.rs`; new scenario `through`): 0 of 40 files missing after the
same storm, 9 and 14 before.

**Open, and the owner's to decide:** replacing the public node's machine, its firewall, the settings of the repository.

Claude Opus 5.6 - f3a1ec55

## Branch `pdl/stoq-first-contact` — Steps 01–04 recorded (2026-12-17, `15f1dabc`)

This section records what this branch demonstrates, level by level, and supersedes the
"start here" notes below where they conflict. Evidence levels stay apart: **component**
(named tests or a workspace compile), **guest** (a recorded disposable-guest-kernel run
under `/usr/lib/hypermesh/verification/`), **integrated** (shipped binaries across process
boundaries) and **deployed** (a recorded run on a deployed host). **No integrated or
deployed evidence was recorded on this branch as of 2026-12-17.** Earlier runs, including the 2026-11-20 guest
echo and the 2026-11-19 local installation, are not reproduced here and are not counted.
Every crate stays at phase alpha; nothing here is a beta designation.

- **Step 01 — dependency separation** (`4dfb9227`, `744a4f4e`, `494666a8`); evidence:
  component. redis is gone from every manifest. caesar is absent from the default
  blockmatrix, catalog and root dependency graphs (catalog takes the shared types from
  caesar-sdk; blockmatrix keeps caesar behind the opt-in feature `caesar`, which
  `release.yml` still builds with). Unused TLS declarations are gone from the root package,
  blockmatrix, stoq and trustchain, and `rustls-pemfile` is declared only by gateway. caesar
  is default-off, not removed, and TLS is not gateway-only: stoq, trustchain, blockmatrix,
  catalog and the ngauge `server` feature still use quinn, rustls and rcgen. The `caesar`
  test `cross_chain_bridge::tests::test_internal_bridge_lock_release_cycle` fails, as it did
  before the step.
- **Step 02 — shared contracts in `lib`** (`dd333af6`, `8d63914d`, `bd2657f7`); evidence:
  component. `LogicalAssetId`, `AssetRef`, `NetworkGenesis`, `NetworkMembership`,
  `OperationCommitment`, `ExecutionReceipt`, `ExchangeRecord`, `Direction`,
  `ExactAuthorization`, and a direction plus an optional `BilateralBinding` on
  `ProofVerifyContext`. These are contracts only: nothing in transport calls them.
  `Direction` is the one with a consumer outside lib (the `hypermesh-ebpf` binding key), and
  that consumer is itself unintegrated; `ExactAuthorization` has no consumer. A binding
  whose local node equals the peer is not rejected, and device-only assets have no defined
  origin. The S2.2 contextual-authorization slices (`947d9882`, `7f504cb3`, `6c52870d`) are
  merged on this branch; nothing outside tests constructs the authority or the replay table.
- **Step 03 — kernel gate on IPv6/UDP 9292** (`7cfe6679` to `193075cc`); evidence: guest,
  `/usr/lib/hypermesh/verification/guest_xdp-03X78EB8`. A packet to 9292 carrying a claim
  passes only when the claim is in conjugate equilibrium with the bound state (equal
  magnitude, opposite sign) for that session, commitment and direction at the same epoch; a
  claim with no binding is dropped; claimless packets spend a bootstrap budget that defaults
  to zero and reach only the local stack; IPv6 extension headers are walked and cut chains
  dropped. This validates a binding; it is not authentication. IPv4 is not gated and nothing
  attaches to a host.
- **Step 04 — Rust admission lifecycle and verified attachment** (`19043f3c` to `15f1dabc`);
  evidence: guest, `admission_aya_qual-Q7ymLh7h` (production Aya loader, uid 65534 with
  exactly the unit's capabilities); the negative control without `CAP_PERFMON` refuses to
  load (`admission_aya_qual-VXZMxcbq`). `BindingGate` verifies, admits with a kernel-checked
  deadline, replaces, revokes, withdraws bootstrap and accounts; attachment is verified
  through the kernel and loss is sticky and fails closed. **Unintegrated:** nothing in stoq
  or blockmatrix calls `xdp_binding_gate()` or `BindingGate`; it has not run under real
  systemd; verifier headroom is thin on one kernel (7.3.7); a detached program leaves 9292
  open until the transport uses the lifecycle.

### FAILED qualifications — open gates, never working

1. `tools/demo_gate/stoq_guest/run.sh` (libbpf-loaded program with a STOQ loopback echo):
   **FAILED**, `deadline has elapsed`, no stage reached (`stoq_guest-hmgWi5ZX`). STOQ sends
   no binding claim and the bootstrap budget is zero, so the gate drops the handshake. The
   2026-11-20 single-guest echo is therefore not reproduced on this branch.
2. `tools/demo_gate/stoq_guest/run_aya_qual.sh` mode `stoq` (Aya-loaded program with STOQ):
   **FAILED** at the handshake; load, attach and the fail-closed negatives pass
   (`stoq_aya_qual-e2KoFpPT`).

### Recorded test run and a deployment consequence (2026-12-17)

- **Workspace tests at `15f1dabc`** (`/usr/lib/hypermesh/verification/status_tests-15f1dabc/`):
  32 tests fail — stoq 17, trustchain 9, catalog 2, gateway 2, caesar 1, blockmatrix 1. Four of
  them pass when run alone (stoq integration tests share port 9292; one blockmatrix test
  depends on order). Not compared with a run before Steps 01–04. Status records count a
  feature as working only where the tests they name passed in this run.
- **Deployment consequence, read from the code and not run:** a node deployed from this branch
  with the kernel object installed would drop inbound STOQ handshakes.
  `scripts/deploy/deploy-to-gcp.sh` installs `hypermesh_xdp.o` where the node looks for it,
  `systemd/blockmatrix.service` grants the capabilities to load it, the node enables kernel
  acceleration on a non-loopback bind, and the gate drops claimless packets at a zero budget.
  Nothing admits a binding. This is the same cause as the two FAILED qualifications.

### Next: Step 05 (not started)

STOQ must send a binding claim, or the bootstrap budget must be set deliberately, before the
transport can run behind the gate. Facts read at `15f1dabc`: the listener opens before
kernel attach (`stoq/src/transport/manager/constructors.rs`); `IPV6_V6ONLY` is set after
bind and a failure only warns (`construction.rs`; fixed 2026-12-27, uncommitted); kernel acceleration falls back to the
standard transport unless `require_kernel_acceleration` is set, and no production caller
sets it (`kernel_acceleration.rs`); shutdown releases no enforcement (`connections.rs`).
Until the transport uses the admission lifecycle, nothing integrated or deployed can be
claimed.

<a id="current-user-demonstrable-gate-and-trial-order"></a>

## New session — start here (2026-11-20 UTC)

**Resume at the current verified published feature tip, without resetting.**
`012e30bd` is the demo/CI evidence baseline, not a checkout instruction.
[PR #6](https://github.com/hypermesh-online/hypermesh/pull/6) is a draft on
`cluster-dms-vcs`; publication is not a release or owner acceptance. Only Richard
signs off. Re-read actual HEAD, remote and current checks before work; this note
claims no CI result for its own prospective documentation commit.

### Find the work, then take one bounded assignment

On the existing operator host, the checkout is `~/hypermesh/core`.
Read `~/AGENTS.md` and the applicable role/project instructions first. Native
PDL is locally bound; if explicit selection is needed, use the real core project:

```sh
cd ~/hypermesh/core
export PDL_PROJECT=a48e58b0-92d4-4c52-8766-2255e7ad1e86
pdl status
pdl find 'four coordinator'
pdl get 6458dbd05472b3e9a9ce5c2d81022f6b061644b982d37111b4b8496c6e8012d9
```

That governor handoff links the core roadmap
`591ad60f82abd853251c6e59d1238cee1ae693d0bd89afc7a5a174bdbbae3452` and
current native work. Read its latest revision, then find/get the actual task;
a dated task state is not an implementation lease. Four coordinator lanes are
[Catalog](catalog/PLAN.md), [NGauge/STOQ](ngauge/PLAN.md),
[BlockMatrix](blockmatrix/README.md), and [installation/docs](docs/guides/INSTALL.md).
Operators report through their coordinator to the governor; independent trial
and exact-image review precede integration/publication. No implementation is
claimed to be running by this handoff.

### What someone can actually see

The public [45-second video and accessible transcript](docs/demos/stoq-xdp/README.md)
are a labeled replay of independently captured output, not a live public service.
The [reproducible guest fixture](tools/demo_gate/stoq_guest/README.md) exchanged a
fresh, identical 41-byte message using real STOQ/QUIC over IPv6 loopback in one
isolated Linux guest. Direct-libbpf XDP target counters advanced after handshake
21→23; the other-port control left them 25→25; detach returned ID 0. These are
packet counters, not payload-byte accounting or delegated STOQ/AF_XDP proof.
Separately, BlockMatrix locally reconstructed 36,000 identical bytes with four
data/two parity shards. Neither result is distributed asset retrieval, real PoS
authorization, two installations, public alpha or beta. Sources and reproduction
limits are in the [evidence index](docs/REMEDIATION_EVIDENCE_INDEX.md) and
[no-start local installation guide](docs/guides/INSTALL.md#without-a-network).

**Branch note (2026-12-17):** the echo above is not reproduced on `pdl/stoq-first-contact`.
The same fixture now fails because the Step 03 kernel gate drops STOQ's claimless handshake
(see the FAILED qualifications at the top).

### Current CI is red, not the predecessor diagnosis

At `012e30bd`, [CI Pipeline](https://github.com/hypermesh-online/hypermesh/actions/runs/44654638697)
failed on three `stoq/tests/ebpf_integration.rs` cases (`EADDRINUSE`) and 23
`hypermesh-ebpf` Clippy errors. The adaptive suite passed 7/7; the old NGauge lint
and pipeline-example diagnoses are not these failures.
[Quality Gates](https://github.com/hypermesh-online/hypermesh/actions/runs/44654638656)
failed compilation on stale `blockmatrix/tests/extension_loading_test.rs` APIs
(22 errors); its separate PR-comment HTTP 403 is a workflow permission failure,
not a code diagnosis. Historical missing BPF objects and compiler SIGILL remain
separate observations, not established causes of these current failures.

**Branch note (2026-12-17):** the `ebpf_integration` port collisions (`47698752`) and the 23
`hypermesh-ebpf` Clippy errors (`888d0503`) are fixed on this branch, but no CI run on it is
recorded, so CI is not shown green. `blockmatrix/tests/extension_loading_test.rs` is
unchanged and is still compiled by the all-features Quality Gates job.

### Next gates — not optional shortcuts

- **First assignment — authenticated producer:** get native task
  `f245edfe64fd9ad0818a604e73569e8936e3de7d554b33084fc6cd5ceae851a1`
  for the legitimate authority producer from Catalog creator/delegation binding.
  This precedes the downstream asset/network/action enforcement in actual shard
  seed and fetch paths. Joined-network membership, a known hash, a signature envelope
  or an unbound grant is not authorization. Preserve meaningful affirmative
  behavior and deny wrong scope/authority, revoked grants and replay before
  announcements or bytes; test missing-policy recovery and mirror loss without
  fabricated demand or premature completion. The attempted handoff retry patch
  is withdrawn/held after independent failures: do not resurrect or merge it.
  Find the native task with `pdl find 'authoritative asset scope'`.
- **Real demonstration:** on two independently installed IPv6 nodes, resolve
  one stable asset through network-scoped Catalog, authorize the operation with
  authentic contextual four-proof PoS, reconstruct identical BlockMatrix bytes
  over STOQ, and attribute that transfer to attached kernel XDP against a control.
  Include wrong/revoked/replayed authorization and mirror-loss cases. Local and
  guest prerequisites do not satisfy this gate; private proof need not be public.
  On this branch STOQ cannot yet pass its own kernel gate: both STOQ guest
  qualifications FAILED (see the Steps 01–04 section at the top).
- **Public alpha:** project/instance binding and deployed artifact health for
  `trust.hypermesh.online` remain blocked. Resume with read-only discovery under
  the native deployment gate; do not provision, enable APIs, change IAM or deploy
  on inferred project identity. DNS, authentication and timed-out probes alone
  prove neither a running service nor an outage. Require signed artifact identity,
  independent health and rollback evidence before acceptance.
- **Final product contract:** complete Caesar's financial transmission-only
  bridge and the paired SDK last; no persistent circulating coin is authorized.
  Catalog's remaining kind contracts, genuine proof sources, missing BPF/backend
  contracts and clean-clone lock/toolchain reproducibility also remain open.

### Preserve the checkout and resume safely

Keep existing dirty/untracked work, including the nineteen historical formatting
overlays; do not wipe, stash/reset, mass-format or blindly merge retained branches.
Use reviewed immutable SSD candidates under `/usr/lib/hypermesh`, never `/tmp`,
and pin/review cache, lock and toolchain inputs; a clean clone lacks the ignored
root lock. Follow the linked guides, use bounded resource/containment gates and
coordinate the shared Cargo lease. Resume by reporting the actual native task,
preimages, intended check and coordinator ownership—not by rerunning a stale
ledger command or treating an old PASS as current. No main merge or release is
implied.

Handoff signature: OpenAI model/effort unreported — 01a1f16b-5a78-72a1-a2ad-4948857cebf9.

## Historical prerequisite gate — superseded by the start-here status

The evidence below is **separate bounded paths**, not one working end-to-end
system: seven isolated software STOQ cases; 36,000 locally reconstructed bytes;
33 NGauge tests plus strict Clippy; and an independent guest XDP diagnostic with
port 9292 counted, off-target 9293 absent, and attachment confirmed removed.
These do not establish production STOQ-to-kernel wiring, authentic four-proof
admission, a two-install transfer or alpha/beta readiness.

1. **Reproduce prerequisites independently:** start with the [local no-start
   installation recipe](docs/guides/INSTALL.md#without-a-network). Repeat
   the bounded software checks, then the guest-only kernel prerequisite below;
   retain exact source/artifact identity and failures, not just exit summaries.
2. **Pass the user-visible asset gate:** independent installations must exercise
   real scoped asset/action and binary four-proof validation, authenticated
   session binding, wrong-scope/invalid-proof/replay rejection, mirror loss and
   reconstructed-byte identity. On two independently installed IPv6 nodes,
   resolve one stable asset through the network-scoped Catalog; authorize the
   operation with real Proof of State and reconstruct identical BlockMatrix bytes
   over STOQ, attributing the transfer itself to the attached kernel XDP program
   against a control. Demonstrate the actual interaction path; local
   reconstruction is not a substitute. No public disclosure of private data or
   evidence is required. Caesar's financial transmission-only token behavior
   and final SDK contract remain explicit completion gates, not proven outcomes.
3. **Qualify the public alpha separately:** the intended public CA/CT/DNS role
   at `trust.hypermesh.online` requires a proven running signed artifact, independent health checks, tested
   rollback and bounded operational evidence before acceptance. DNS observations
   and SSH/HTTP3 timeouts do not prove remote health or that the service is down.
   No new deployment is asserted; only Richard signs off.

**Independently tried guest recipe:** see the paired
[guest README](tools/demo_gate/guest_xdp/README.md). Run
`./tools/demo_gate/guest_xdp/run.sh` from the checkout. It requires read/write
access to `/dev/kvm`, a readable packaged kernel, clang's BPF target, GCC,
libbpf headers/runtime, QEMU, cpio/gzip and GNU utilities, and a caller-owned
writable SSD output root set through `HYPERMESH_GUEST_OUT_ROOT`;
`HYPERMESH_GUEST_KERNEL` selects the kernel. No sudo, installation or download
is performed, and unavailable KVM fails rather than falling back to emulation.
The runner uses a disposable 512-MiB/one-vCPU guest, no guest NIC/disks/host
mounts, and a 90-second QEMU timeout. Guest root loads the tracked C object via
libbpf, attaches generic XDP on guest loopback and drives the Step 03 binding gate
(`hm_binding.h`) with real UDP packets to 9292 and 9293 (claims, claimless packets,
extension headers, fragments), then requires `post_id=0` after detach.
It never attaches to the host kernel. This is **not STOQ traffic or the
production Aya loader**, not transfer-linked counters, authorization or
asset durability. The independent no-NIC KVM trial of the earlier runner passed at
00:39:47Z (2026-11-20 UTC): target-port map count 1, off-port count 0 and detach 0.
On this branch the Step 03 runner passes at `15f1dabc` (`guest_xdp-03X78EB8`).
Independent reproduction is required for each proposed release; the real
production interaction gate above remains outstanding.

## Historical execution and next work — observed 2026-11-19; fixture baseline `9f775b3b`

- **Catalog:** Twelve of 15 kind-specific system payload descriptors are committed (`27bd37a4`, `8cdc1633`); the exact four-kind candidate independently passed 33 focused tests and a Catalog library check. See the [Catalog plan](catalog/PLAN.md). Container, Economic and Blockchain definition contracts await owner clarification; application schemas remain separate. Scoped versioned registry, lineage/authority integration and real Proof of State (PoS) remain open.
- **NGauge / STOQ:** Canonical indexed provider IDs (`b04b391e`) and network-scoped DNS (`52d037f3`) are committed and have independent bounded tests. NGauge server-feature macro imports (`df53b039`) passed independent NGauge-package all-features/all-targets compilation, not a workspace-wide check. Remaining work: active serving and authenticated session/channel, scoped authority and IPv6 operation. Protocol scopes assets; participation does not transfer ownership.
- **Installer / guards:** Guarded offline packaging passed 68 Bash mock-artifact cases. A separate independently reproduced Linux x86_64 GNU trial installed the locally built BlockMatrix `hypermesh` without starting a node; relocated `--help` and `--version` exited 0 (`blockmatrix-node 1.0.0`). This is local development-binary installation, not authenticated vendor provenance, another-host portability or private-network join. See the [offline recipe](docs/guides/INSTALL.md#without-a-network). The observed latest tag `v0.1.0-alpha` has only the legacy `x86_64-linux` archive, not the expected Rust-triple archive/binary manifest: verified online installation is not available. Do not bypass integrity checks.
- **Build and tests:** Historical clean snapshot `46eebc2f` passed default-feature workspace all-target compilation and 93 focused tests. At the newer baseline, the two feature-gated fixture repairs in `4913bb92` passed their focused checks: BlockMatrix Gate 3 proxy 7/7 (one print-only summary), its privacy unit 1/1 (nine pair assertions), and root integration target 21/21 (four print-only placeholders). These are not end-to-end validation. The earlier all-features workspace snapshot failed on two QUIC examples and three missing BPF test objects; signed `9f775b3b` fixed the performance-fixture fields and passed its focused target check, not a QUIC, BPF or workspace clearance. Canonical open/scheduler programs for those objects are absent and the Linux BPF backend is explicitly simulation-only; compilation would not prove real kernel behavior. The formatting candidate’s initial compile check failed when cbindgen tried to rewrite its generated header on read-only source. The independently reviewed successor added that exact header to the 497 formatted Rust files: only the order of five prototypes changed, not their declarations. With all source mounted read-only, that candidate passed the default-feature workspace all-targets check (exit 0, 163.623 s) using pinned Rust 1.98.1 and the declared ignored lockfile. This is not an all-features or CI pass; integration and publication are tracked via PR #6. CI uses a moving stable Rust toolchain, and the repository does not track Cargo.lock; the reproducibility policy is awaiting owner clarification.
- **Delivery limits:** BlockMatrix asset-specific IPv6 locator/authority work remains design only. The next gates are owner/network/action binding, independent four-proof evidence, replay denial and real-network durability. The 17-project programme and 2,551 line-item backlog are unfinished; the bounded checks do not authorize main merge, release or owner acceptance. Preserve unrelated user work. The historical focused/default-workspace evidence above retains its stated snapshots; the current fixture compatibility bound is signed `9f775b3b` (2026-11-19), while the real local no-start installation was independently reproduced that day from the earlier source-bound development build. Neither establishes a newer whole-workspace pass. PR #6 tracks publication and integration. Feature → PR → main is the owner exception; only Richard signs off.

**Historical successor observations — 2026-11-19 (not current HEAD):** Independent isolated plain-QUIC `::1` trials succeeded for both the basic split and working examples; wrong certificates were rejected, and no-clobber/invalid-input cases failed closed. These are plain QUIC, not STOQ, post-quantum exchange or application admission. `88dd3454` makes the repository’s GNU default CPU configuration portable; the small fixture A/B check is not all-platform validation. At `9f775b3b`, actual GitHub formatting passed, while Clippy failed first on the filter warning; missing BPF objects and a `serde_derive` SIGILL also failed CI. The latest filter source check is not a full CI pass or a real BPF-backend result. A production private single-node start was **not attempted**: mandatory hardware collection and synthetic fallback violated the no-fabricated-proofs boundary. These dated outcomes supersede the QUIC-example status above, not the remaining security, BPF or workspace gates.

### Historical baseline and ledgers

The following baseline, phase expected/actual entries and dated ledgers retain their observation dates; they do not negate the bounded execution above. Follow current native task gates for further work.

## Baseline and governance

See [portable evidence index](docs/REMEDIATION_EVIDENCE_INDEX.md) for sources and measured limitations. Expectations are paper-level requirements, not completed features. Current source observations and isolated tests do not prove real-network operation. The 2026-11-06 baseline worktree was on `cluster-dms-vcs` at `13f6f078`, 17 commits ahead of local `main` (`27f6fc6a`), with substantial existing changes; preserve all dirty and untracked work. No local or remote-tracking `master` exists in the local inventory; remote freshness is unverified. Inventory and reconcile valuable integration units with the user before any change to them.

Authority: user decisions and applicable instructions govern; the owner-ratified Catalog/NGauge plan governs its explicitly settled contract; papers and VISION express protocol intent; ROADMAP identifies gaps; source and test artifacts establish only their observed behavior; real-network evidence establishes only its tested environment. Documentation may drift: record discrepancies, do not silently elevate code or an inconsistent paper into policy. Corrected architecture rejects Substrate's obsolete R15 node-address model; asset addressing remains distinct. Exact trust, sync scope, routing ownership, version identity and branch behavior remain user decisions. Four-proof acceptance is binary; an envelope signature cannot turn failed sub-proofs into authorization.

**Historical draft Git constraints (superseded by owner feature → PR → main exception above):** Do not overwrite or discard existing work. Identify dependency-ordered, reviewable integration units and their base/diff and preserve them before integrating valuable work into local `main`. Resolve the current branch/layout and any conflicting instructions with the user: no commit to `main` without a PR under `~/COORDINATOR.md`; do not merge remote `master` without owner sign-off; do not push unless the applicable remote-master merge condition is met, and obtain an explicit exception if publishing an unmerged PR source is required. Any conflict is an unresolved decision, not permission to choose a branch policy. No commits, merges, pushes or publication are authorized by this draft. Breaking wire/storage formats and hash-preimage changes are deferred pending explicit approval and a migration plan.

**Execution discipline:** Each sequential development phase freezes shared contracts, integration boundaries and non-overlapping file ownership before parallel work. Components include their own tests. Only after all component work in the phase finishes, run one consolidated QA stage: correctness and integration, security/privacy, efficiency, maintainability/code quality and compatibility. Failures require fixes and re-verification; do not waive failures to preserve a single pass. Record deliverables, actions, metrics, expected versus actual, evidence and decisions below after each phase. User alone signs off. No development, runtime QA, launch or release is represented as done here.

## Decisions required before dependent work

1. Approve this plan and scope; determine the Git/PR workflow consistent with the constraints above and how existing changes are preserved and integrated.
2. Specify identity-to-QUIC channel binding and replay defense; decide whether Private alpha may ship before strict PKI/CT/DNS, with explicit exposure and rollback conditions. Self-signed TLS plus a parsed proof is not authenticated channel binding.
3. Decide asset-chain presentation versus network-genesis adoption and the Private/Public synchronization and failure-domain guarantees, including Public spatial filtering. Device-local genesis/index must not be overwritten.
4. Decide Catalog version identity, same-name successor registration and metadata branch pointer. Inventory actual wire compatibility by endpoint/path and decide legacy behavior; protected operations must never bypass signature/signer verification, binary four-proof validation, session/channel binding or scoped authorization. Design, test and obtain approval for any required rejection, deprecation or migration; do not silently preserve an insecure fallback. Confirm the NGauge routing mandate where documents differ.
5. Approve software-only claim boundaries, hardware exclusions, supported platforms and release targets. Provide alpha GCP project, instance, zone and authorized read-only access/approved external vantage. Approve live canary scope separately.

## Phase 0 — Baseline, decisions, and integration preparation

- **Deliverables/actions:** Capture revision, branch, dirty/untracked inventory and dependency-ordered candidate integration units without altering them. Classify each claim as intent, source support, isolated reproduction or real-network validation. Resolve decisions above; freeze initial contracts and file owners for Phase 1. Document exclusions, migration constraints and recovery/rollback.
- **Claims completeness gate:** During the approved baseline and reproduction phases, enumerate every selected in-scope protocol, paper and user-visible claim, not just the seven findings. Give each a stable claim/source ID, exact conditions and prerequisites, real reproduction commands or runbook, negative controls, expected versus actual outcomes, evidence path, and verified, unverified, unsupported, unavailable or deferred disposition. Explicitly list deliberately excluded claims and why; missing claims or fields do not pass. Populate and verify this register during execution, not in this draft.
- **Integration deliverable (approval-gated):** Record each candidate feature-series and dirty unit with source, base, diff, dependency order and an accept/defer/reject ledger; none of the 17 commits is presumed valuable or approved. Preserve user changes and prepare a tested merge/revert recovery method. After consolidated QA and user sign-off, integrate only accepted units locally under the resolved branch/PR policy; remote `master` merge and publication are separate, separately gated actions. The absent `master` and main-commit rules remain unresolved; no merge, commit or push is authorized now.
- **Success metric:** User-approved boundaries, preservation/integration method and phase contracts; every finding maps to an owner and evidence. Accepted units are integrated only after the specified gates, with recovery verified and outcomes recorded.
- **Expected / actual:** Plan and evidence ready for review / draft only; no approval or integration. Public alpha exposure is undetermined: after the user reported updated permissions, 14:46–14:47 UTC retries hit local TCP/HTTP3 and strict known-host noninteractive SSH socket denial; gcloud could not initialize its credential store on the read-only home. No remote command ran; no node health or authentication conclusion follows.

## Phase 1 — Secure identity, admission and network boundaries

- **Contracts/ownership before work:** Freeze proof validation, channel-binding and admission interfaces; assign disjoint `stoq/`, `trustchain/`, `blockmatrix/` network integration and tests; assign a gateway owner for `gateway/src/dashboard_server.rs` and its dashboard tests/fixtures, and a separate CAESAR security-review owner for the dirty `caesar/src/cross_chain_bridge.rs` change and its relevant tests/fixtures. The CAESAR task is review only unless separately authorized. One integration owner controls shared `lib/` types and common fixtures; freeze exact non-overlapping file assignments before work.
- **Deliverables/actions:** Implement user-approved bilateral authentication and replay resistance, verified-or-dropped admission, scoped authorization, and independent Device identity/network membership. Correct Unicode identity rejection panic, validate received four-proof semantics before adoption, and resolve dashboard owner/admin scope mismatch and direct-message sender/key binding, recipient/signature validation and duplicate-ID handling; separately review the security-sensitive CAESAR recipient-check removal before considering that dirty unit for integration. Inventory actual raw-proof and signed-envelope behavior per endpoint/path. The documented fallback cannot bypass signature/signer verification, binary four-proof validation, session/channel binding or scoped authorization on protected operations; user decides compatibility after risks and tested rejection/deprecation/migration options are presented. Preserve frozen hashes unless user approves migration. Restrict XDP claims to actual encrypted QUIC enforcement; prevent unrelated traffic regression.
- **QA and metrics:** One consolidated phase QA as above. Invalid, replayed, substituted or unbound proofs fail; four valid proofs and authorized channel succeed; identity persists across restart/rotation; unrelated traffic behaves as specified. Test Private grant and Public admission boundaries; verify compatibility and no secret leakage. Record artifact hashes, test commands/results and limitations. Include Unicode-boundary rejection, validly signed invalid proof, dashboard scope matrix, direct-message spoof/wrong-recipient/overwrite tests and TLS relay/MITM threat tests.
- **Expected / actual:** Authenticated, scoped admission with negative controls / not implemented or verified under this plan.

## Phase 2 — Durable asset storage and Catalog VCS / NGauge DMS

- **Contracts/ownership before work:** Freeze Catalog version/branch semantics, asset-chain handoff, NGauge decision traits, BlockMatrix I/O and storage interfaces, STOQ transport, sync object and guarantees. Assign disjoint `catalog/`, `ngauge/`, `blockmatrix/` storage/swarm and transport integration owners; one owner controls shared interfaces and cross-component tests. No direct Catalog→NGauge wire or second lineage/version store.
- **Deliverables/actions:** Catalog writes/reads version and branch lineage with dependency DAG; BlockMatrix observes asset heads, executes mirror and reflection over real STOQ using Catalog-issued assets; NGauge selects actions only. Verify independent lineage before indexing, Private Grant before mirroring, Public authenticated admission, confidentiality and reference scope. Verify fetched bytes and durably store shards before provider advertisement; freeze canonical provider identity and exercise real index→plan→transport lookup (inconsistency is a contract risk, not a proven live outage). Preserve compression→whole-asset encryption→Reed–Solomon shard→distribution and copy-then-redirect as applicable; no post-creation shard splitting.
- **QA and metrics:** One consolidated phase QA. Real three-node distinct persistent processes and durable stores: issue version/branch, transfer, serve after writer stops, restart providers, validate lineage/identity, Private authorized and denied grants, Public admission, node failure and recovery; report placements and failure domains. Exercise RS reconstruction from k valid distinct shards and rejection below k and of corrupt shards; count duplicate copies separately, never call copies k-of-n. Record actual k/n and configuration, data hashes and exact fault sequence. Include wrong-byte, empty-fetch and failed-store negative controls, plus canonical identity index→planner→daemon transport. No unproven durability guarantee.
- **Expected / actual:** Durable verified multi-node asset service and DMS/VCS handoff / not established; three-node behavior and failure tolerance unverified.

## Phase 3 — Reproduction kit, installer and network creation

- **Contracts/ownership before work:** Freeze supported environment/claims, manifests and result schema, installer/config interfaces and test topology. Assign disjoint reproduction kit, installer, docs/examples and clean-machine E2E owners; shared test harness has one owner. All examples use real STOQ I/O and Catalog-issued HyperMesh assets.
- **Deliverables/actions:** Publish pinned source and dependency manifests, the authoritative versioned specifications (papers are a sibling of the core clone), binaries/build inputs and hashes, host/kernel/config/network topology, deterministic setup and teardown, exact commands, expected outputs, fault schedules and negative controls. Run named claims matrix in the evidence register; capture raw data and define statistical conditions before performance claims. No sleeps, mocks, clamps, disabled suites or simulated scale presented as measurements. Explicitly mark unavailable hardware/physical adapter assertions; preserve compatibility, not replace real functionality with stubs.
- **QA and metrics:** One consolidated phase QA. Independent clean machines install and create a Private network; test isolation and denied ungranted peer; create/join a Public network with correct admission, fail safely on invalid join, rollback failed installs/joins without damaging existing identities/data; verify reproducibility from manifests and negative controls. Record versions, actual commands/results, failures and resource costs. Unsupported platforms and untested configurations remain unclaimed.
- **Expected / actual:** Repeatable software evidence and recoverable setup on stated clean environments / not run; no hardware validation.

## Phase 4 — Controlled GCP canary and release decision

- **Prerequisites/actions:** Owner separately authorizes access, approved vantage, endpoint/identity scope, test window and rollback. Read-only inventory correlates instance IP/DNS, firewall, active service units/configs, listeners and deployed artifact hashes with revision. Then run only bounded benign DNS/TLS/HTTP3 health and valid STOQ handshake/authenticated-operation checks with approved identities. Clean unauthenticated client must be rejected for protected actions; health alone is not an auth bypass. No exploit, malformed traffic, scanning, brute force or load tests against live alpha.
- **QA and metrics:** This dedicated integration phase verifies pre/post expected versus actual ingress, valid and denied access, logs without secrets, service health and rollback; any failure is fixed and reverified with authorization. Only user decides launch. Post-launch monitor, record incidents/claims and feed the next ideation cycle.
- **Expected / actual:** Bounded verified canary and user release decision / blocked on access and approved vantage; no live auth conclusion.

## Draft plan QA status

2026-11-06 consolidated draft-document QA passed after corrections to ownership, integration gating, raw-proof fallback and claims completeness. User approval, implementation, runtime and security tests, and launch remain pending.

## Phase 0 bounded baseline ledger — 2026-11-09

- **Preservation/actual:** Read-only `core/` Git inventory before phase-0 document edits: branch `cluster-dms-vcs`, HEAD `13f6f0781746eab96f7211e9a21e05fc95e1ab0c`, 60 tracked dirty/deleted and 7 untracked paths (including this plan/report and `.pdl/`). This is a historical snapshot, not a claim that the working tree stayed unchanged; the later [alpha exposure report](reports/alpha-exposure-2026-11-09.md) added an untracked artifact. The parent folder is not a Git repository. No Git mutation, integration or source implementation was performed.
- **Expected versus actual:** Existing findings 1–7 were mapped to current source and candidate focused tests; finding 8 remains a separately flagged dirty CAESAR review item. The first storage attempt failed (`Permission denied`) before cargo. Governor then authorized a narrow private verification directory; it was created without touching an existing path. Focused offline/locked STOQ identity and NGauge planner unit filters passed, but neither proves Unicode boundary safety or the provider index→transport contract; four-proof admission tests were not run. Exact commands/results/limits are in the evidence register.
- **Metric/gate:** STOQ 2 passed, 244 filtered, 564 s; NGauge 5 passed, 255 filtered, 490 s; both exits 0. No phase acceptance, runtime/security claim, frozen contract or file owner established. Claims completeness and decisions remain open. Full raw compiler output was not captured; a marked incomplete result excerpt is stored in the private verification directory.
- **Next exact unit:** Independent consolidated QA may review this completed bounded baseline; component owners/contracts require user decisions. This is research/design baseline only; component development and phase QA have not started.

## Branch consolidation ledger — 2026-11-09

- **Owner direction / scope:** Consolidate existing branch work before new implementation, and establish scoped PDL status/development tracking for each subproject. This entry records bounded inventory/report results only; draft policy, architecture decisions and user acceptance remain unchanged. No merge, branch action, source implementation or automatic acceptance occurred.
- **Deliverables / evidence:** Private preservation and branch report `/usr/lib/hypermesh/verification/branch-reconcile-20261109-xpudas39/branch-reconciliation-report.md`, SHA-256 `8453d4337ec87bcd0afc6a46a3efb315b75d21075b971d0aa63ab7479d4ed2c5`; independent [branch reconciliation QA](reports/branch-reconciliation-qa-2026-11-09.md), SHA-256 `becbdc0d823c65b70d31858c8ccb65b91c64d54bebe0b3e22f237c5396163808`: PASS bounded point-in-time inventory/preservation/report only. Integration, runtime, security, product, native coverage and alpha acceptance remain blocked/unverified.
- **Expected versus actual / metrics:** Requested reconciliation before new work; actual preserved snapshots and conditional review order, no accepted integration. Of 21 non-main core branches, 17 are contained in main; the 7-ahead E-series is already within the 17 patch-unique DMS-series commits, so do not merge twice. Clouds, security and EVP candidate units remain proposed, not accepted. Captured core diff-check failed: 15 output lines, 13 diagnostics; no waiver or correction of source is implied. F1 Unicode diagnostic remains unfixed by existing branch content, based on source review, not a new runtime test.
- **Native tracking / limits:** Six pointers (five roadmaps and one root phase) were last read back at revision 1/status idea, not accepted/active. Subsequent root 40-second and core 15-second status calls timed out; checkpoint-focus outcome remains UNKNOWN, with no retry. The 25-component map is PROPOSED, not registered; census 2,551 candidates is staged, not imported. No PDL systems/service/store/config/tooling work is authorized or performed by this maintenance.
- **Alpha / later vantage:** [Latest alpha report](reports/alpha-exposure-2026-11-09.md), SHA-256 `ebf130f8eeb66a6b265062852db64a7faf0cfdb2291c8cd957c9e84ed94cabac`, identifies the owner's account and project `hypermesh-online` (display name HyperMesh Online), ACTIVE. Compute `SERVICE_DISABLED` prevents instance enumeration/IP binding; neither empty stdout nor prior timeouts establish zero VMs, alpha association, health or safety. Cloud changes are not authorized here; review account redaction before public publication.
- **Actions / next unit / workflow blocker:** User must resolve the observed main-only layout across all four remotes versus the PR/master policy and any publication exception, select exact accepted units and recovery method, then freeze contract/file owners. Preserve immutable refs/commit objects and verify restore before mutation; integrate only selected units in dependency order with consolidated correctness, security/privacy, efficiency and code-quality QA, then explicit owner acceptance. New F1 implementation follows branch consolidation, not before. Native per-subproject coverage and alpha association remain separate unmet actions; do not infer permission to change PDL systems or enable Compute.
- **Preservation / post-snapshot delta:** Earlier 60 tracked/7 untracked baseline remains historical; reconciliation captured later counts separately. This PLAN append is an intentional post-snapshot delta, not covered by the prior preservation snapshot. A fresh source/ref/dirty-byte preservation fence is required immediately before any merge or other mutation. Ledger fact-check is documentation-only, not product acceptance.

## Owner intent / pending decision — 2026-11-10

- **Attribution:** Owner direction in this session, 2026-11-10 (no message ID supplied): `trust.hypermesh.online` should provide HyperMesh CA/CT/DNS for the global-public scope endpoint and mesh, permitting listing/registration of public or private hubs, gateways, networks and assets.
- **Evidence level / limits:** OWNER-STATED INTENT, not verification of deployed service, protocol proof or API implementation authorization. Existing draft, branch-consolidation-first, workflow, acceptance and execution gates remain unchanged.
- **Pending owner decision:** Private-resource discoverability: hidden unless publication is explicitly opted into, versus a default public stub. Neither option is selected; no exposure/default policy is inferred.

## Component tracking status — 2026-11-10

- **Expected / actual:** Previously proposed map now has 25 component roadmap pointers created/read back at revision 1/status idea within core authority: 13 Cargo members plus 12 verified manifests. Parent core roadmap revision 2 changed notes only for owner trust intent. Governing Coordinator: `/root/coord_core`; component Coordinators UNASSIGNED. Core PDL client responded; this is not global service-health evidence, and no PDL infrastructure was touched. Nov9 proposed-map/timeouts remain historical.
- **Pointer evidence / limited QA:** Metadata QA PASS for pointer accuracy only: `/usr/lib/hypermesh/verification/component-qa-20261110-zXEy9u1g/report.md`, SHA-256 `84181b4b1e26676c66f8a5ecd76e6be9d3b76c5d653f2979a37fe9334a08995e`; machine checks SHA-256 `36f65de3bfe90aa4149ca1d33dde8464828df3f0d0be404bc75989ac13968f65`. Native ID map: `/usr/lib/hypermesh/verification/component-tracking-20261110-wQpEz278/handoff.md`, SHA-256 `e0639f089b5af054db8e371b579d72b07758b54f51aedf886204df2980acc966`.
- **Limits / next actions:** Pointers are not populated backlogs, implementation, acceptance or deployment; census 2,551 remains staged, not imported. Private-resource visibility remains PENDING owner decision; component backlog population and Coordinator assignments are future work. Branch consolidation/workflow gates remain unchanged. This append is post-QA recordkeeping, not a new development/QA phase or acceptance, and remains a post-snapshot delta requiring a fresh pre-mutation preservation fence.

## Core project map and owner policy ledger — 2026-11-10

- **Scope and expected / actual:** Correct the earlier component-pointer classification and Coordinator hierarchy without changing product implementation. The 25 existing pointers now comprise 15 direct core projects and 10 subordinate workscopes; direct `sdk` and `ui` pointers were added, for 17 direct projects and 10 subordinate pointers. Existing 25 records were revised notes-only from revision 1 to 2; new `sdk` and `ui` are revision 1, `idea`. Core roadmap `591ad60f82abd853251c6e59d1238cee1ae693d0bd89afc7a5a174bdbbae3452` notes changed revision 2 to 3. All 28 successful native changes used revision preconditions and were read back; one invalid upsert/precondition request was refused without a write. Parent references for subordinate workscopes are notes, not native containment relations. IDs and per-record captures are in `/usr/lib/hypermesh/verification/docs-mapping-20261110-p5riRvda/`.
- **Hierarchy / lanes:** `/root` Governor directly coordinates core product projects; Operators report through their respective project/phase Coordinators to `/root`. `/root/coord_core` is a temporary integration phase Coordinator, not a permanent core product umbrella. Project Coordinators are planned, unassigned until actually assigned. Documentation has its own `/root/coord_papers` lane; public and EVP support are sibling repositories, and papers belongs to the documentation lane. No peer coordinator is implied for docs, plans, reports, scripts, tests, systemd, target or dot-directories. This supersedes earlier governing-Coordinator statements, retained above as historical evidence.
- **Owner-confirmed policy and source:** Owner direction in this session as relayed by `/root/coord_papers`, 2026-11-10, no message ID supplied: target `main` via feature -> PR -> main, no direct-main commits or unapproved push/release and no fabricated `master`; consolidate existing branches before new implementation. Private entries are hidden unless the owner publishes discovery. Private networks may self-host/offline with their own CA/DNS; public registration is optional. The trust directory holds signed Catalog-issued discovery records/references; asset data, ownership and private access remain owner-controlled through Catalog/STOQ, with no implied private grant or separate version store. This supersedes the earlier pending visibility and branch-policy statements; endpoint roles remain owner intent, not verified deployment or authorization to implement or release.
- **Deliverables, metrics and limits:** 17 direct + 10 subordinate scoping pointers; 28 guarded native metadata writes and readbacks, no state promotion or Coordinator assignment. Source census 2,551 remains STAGED, not imported; pointers are not populated backlogs, readiness, acceptance or deployment. Prior component QA addressed the old pointer set only and does not verify this correction. No code, Git, cloud or PDL infrastructure work is claimed. This ledger is a post-snapshot documentation delta.
- **Next actions:** Coordinator to arrange one independent consolidated metadata/documentation QA after the writing phase, including correctness, security/privacy, efficiency and code quality; correct and reverify any failures. Existing branch consolidation and separate approval gates remain before implementation; assign Coordinators only when authorized. User acceptance and deployment remain unclaimed.

## Metadata QA correction — 2026-11-10

- **Gate / expected:** Independent consolidated metadata/docs QA failed on 25 current pointer notes retaining the superseded phrase `workflow choice pending`; see `/usr/lib/hypermesh/verification/docs-mapping-qa-20261110-oCGHgEfv/report.md`. The authorized correction was an exact notes-only replacement, then independent re-verification. Earlier 28-write ledger remains historical.
- **Actual / stop:** Five corrections were confirmed and read back at revision 3: desktop, mobile, sdk/python, sdk/csharp and sdk/go. The sixth guarded write, sdk/cpp ID `3cafd76e2358701e9b45db3aaa85782768dfae24d5fb3d28810980ac9c30a7df`, timed out; its outcome is UNKNOWN. No replay or further native operations were performed. Thus 33 metadata writes are known successful in the overall phase; 34 are possible. The remaining 19 records were not attempted. Captures and per-record journal: `/usr/lib/hypermesh/verification/docs-mapping-20261110-p5riRvda/`. Independent QA has not reverified this correction; the failure remains open.
- **Next actions:** Coordinator to resolve the unknown outcome through an authorized, bounded read after service availability, without blind replay, then decide how to complete the remaining correction and independent re-verification within the approved budget. No product, release or user acceptance is claimed.

## Post-verification status maintenance — 2026-11-10
- **Authority / expected versus actual:** Governor released the prior original-byte fence for this ONE append after independent read-only warm-phase procedure/evidence PASS; workspace completion was expected but remains INCOMPLETE. This is status maintenance, not product QA, security acceptance or lock policy approval.
- **Actual team assignment:** All 17 core project Coordinators ACKed provider-team handoffs; exact role/ID map `/usr/lib/hypermesh/verification/docs-mapping-20261110-p5riRvda/provider-team-assignments.md`, SHA-256 `83f7f15d5c7c73364f750d06ce22121955d98158502226ce74f8abad43d1986c`. Operators → respective project/phase Coordinator → Governor; docs is separate, `/root/coord_core` temporary integration phase only; ten nested scopes inherit caesar/sdk/stoq/ui parents. Actual native assignments remain UNWRITTEN.
- **Native gap retained:** 33 known successful metadata writes, possible 34; sdk/cpp outcome UNKNOWN after bounded read also timed out, 19 note fixes unattempted. Metadata QA FAIL/INCOMPLETE remains unwaived; canonical 17/10 maps and captures remain `/usr/lib/hypermesh/verification/docs-mapping-20261110-p5riRvda/handoff.md`.
- **Confirmed owner policy unchanged:** feature → PR → main; no direct-main commit or unapproved push/release. Private discovery opt-in only, private self-host/offline CA/DNS with optional public registration; signed Catalog discovery references, owner-controlled assets/access via Catalog/STOQ, no implied private grant or duplicate version store; endpoint intent is not deployment.
- **New replacement actual:** Commit `13f6f0781746eab96f7211e9a21e05fc95e1ab0c` with explicitly unchanged COPIED ignored preincident Cargo.lock SHA-256 `daef800d7371cb32c4c1b6b8ecee51cc1a49d2ca65f3a1287bcf3b3c08ef0b43`: NGauge five passed / 255 filtered. Old unsafe 14-substitution QA remains FAILED/excluded, not recovered by replacement evidence.
- **Workspace actual / limits:** Cold 600s + 10s kill returned -9; warm 1200s returned 124; both INCOMPLETE, no Finished or error diagnostic. Unused-import/eBPF warnings observed; last compiling FFI is context, NOT established cause. Warm report `/usr/lib/hypermesh/verification/warm-check-20261110-33sTKP8u/report.md`, SHA-256 `ab9a15a4213c473ecf3077e0c081495be1e78d71066e961f674c187846fa8f02`; Governor received independent read-only native QA PASS for bounded procedure/evidence, not workspace/product completion.
- **Preservation:** All protected original fences and 18 candidate inputs unchanged through warm post-fences; no owned compiler remained. This authorized append is a later documentation delta; no code, merge, commit, push, security/product acceptance or new lock policy follows.
- **Next intent, NOT execution lease:** FFI build-stall SOURCE investigation, not a third blind rerun; STOQ F1 two-file fix plus bounded private handshake-helper decomposition under 500/50 limits, exact code lease forthcoming, with no API/hash/wire/proof semantic change. Branch de-dup found no existing fix; necessary integration repair, not duplicate feature work.
- **Cloud artifact audit:** Independently verified error consumer `projects/hypermesh-online` matches projectId; numeric `731944638137` absent from error, so no independent numeric match. SERVICE_DISABLED establishes no VM binding, NOT zero VMs; source alpha report unchanged. Hardware harnesses absent; source 2,551 census remains staged, not populated backlogs.
- **Action / new fence:** Freeze PLAN at its post-append SHA before F1 worktree/new fences. No PDL systems/cutover/importer tooling, replay or infrastructure repair; later recordkeeping requires a new Governor lease. User alone gives final integration/release acceptance.

## Post-phase documentation and bounded execution ledger — 2026-11-10

- **Documentation deliverables / expected vs actual:** 17 source-specific project PLANs are DRAFT under actual assigned Coordinators; native IDs are identity references only, not populated backlogs or native controller assignments. Initial generic drafts, three architecture omissions and two role/ABI wording blockers failed documentation QA historically; corrections received the same independent consolidated final bounded docs QA PASS for the 17 plans. Evidence: `/usr/lib/hypermesh/verification/project-plans-20261110-OVgdZi3e`. This is not product acceptance.
- **STOQ F1:** signed locally `e767abadec1597d567a6cd8785b7958cd53ee02c` atop `13f6`, exactly two files, 15 bilateral tests and independent QA; no merge, push or product acceptance.
- **FFI bounded check:** corrected isolated phase `/usr/lib/hypermesh/verification/ffi-remainder-20261110-EtvYnhwv` used 1,300 manifest files, 170,713,002 bytes, and one offline locked j6 all-targets check: exit 0 in 73.915 seconds; independent bounded FFI QA PASS. No tests were executed; this is not workspace, security or product PASS. TrustChain unused-import warning observed.
- **Excluded evidence:** old unsafe 14-substitution QA, raw-label defects and failed 240-second staging capture remain FAILED/excluded. No blanket rehabilitation or root-cause proof follows.
- **Native and census:** CORE read timed out at 124 with empty output (`/usr/lib/hypermesh/verification/cpp-native-reconcile-sbn5tgnm`); no GET or retry write followed. sdk/cpp outcome UNKNOWN, 19 fixes pending, 33 known writes and possibly 34; 2,551-item census remains STAGED, not backlogs.
- **Next actions, intent only:** Full workspace check on the 18-commit F1 candidate with verified SSD cache and focused BlockMatrix F4 contract research; this documentation phase executed neither. Record outcomes and unresolved decisions before user-only acceptance.
- **External limits:** Compute SERVICE_DISABLED is not evidence of zero VMs; the numeric project identifier was absent from the error and alpha association remains unbound. Hardware harnesses remain absent. Existing owner policies remain unchanged; no deployment or product acceptance is claimed.

## Post-verification compile and F4 research ledger — 2026-11-10

- **Host compile / expected vs actual:** Candidate `e767abadec1597d567a6cd8785b7958cd53ee02c` with copied ignored lock `daef800d7371cb32c4c1b6b8ecee51cc1a49d2ca65f3a1287bcf3b3c08ef0b43`, pinned Rust 1.98.1 and private SSD cache ran exactly one `cargo check --offline --locked -j6 --workspace --all-targets`: exit 0, 295.023 seconds, Finished 4m49. Report `/usr/lib/hypermesh/verification/stoq-f1-workspace-20261110-v496nP9U/report.md`, SHA-256 `b383ba7bfb5c77f73a38e4c72e7518de5ee76733af9e1b1c4bb5d706a0e4939c`.
- Independent bounded QA PASS covers the 13-Rust-member host compile and matching original/candidate, 18 inputs, 1,300 cache files, root PLAN and 17 docs. No tests, 17-project build, runtime, security, real STOQ, kernel or hardware operation, or user acceptance is established. eBPF program compile failure and future Rust compatibility warning require separate component gates, not a whole-host compile failure.
- Original preflight STOP resulted from a malformed 62-character digest; no Cargo ran then. Authoritative 64-character cache validation `7a28bc8141bcac83de12fa8e1a3011fff19038653183f8188b72c2d5bc87b346` was revalidated before the one check; no tampering conclusion follows. All historical failures remain excluded.
- **F4 / Catalog research:** Source supports executor discarded bytes and false providership, plus store memory success despite disk failure, without durable acknowledgement/reload rehash. Existing signed BlockAssetEntry and Sharded pointer are reuse candidates, not proven asset/version/owner provenance.
- Ratified `plans/phase-dms-vcs_catalog-ngauge-distribution.md` D28 leaves stable versus fresh per-version asset hash open; D9/25–26 specify version ENTRY, D36 its selected shard set, and D37 private Grant first / public authenticated mirror. Private discovery is not a Grant. Open gaps are identity mapping, owner/delegation signer binding and exact version ordinal/commitment fields.
- **Decisions/actions:** Two asynchronous user choices remain pending: strict atomic fsync/restart/idempotent retry, and stable asset ID plus version commitments versus new per-version ID. No F4 implementation lease or approval is implied. Next intent only: classify eBPF compile warning with its project Coordinator; no kernel load or system change.
- Native PDL sync remains unavailable: sdk/cpp UNKNOWN, 33 known writes and possibly 34, 19 pending corrections; 2,551 census items remain staged. Alpha association and absent hardware conditions remain unchanged. No product acceptance.

## Local repair consolidation ledger — 2026-11-10

- **eBPF fix / expected vs actual:** One C-file repair uses private `syscall_exit_ctx`, two handlers, and static offset 16 / size 24 checks for x86_64 source-derived Linux 7.2. RED four errors became GREEN BPF object; the actual `ebpf-loader` feature C compile gate returned 0. Standalone object is not embedding, kernel verification/loading, other-architecture or actual Zen ABI evidence.
- Bounded 500/50/3 QA PASS followed an initially insufficient inactive gate. Fresh source binder exited 0 with matching pre/post SHA-256 `65a8a0be051ba33199be3838537081b13172fe75f2d1b4e43dcba2d6473d76fc`; GREEN and feature objects shared SHA-256 `ebd86cddf19596f66a6ea91e8bd621c9988384182298dcacad7c32669fb8cc58`. Earlier missing test-source hash limitation remains.
- Signed local `49d48cf7bc68a08d436b921227bce118ca53c6da`, parent F1 `e767abadec1597d567a6cd8785b7958cd53ee02c`, contains exactly the C file and signature G. One legitimate commit used configured plain GPG with execution-only fail-closed batch/no-TTY/pinentry-error/no-autostart/no-retrieval wrapper; no persistent config, key or signing-policy change, unsigned commit or human approval is claimed. Evidence: `/usr/lib/hypermesh/verification/ebpf-commit-20261110-UqHlbMu9`, `/usr/lib/hypermesh/verification/ebpf-sys-exit-20261110-LBPOGu`.
- Prior QA made two official public web reads despite its restriction; historical stash and two-tag pre-phase baseline gap remains disclosed and unproven. Fresh commit and integration comparisons of all refs including tags and stash unchanged except owned heads do not rehabilitate the old gap.
- **Local integration:** Original `cluster-dms-vcs` fast-forwarded `13f6` → `49d48cf7bc68a08d436b921227bce118ca53c6da`, exactly two selected signed repairs, one FF exit 0 / 4.616s, three source/index paths updated, `ORIG_HEAD` at `13f6`. The 88 preserved states, 27 pre-existing untracked paths, 17 plans, user dirty blobs/modes, unrelated staged entries, lock and other fresh refs were preserved; a different independent read-only integration QA passed. Report `/usr/lib/hypermesh/verification/local-ff-consolidate-20261110-dEikBlFD/report.md` SHA-256 `0f60844713af877f4090972b12e08a4b5db55c65a42e49836574569871a723f5`; recovery bundle SHA-256 `7dcfa75af0c4fcfb5cbc4d54d230f04bcb8093157fa45046cec277d6952f2ac2`.
- No main/remotes, push, PR, release, cloud, PDL or kernel changes. Current user-dirty source is not validated by the earlier clean 18-commit host 13-member check or affected C checks; programme completion and release readiness are not established.
- Seventeen DRAFT plans have bounded docs QA PASS; native sync remains unavailable: 33 known writes, possibly 34, 19 corrections pending, sdk/cpp UNKNOWN, 2,551 census items STAGED. No new calls.
- F4 strict disk acknowledgement and stable versus new asset identity remain two owner questions; no implicit approval, F4 code, provenance or wire choice. Alpha association, runtime E2E, install, hardware and production lock policy remain unverified/open.

## Owner decision record — stable asset identity

- **Expected / actual:** Phase 2 Q1 logical identity was open; the owner decided: “stable identity is key - assets contain their own chains - host nodes validate/sign/mirror/reflect”. Stable logical asset identity across versions is settled, not an implementation claim. Phase 2 Q2/name-slot remains open.
- `VersionRef`/IPC wire encoding, format migration, ownership transfer and `Block.calculate_hash` remain undecided; no signer, cryptography or schema choice is implied.
- Durability question #1 is **not approved**: owner response was “I don't know what you're asking”. The Governor rephrased it as whether a stored mirror survives restart; this does not require every reflector to persist. Further owner clarification is pending.

## Owner clarification — mirror availability and context

- Owner: “if the mirror is gone it's no longer active and it's previous work stays with the previous squashed chain within that context and would be treated ephemerally but the interactive nodes would store the interactions on their local exchanges (that's how data persists without exploding)”. This supersedes the earlier mandatory stored-mirror-restart premise, not approval of that durability proposal.
- Engineering derivation: active availability/count is separate from historical context; departed mirrors are inactive, prior work remains with the previous squashed chain in context, and participating nodes store interactions on local exchanges. No universal persistence, deletion, TTL or squash format is prescribed. Investigate existing documentation and code and test retained interactions; no full-payload, durability or reconstruction guarantee is claimed.
- F4 discarded bytes can still defeat actual current servability; absence of storage alone is not necessarily a durability violation. Stable logical identity and asset-owned chains remain settled; hosts validate/sign/mirror/reflect. Encoding, typed format, ownership transfer and `Block.calculate_hash` remain undecided. This records intent, not implementation or approval.

## Active-mirror post-phase status — 2026-11-11

- **Owner intent:** Investigate/test the existing model; no payload-retention choice or permanent mirror is awaited. RAM serves, fresh RAM is empty, optional disk reopen works in the private component probe, and hints are independent. Two initial attempts ran no tests because ignored lock and then untracked `cluster_sim` were missing; corrected inputs manifested 24 target paths. Empty/genesis initial state is not history proof.
- **History probe:** Nonempty signed members and old proofs were retained in a historic seal. Full-block `from_blocks` kept the seal but cleared the pool; substantive pruning removed seal body and latest lookup while header identity remained. Wrong member/path/root and tampered FALCON were rejected by appropriate separate checks; structural membership is not signature validation. Evidence: `/usr/lib/hypermesh/verification/ffi-remainder-20261110-EtvYnhwv/context-retention-probe-20261111/history-probe-attempt{1,2}`.
- **Implementation / actual:** Signed local `3490c59738327999f3e9756c392c9fac8dbf2784` atop `49d48cf7bc68a08d436b921227bce118ca53c6da`, four production and two test files: decode and byte-hash mirrored bytes, hold them in shared serving store before provider/count publication; index-owned hold survives ordinary owner release, retries are idempotent, publication/removal ordered, withdraw/expiry releases hold, and failed claims do not grow empty buckets.
- Borrowed-reference/removal-race and 64-empty-bucket-leak QA failures were corrected and independently reverified. Mislabeled store-executor and old codec gates remain excluded as lifecycle proof. Evidence: `/usr/lib/hypermesh/verification/active-mirror-implementation-20261111-LH9HQb/{implementation-plan.json,final2_executor,final2_store,commit-evidence-20261111}`. Synchronous disk I/O inside the store lock remains an efficiency action.
- Local original DMS fast-forward `49d48cf7` → `3490c597` ran once, exit 0 / 0.515s, exactly six paths/index entries; other dirty, untracked, staged and fresh refs including tags/stash, 17 plans, lock and root were preserved. Different independent integration QA PASS: `/usr/lib/hypermesh/verification/active-mirror-local-ff-20261111-CoLewcwy/report.md`, SHA-256 `88d31f32c093644921e024f15331a64530848ccebf27cf9dcfb8c9639c7afbe6`; recovery SHA-256 `e66cc45bb8962064a935882abcd18a3cc3b5c2f81cc9a4a12ffcda25d4bd94af`.
- **Limits:** No authentication, owner/version provenance, historical journal, physical durability, real STOQ/Catalog, current user-dirty source or product proof follows. No main, push, release, PDL systems, alpha or kernel change is claimed. Source phase is not programme completion.
- Participant receipt/witness production journaling, delivery and trusted historic-root recovery remain unwired. Daemon `owner=None` fails closed; `fixture.with_owner` is not the production owner path. Full blocks in memory are not disk-restart proof; payload recovery is not demonstrated, genesis StoragePointer is not shard data, and offline is not network isolation.
- **Next intent, not a user question or code lease:** Read-only contract design for verified OWNER versus HOST binding and bounded participant-receipt persistence, without a global version store or format policy. Native client last unavailable: 33 known writes, possibly 34, 19 pending, sdk/cpp UNKNOWN, 2,551 census staged; no new native calls.

## Signed integration and remaining gates — 2026-11-11

- **Expected / actual:** Integrate the scoped private candidate without disturbing user work. Signed `53f64c0ab9e6d0f36c4d2df6eaec55e253ae75d0` (parent `3490c59738327999f3e9756c392c9fac8dbf2784`, 20 files) and signed Catalog fixture `7f2d0d0eae872b939619a4a47e4135f3b3d6ff40` (parent `53f64c0`, one file) were locally fast-forwarded once on original `cluster-dms-vcs` from `3490` to `7f2`, exit 0 in 1.001 s, 21 target paths. Independent integration QA PASS is bounded to this clean candidate; other user-dirty code is not validated.
- **Preservation / metric:** Before mutation, two-file/index/ref and 89-state backups plus bare restores of both heads and 21 blobs were captured. Two transient document reversals were followed by mandatory mapping; no reset, stash or force. Both original user comments remain exact and unstaged (CLI `aeed4efe9978e579d28e7fb42f8bd387c9b22497f4adedc4f72e15ab66bf28bc`; PeerContext `689d95b7b6593da7bf4fc2d2d0b8960e58fb2bca7ebc8c29f0d7f91830af2388`). Other 87 states, 27 untracked names, 39 fresh refs except DMS advance, staged patch, lock and private feature were preserved; `ORIG_HEAD=3490`. This five-file documentation append is an intentional post-fence delta.
- **Listener / test evidence:** CLI `--stoq-bind-address` defaults to `::`, not persistent configuration, admission or advertised-endpoint policy. Explicit loopback skips both STOQ and node kernel acceleration before probing; the public Rust/serde flag defaults true for non-loopback. `accept_next` distinguishes connection, terminal closure and per-peer error, while the old wrapper remains compatible. Bounded bad-ALPN, healthy, idle/closed and legacy error cases passed. Anonymous production `::1` bind, occupied rejection and SIGTERM exit within 0.166 s passed, without `NoIncoming` warning. The earlier 3,950,306-warning / 406,893,412-byte flood in about 11 s occurred **after SIGTERM**, not at idle startup; its failed observation remains historical.
- **Workspace / Catalog:** Initial 13-member all-targets check failed (exit 101, 155 s) on a missing `Arc<ShardStore>` argument. The signed fix uses the same fixture store for Seeder and ConsumerProviderManager without weakening assertions. Corrected candidate plus two user-comment overlays passed one `cargo --workspace --all-targets` check (Cargo 0.91 s; wrapper 2.00064 s); this compiled 13 Rust workspace members, not 17 projects, and executed no tests. The named Catalog version-mirror/reflect test executed once and passed in 186.007 s using an in-process `MockShardTransport`, not real wire E2E.
- **Native tracking:** The old sdk/cpp unknown was settled at revision 3; the 25 workflow corrections are accounted for. Seventeen direct draft chains contain 17 planned tasks: 51 explicit creates plus 119 native-generated standard steps, 170 records, bounded independent metadata QA PASS. This first intake is not the staged 2,551 census, full backlogs, native controller assignments or approval. Provider project Coordinators report to `/root`; Operators report to their Coordinators; documentation has its own lane and `/root/coord_core` is temporary integration coordination.
- **Security and remaining work:** Private TLS `AcceptAll`/no-client-auth is verified transport configuration, not by itself proof of an application admission bypass. Audit real FALCON/PoS, channel binding, identity scope and replay before claiming private two-node/shard, Catalog authentication or installer behavior. Asset identity and asset-owned chains are settled; hosts validate/sign/mirror/reflect. Production owner-bound creation, participant witness retention/delivery and trusted context anchor remain unwired; no permanent mirror, mandatory fsync or global-history policy is inferred. Legacy long/deep code and synchronous ShardStore I/O under lock remain efficiency/quality work. Copied ignored lock was build input only. Historical compiler, import, visibility, layout and hook failures were corrected; the old unsafe 14-substitution QA remains failed and excluded.
- **Alpha / gate:** HyperMesh-only Compute list on 2026-11-11 14:46:15–25 returned `SERVICE_DISABLED`, exit 1, for consumer `projects/hypermesh-online`; `[]` proves neither VM count, binary nor health. No API, IAM, cloud, kernel, main, remote, push, PR or release change. `trust.hypermesh.online` CA/CT/DNS is intent, not deployment proof. Hardware is unavailable. No user acceptance, private-auth proof, real-network durability or product readiness follows; only the owner accepts. Next: independently review this post-phase documentation/native delta, then separately authorize further security and integration work.


## Private validation and participation reconciliation — 2026-11-11

- **Expected / owner intent:** Nodes/identity and peripherals are assets; nothing needs public proof when privately validated, but private validation is not no validation (owner source `aeeb6ecaf58ade151b46e65bff45ca86bbbbb86ae61813302a2f45f70d3342f2`, rev 2). “Security comes ONLY Through Privacy” is owner intent, not a proven security theorem. Requirement `053ec618d7939997952f6707f210c41fd3939d90da9bfdba4eac48f42d877c87`, rev 2, records an obligation, not a passed gate.
- **Settled participation boundary:** Owner answer: “Network-scoped participation; device ownership stays unchanged” (question `9bdc8932736d68cbbd49a22f2a8f3aa78fc90ad8720738783d00862412f45bb6`, rev 2). A bank/network controls asset/identity participation scoped to its network; owner-controlled peripherals and device ownership remain unchanged. Joining or host signing is neither title transfer nor an arbitrary resource grant. No public identity/evidence mandate or remote enforcement over unmanaged devices follows.
- **Actual / bounded evidence:** The 19-file uncommitted registry candidate has independent scoped PASS evidence `b4c2450c8aba54d3ffa5669d880bb59f02a79d5189593b2284b72062041e1b09`: local baseline RED, corrected synthetic controls, codec and 13-member compilation only, not live private authentication. The private resolver is a design, not an implementation; genuine authenticated session/context association and four independent evidence sources are missing. Mocks or structural signature checks do not fill these gaps. Routing/demand corrective design is underway, with no implementation at this dispatch (`fc8a69ae5cc92b842d84496c0a78f8c08a1d5df0639d027f74acd0666f423d29`). Seventeen first-intake tasks do not cover the staged 2,551 census or establish completion.
- **Explicit alpha correction / history preserved:** The documented project from CLAUDE is another one, not the earlier `hypermesh-online` target. Its earlier `SERVICE_DISABLED` result does not establish failure of the documented alpha project. Finite local gcloud/SSH attempts (describe, direct Compute, strict SSH and gcloud version) reached cutoffs with empty output; DNS establishes only `35.208.78.211`, not a host handshake, VM health or project association. Native alpha task `fb6ef50aa5489df06a3ff47d1d0ccec0864c82916b8c9003ac00500f5f07dc3c`, REVIEW rev 10; no cloud changes.
- **Remaining actionable gates:** Bind the genuine authenticated session to its authorized security scope/context and channel; obtain independent evidence for all four proofs, enforce binary acceptance and deny replay. Implement and independently verify the resolver and corrective routing/demand work under separate authorization; independently review this two-plan documentation phase. Private resolver contract `/usr/lib/hypermesh/verification/peer-session-20261111-y9i3z7t4/private-resolver-design/contract.txt`, SHA-256 `0640d3f7538fd1fc90878a94c15933d627d15f56095915bd2250f1efaa7048e9`, §7 is owner-answered by the participation decision above. No new cryptography/wire choice, readiness, hardware/physical proof, source-publication approval or user acceptance is claimed.
