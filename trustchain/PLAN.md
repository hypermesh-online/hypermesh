# trustchain delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `adfd46a11eea853e87ba661f00e932365eb395a42753432ffcc53af054374104` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_trustchain` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: README.md §Binary Authentication/Proof of State; crate-status.toml:86. D4 divergent validators and proof/session binding need a single defined acceptance boundary.

## Next proposed sprint

- **Deliverable/action:** Inventory divergent validator paths and reconcile them against binary four-proof validation with explicit failure fixtures.
- **Proposed exclusive file ownership before code:** `trustchain/ proof, certificate and bootstrap source and TrustChain-owned tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze identity/channel binding with STOQ and gateway; no consensus chain or global genesis graft.
- **Future acceptance criteria:** Tests to add: all four valid proofs permit only authorized bound session; each failed proof, divergent result and replay must deny.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.


## Private resolver participation boundary — 2026-11-11

- **Expected / owner clarification:** Nodes/identity and peripherals are assets. Private validation need not become public proof; private validation is not no validation (owner source `aeeb6ecaf58ade151b46e65bff45ca86bbbbb86ae61813302a2f45f70d3342f2`, rev 2). “Security comes ONLY Through Privacy” records intent, not a proven theorem. Requirement `053ec618d7939997952f6707f210c41fd3939d90da9bfdba4eac48f42d877c87`, rev 2, is an obligation, not evidence of a passed security gate.
- **Resolved owner question:** “Network-scoped participation; device ownership stays unchanged” (`9bdc8932736d68cbbd49a22f2a8f3aa78fc90ad8720738783d00862412f45bb6`, rev 2). The bank/network controls participation of assets/identities within its network, not device ownership. Peripherals stay owner-controlled; joining/host signing grants neither title transfer nor arbitrary resources. No public identity/evidence mandate or remote unmanaged-device enforcement is authorized. This answers §7 of `/usr/lib/hypermesh/verification/peer-session-20261111-y9i3z7t4/private-resolver-design/contract.txt`, SHA-256 `0640d3f7538fd1fc90878a94c15933d627d15f56095915bd2250f1efaa7048e9`.
- **Actual / gap:** Resolver design exists but is not implemented. Genuine authenticated session/context association and four independent evidence sources remain missing; mocks and structural signature checks are insufficient. Independent scoped registry PASS `b4c2450c8aba54d3ffa5669d880bb59f02a79d5189593b2284b72062041e1b09` covers a 19-file uncommitted candidate, local baseline RED/corrected synthetic controls, codec and 13-member compile, not live private-auth admission. Routing/demand corrective design remains unimplemented at dispatch (`fc8a69ae5cc92b842d84496c0a78f8c08a1d5df0639d027f74acd0666f423d29`).
- **Remaining actions / success gates:** Implement only under a separate authorized phase; independently establish all four proofs and genuine authenticated session association with security scope/context and channel binding, binary acceptance and replay denial. Preserve private evidence/identity boundaries and owner-controlled assets. No cryptography or wire format is selected here; consolidated independent documentation QA remains pending, not self-approved.
- **Status correction / limits:** 17 first-intake tasks are not the full staged 2,551 census or completion. No cloud change, hardware/physical proof, readiness, source-publication approval or user acceptance follows.
