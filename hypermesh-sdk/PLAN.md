# hypermesh-sdk delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: No root README/SPEC/DESIGN/ARCHITECTURE was found in the bounded source census. Native roadmap identity `94b356327c40e31b0dce0cb73ede9db6aedcc4f9b4f7dd2fb427072aa3c0b615` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_hypermesh_sdk` is ACKed handoff-only, not a native controller assignment.

## State on 2026-12-27

The request side of the SDK is built and run by `tests/e2e/run.sh` (scenario `sdk`) against two
nodes; the guide is [docs/guides/SDK.md](../docs/guides/SDK.md). The sprint below, events, is not
started.

## Scope and current gap

Sources: crate-status.toml:29. Event subscription and daemon IPC need a supported lifecycle and error contract.

## Next proposed sprint

- **Deliverable/action:** Specify and implement subscription setup, event delivery, cancellation and reconnect behavior with fixtures.
- **Proposed exclusive file ownership before code:** `hypermesh-sdk/src/ and hypermesh-sdk-owned tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze daemon IPC versioning, auth and event semantics with daemon owner.
- **Future acceptance criteria:** Tests to add: ordered valid events reach a subscribed client; daemon loss, malformed event and cancellation do not report silent success or leak state.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
