# hypermesh-ffi delivery plan

**DRAFT — proposed work only; not a ratified protocol, native backlog, implementation authorization or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [C_ABI.md](C_ABI.md) (no README, SPEC, DESIGN or ARCHITECTURE exists). Native roadmap identity `21b45624e3e4846a90b5e07597ed3b73be8eb0bd20d00e4814f27ed5edb27090` is a reference, not a populated backlog. Responsible assigned provider-team Coordinator `/root/coordinator_hypermesh_ffi` owns the current diagnostic phase; initial handoff-only ACK was historical, and native controller assignment remains unwritten.

## Scope and current gap

Sources: C_ABI.md; crate-status.toml `[features.in_development]`. The crate builds and its 36 library tests passed in the run recorded at `15f1dabc`; the open gap is the 42 daemon-IPC wrappers, which mostly call IPC methods the daemon does not register or whose replies the SDK cannot parse, and that no test enforces the ownership rules in `include/hypermesh.h`.

## Next proposed sprint

- **Deliverable/action:** Inventory ABI ownership and error behaviour per exported function, and agree the IPC method names and reply shapes the wrappers depend on with the SDK owner; no blind workspace build.
- **Proposed exclusive file ownership before code:** `hypermesh-ffi/ source, headers, build inputs and FFI-owned tests`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Dependency/decision gate:** Freeze ABI version, memory ownership and lifetimes with SDK owners; diagnostic execution needs separate authorization.
- **Future acceptance criteria:** Tests to add: valid allocate/use/free succeeds while respecting explicit ownership, lifetime and library-pointer preconditions in `include/hypermesh.h:99–101,721–727`. Freed or nonlibrary pointers violate those preconditions and can cause undefined behavior; document that boundary or detect misuse only in an appropriate sanitizer harness, without promising graceful double-free handling. Verify incompatible ABI is identified before use.

## Phase status and limits

The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain.
