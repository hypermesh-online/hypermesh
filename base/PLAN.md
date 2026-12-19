# base delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [SPEC.md](SPEC.md). Native roadmap identity `4557cbff4f002c8e1d0548217d1e84aa9c08f2157b0e02e35c815c31292425e9` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_base` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: SPEC.md §Layering, §STOQ integration; crate-status.toml:26–27. Link flap healing and QUIC migration need a defined integration path; SPEC.md:10–18,54–67 contains withdrawn R15 node-address intent.

## Next proposed sprint

- **Deliverable/action:** Specify and implement link-state recovery and transport migration at the agreed seam, with component tests.
- **Proposed exclusive file ownership before code:** `base/src/substrate.rs, base/src/adapters/ and base-owned tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** lib node identity and node/STOQ injection; freeze migration interface, never revive R15.
- **Future acceptance criteria:** Test to add: a controlled flap restores a usable session; lost interface, migration failure and unsupported backend fail safely without false connectivity.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
