# blockmatrix delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `9ea04b4a5fabaec4ebc0ab44bddbb5df514ea9aac6c7721ee753d50734d2307b` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_blockmatrix` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Architecture/Key Features; crate-status.toml:91 (sync pull) and ngauge/crate-status.toml:25; src/network/replication_service/executor.rs:73–109. Authenticated sync pull is inert: the pull connection never completes the bilateral handshake, so catch-up sync returns no blocks. The F4 discard defect is corrected in code: `StoqDmsExecutor::fetch_and_register` hashes the fetched shard, retains it in the in-RAM ShardStore and registers a provider only for servable bytes. Universal disk persistence or restart is not approved.

## Next proposed sprint

- **Deliverable/action:** Make authenticated sync pull and F4 active-serving/advertisement boundary explicit, with failure and availability tests.
- **Proposed exclusive file ownership before code:** `blockmatrix/src/network/replication_service/executor.rs and BlockMatrix network/persistence tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze Catalog → NGauge → STOQ retrieval identity, authorization and active-serving boundaries; investigate existing exchange retention and decide sync object/version and failure domains, not settled sovereign-chain intent.
- **Future acceptance criteria:** Tests to add: valid fetched bytes are currently servable before advertising; wrong bytes, empty responses or unavailable serving must not advertise a current provider. A departed mirror is not counted active; historical context and local exchanges are separate. No blanket restart persistence assertion.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.

## Actual active-mirror phase — 2026-11-11

Signed local `3490c59738327999f3e9756c392c9fac8dbf2784` is fast-forwarded into the original DMS branch with independent bounded integration QA PASS; see [parent ledger](../PLAN.md). Mirrored bytes are decoded, byte-hashed and held in the shared serving store before provider/count publication; index-owned holds survive ordinary owner release, retries are idempotent, publication/removal ordered and withdraw/expiry releases holds. The earlier race and empty-bucket leak were corrected and reverified. This establishes bounded component behavior, not physical durability, historical recovery, owner/version authorization or real-network operation.

Expected next: read-only design of verified OWNER versus HOST binding and bounded participant receipts; production journaling/delivery/trusted historic-root recovery remain unwired. Investigate/test existing model rather than ask for a payload choice. Sync disk I/O under store lock remains an efficiency action. User-dirty source is not validated by the clean candidate evidence; no implementation lease or acceptance is implied.

## Post-integration status — 2026-11-11

- Signed `53f64c0` and Catalog fixture `7f2d0d0` advanced original DMS locally from `3490` to `7f2`; independent bounded integration QA passed. Original dirty code is not validated by the clean projection; user comments and preservation evidence remain intact.
- QA8 test-only cfg layout passed four BlockMatrix configurations after the legitimate hook-path correction, not a bypass; the first failed attempt remains historical. Listener QA7 validated bounded anonymous loopback and clean SIGTERM, not private authentication or two-node shard transfer.
- Stable asset identity and asset-owned chains remain owner intent; hosts validate/sign/mirror/reflect. Creator-owner proof, participant witness retention/delivery and trusted historic context anchor remain unwired. No permanent mirror, mandatory fsync or global-history policy follows.
- **Next gate:** Security review of FALCON/PoS, channel binding, identity scope and replay before private E2E; separately address synchronous disk I/O under the ShardStore lock and remaining long/deep code. No owner acceptance or implementation lease follows from this entry.
