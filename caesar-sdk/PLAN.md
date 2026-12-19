# caesar-sdk delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `af9625cbd098562f94b0a399e5864174a4b7fcf4b4e94d873c4b738edfce4a70` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_caesar_sdk` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Traits/Usage; crate-status.toml:22–23. UPI adapter guide and concrete examples need completion and verification against the actual interface.

## Next proposed sprint

- **Deliverable/action:** Deliver a reviewed ingress/egress adapter guide and executable example fixtures with error cases.
- **Proposed exclusive file ownership before code:** `caesar-sdk/README.md, caesar-sdk/src/ and caesar-sdk-owned tests/examples`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Agree settlement and failure semantics with Caesar before changing adapter contracts.
- **Future acceptance criteria:** Tests to add: an adapter success maps to expected receipt; rejected or failed adapter returns an error and never asserts settlement.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
