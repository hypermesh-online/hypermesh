# gateway delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `59dc15430f3c5234ede3a6330b80cfdbbbf06786fe3af8615e2f36015b71883d` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_gateway` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Architecture/Authentication; crate-status.toml:18–19,31. Backend forwarding panics today (`gateway/src/proxy.rs:47`). Production STOQ forwarding via NetworkManager and HTTP/3 bootstrap binding need defined integration evidence.

## Next proposed sprint

- **Deliverable/action:** Implement a bounded authenticated forwarder seam and bootstrap/channel-binding fixtures after interface agreement.
- **Proposed exclusive file ownership before code:** `gateway/src/dashboard_server.rs, gateway/src/ and gateway-owned tests/fixtures`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze STOQ NetworkManager, TrustChain four-proof/channel binding and scoped authorization contracts.
- **Future acceptance criteria:** Tests to add: authorized bound session reaches intended scope; wrong signer, replay, failed proof or cross-scope request is rejected.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
