# caesar delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `bdeb5bc46c611eef3361dd2c5a5a885f6169efd27966a8f4fbeac73dc2e71f9d` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_caesar` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Architecture/Modules; crate-status.toml:17,52–57. Real multi-node QUIC and external-rail behavior remain unverified.

## Next proposed sprint

- **Deliverable/action:** Specify a bounded multi-node packet/settlement experiment and adapter boundary with simulated external rail explicitly labeled, then implement its component fixtures.
- **Proposed exclusive file ownership before code:** `caesar/src/ and caesar-owned tests, including caes-token/, scrolls-app/ and stripe-gateway/ scopes`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze STOQ authentication and Caesar SDK settlement interfaces; external rail and live financial scope need separate approval.
- **Future acceptance criteria:** Tests to add: valid packet settles with conservation; duplicate, failed rail and replay do not settle twice or create value.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
