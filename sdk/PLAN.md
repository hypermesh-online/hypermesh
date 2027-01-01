# sdk delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: Child intent: [cpp](cpp/README.md), [csharp](csharp/README.md), [go](go/README.md), [python](python/README.md), [typescript](typescript/README.md); no parent root document was found. Native roadmap identity `cde9843c467b5d3f55c726a207a60cc9bf42f232fdc1049c769fa503846ae018` is a reference, not a populated backlog. Actual provider-team Coordinator `/root/coordinator_sdk` is ACKed handoff-only, not a native controller assignment.

## Scope and current gap

Sources: sdk/cpp/README.md; sdk/csharp/README.md; sdk/go/README.md; sdk/python/README.md; sdk/typescript/README.md. Five child client intents exist even though parent root docs are absent; parity and compatibility are unverified.

## Next proposed sprint

- **Deliverable/action:** Build a language-by-language compatibility matrix and implement prioritized authentication/error fixtures across the five clients.
- **Proposed exclusive file ownership before code:** `sdk/cpp/, sdk/csharp/, sdk/go/, sdk/python/, sdk/typescript/ and their tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze gateway API/version and FFI ABI with respective owners; nested scopes inherit SDK ownership.
- **Future acceptance criteria:** Tests to add per language: valid authenticated call succeeds; invalid token, unavailable daemon and incompatible response surface errors without token disclosure.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Roadmap identity is not a populated backlog; the old sdk/cpp unknown was settled at revision 3 (PLAN.md, "Native tracking"); the 2,551-item census is staged, not imported. Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
