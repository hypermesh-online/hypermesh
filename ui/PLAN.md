# ui delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `666747e4fe679b7ff08f49ac55ca5049949dfd3c8981f24c7cbb8ee25a6db308` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_ui` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §In Development; crate-status.toml `[features.in_development]` (lines 19, 26, 27, 29). No `/api/v1/*` request from `ui/frontend` is answered end to end in this tree: the typed client and hooks call paths the gateway forwards over HTTP/3 to services that answer none of them, and gateway forwarding itself panics (`gateway/src/proxy.rs:47`).

## Next proposed sprint

- **Deliverable/action:** Inventory actual runtime client calls and select one user-visible authenticated operation with an agreed fixture before cosmetic Storybook work.
- **Proposed exclusive file ownership before code:** `ui/frontend/ runtime client and UI-owned tests; desktop shell and gateway are separately owned`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Agree selected API, auth/privacy state and daemon lifecycle with gateway and desktop.
- **Future acceptance criteria:** Tests to add: selected authorized operation renders current data; unauthorized, stale-cache and offline cases expose no private data and show actionable errors.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
