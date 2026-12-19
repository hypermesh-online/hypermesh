# desktop delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `7591bb6a5fb66f5dd3229806cfd3f5ba28c7bbdf7c277a52763ba29bd197d5f2` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_desktop` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md:78–94 §Daemon binary placement; crate-status.toml:18,21,30. Sidecar externalBin packaging and daemon lifecycle require a reproducible install path.

## Next proposed sprint

- **Deliverable/action:** Prepare a platform-scoped sidecar packaging unit with startup and recovery fixtures.
- **Proposed exclusive file ownership before code:** `desktop/ shell configuration and desktop-owned tests; UI frontend is separate`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze daemon executable provenance, lifecycle and supported platform/version with runtime and UI owners.
- **Future acceptance criteria:** Tests to add: approved bundled sidecar launches and reconnects; missing, tampered or incompatible binary reports failure without exposing secrets.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
