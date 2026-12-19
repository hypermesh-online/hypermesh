# mobile delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `178cc582a7dc4291626865db9638f91a24871296fc69744b71ab1ea426a9ca9a` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_mobile` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Capability-token flow; crate-status.toml:12,23,25. Real daemon challenge flow remains distinct from synthetic behavior.

## Next proposed sprint

- **Deliverable/action:** Replace reliance on synthetic challenge in the scoped integration with an authenticated daemon challenge and device-safe error handling.
- **Proposed exclusive file ownership before code:** `mobile/ application source and mobile-owned tests; sdk/typescript/ is separately owned`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze gateway K2.5, SDK and daemon challenge/token audience, expiry and revocation contracts.
- **Future acceptance criteria:** Tests to add: valid daemon challenge authenticates; synthetic, expired, wrong-audience and unavailable-daemon cases cannot grant access.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
