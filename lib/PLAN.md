# lib delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `a12e8a87b806ed4c23d7bfae6502d900073c6c0f01f3b083ece314c42f6f8ff6` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_lib` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: `confidence` in `lib/src/proof.rs`; crate-status.toml:59. Confidence vocabulary changes risk dependent public API compatibility.

## Next proposed sprint

- **Deliverable/action:** Inventory public API and design approved migration before any confidence-vocabulary removal; do not blindly break dependents.
- **Proposed exclusive file ownership before code:** `lib/src/ shared types/proofs and lib-owned tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Before removal require public API compatibility and migration gate with STOQ, TrustChain, BlockMatrix and SDK owners; no unapproved wire/hash-preimage changes.
- **Future acceptance criteria:** Tests to add: supported dependent clients/SDKs compile and retain semantics; incompatible or removed vocabulary is detected with an explicit migration path. These checks are future gates, not executed.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
