# stoq delivery plan

**Planning baseline plus bounded executed units; not a ratified protocol, complete native backlog, blanket future implementation lease or user acceptance.** Parent: [core plan](../PLAN.md). Scope evidence: [README.md](README.md). Native roadmap identity `6ad9d99dec368e17fa2f9166cc2345f782f8499fec1884f0525148a7ce2b5edc` is a reference, not a populated backlog. Coordinator `/root/coordinator_stoq` owns transport work; F1/listener integration is historical completed source work, not the next integration gate.

## Current work and next gates — observed 2026-11-19 at `4913bb92`

- F1/listener source is already integrated; retain the historical bounded loopback controls below. After the kernel-gate transport integration below, the next security gate is genuine authenticated session/context association, channel binding, semantic four-proof evidence and replay denial.
- Network-scoped DNS is committed in `52d037f3`; original-source DNS controls and two integration fixtures passed independently. Historical installer mock packaging (`01017579`) and routing/demand focused controls (`fc8a69ae5cc92b842d84496c0a78f8c08a1d5df0639d027f74acd0666f423d29`) do not establish authenticated private join, real-network E2E, PQ, PoS or hardware validation.
- The broader all-features workspace check is still blocked, including example API drift in two QUIC examples (see the [core plan](../PLAN.md)). Repair examples separately; a compile pass would not establish channel authentication or readiness. Feature → PR → main remains the owner exception, not permission here to merge or release.

## Kernel gate and admission lifecycle — Steps 03–04, observed 2026-12-17 at `15f1dabc` on `pdl/stoq-first-contact`

- Step 03 (`7cfe6679`..`193075cc`): `hypermesh-ebpf/programs/hypermesh_xdp.c` gates IPv6/UDP 9292. A claim (header type 0x05) passes only in conjugate equilibrium with the bound state for its session, commitment, direction and epoch; a claim with no binding is dropped; a packet with no claim spends a bootstrap budget that defaults to 0 and is passed to the local stack only. This validates a binding; it is not authentication. IPv4 is not gated. Evidence: guest, 14 items, `/usr/lib/hypermesh/verification/guest_xdp-03X78EB8`.
- Step 04 (`19043f3c`..`15f1dabc`): `BindingGate` in hypermesh-ebpf admits, replaces and revokes bindings over a kernel-verified attachment, and the kernel checks a CLOCK_MONOTONIC deadline at decision time. Evidence: guest, 10 items as uid 65534 with the unit's CAP_BPF, CAP_NET_ADMIN and CAP_PERFMON, `admission_aya_qual-Q7ymLh7h`; without CAP_PERFMON the program refuses to load (`admission_aya_qual-VXZMxcbq`). Verifier cost is 968,343 of 1,000,000 on kernel 7.3.7; not run under real systemd.
- Unintegrated: nothing in stoq or blockmatrix calls `xdp_binding_gate()` or `BindingGate`, STOQ emits no binding claim and nothing sets the bootstrap budget. A detached program leaves 9292 open until the transport uses the lifecycle.

## Open gates — FAILED on this branch

- FAILED: `tools/demo_gate/stoq_guest/run.sh` (libbpf-loaded gate plus STOQ loopback echo) ended `deadline has elapsed`, `stages=0` (`stoq_guest-hmgWi5ZX`). The 2026-11-20 single-guest echo is not reproduced on this branch.
- FAILED: `tools/demo_gate/stoq_guest/run_aya_qual.sh` in `stoq` mode (Aya-loaded gate plus STOQ) failed at the handshake with the same error; the negative controls and the verified attach pass (`stoq_aya_qual-e2KoFpPT`).
- Both stay open, tracked against transport integration, until STOQ admits bindings through `BindingGate` and the same guest runs pass. The Step 03 and Step 04 guest passes do not close them.

## Next step — Step 05, transport ownership of the kernel gate

- Startup ordering: the listener binds before kernel attach (`transport/manager/constructors.rs`), so traffic can arrive before the gate holds a binding.
- Socket: `IPV6_V6ONLY` is set after bind and a failure only warns (`manager/construction.rs`); on a dual-stack socket IPv4 reaches 9292 outside the gate.
- Kernel ownership: acceleration falls back to the standard transport unless `require_kernel_acceleration` is set, and no shipped caller sets it (`manager/kernel_acceleration.rs`). By code reading, the node's default attach on a privileged host with `hypermesh_xdp.o` installed arms the zero-budget gate and would drop the handshake; not run.
- Shutdown: `StoqTransport::shutdown` closes connections and the endpoint and releases no kernel state (`manager/connections.rs`).
- Acceptance: both FAILED guest runs pass with the transport calling the lifecycle. Guest runs are not integrated or deployed evidence.

## Scope and current gap

Sources: README.md §Transport/Certificate Management/Security. Authenticated session binding and replay controls remain integration gates; F1 is already locally integrated at DMS `7f2d0d0`, as recorded below.

## Next proposed sprint

- **Deliverable/action:** Freeze genuine authenticated QUIC session-to-context binding and replay controls, then implement only under a separate bounded lease; do not reintegrate F1.
- **Proposed exclusive file ownership before code:** `stoq/ bilateral, transport and certificate source and STOQ-owned tests, including stoq/wasm/`. Freeze boundaries before parallel work; cross-owner changes require explicit coordination.
- **Sequencing:** Step 05 above comes first: until the transport admits bindings, the kernel gate drops the handshake this sprint would bind.
- **Dependency/decision gate:** Coordinate TrustChain semantic four-proof validation and BlockMatrix transport; retain the integrated F1/listener source and historical test evidence without upgrading it to authenticated E2E.
- **Future acceptance criteria:** Tests to add: valid proof binds to intended QUIC session; failed sub-proof, replay and wrong-session proof reject access; UTF-8 identity boundary does not panic.

## Phase status and limits

Expected: a project-specific actionable plan and the reproducible behavior above. Actual: initial drafts were under-specific and omitted three important caveats; documentation QA failed. A subsequent final documentation QA found two wording blockers; this correction remains unverified until independent delta QA; this is a documentation failure, not a product failure. The sprint, its proposed tests and product behavior are not claimed complete.

Follow the [parent workflow](../PLAN.md): development components and their tests precede one consolidated QA covering correctness, security/privacy, efficiency, maintainability and compatibility; fix and reverify failures, with user-only acceptance. Measure relevant resource use against an agreed baseline and record expected versus actual evidence. Feature → PR → main; no unapproved push or release.

Native core frontend reachable on 2026-11-18 using explicit project selector and actor; historical client failures below are not current availability. Native first intake is not full 2,551-census coverage, readiness or acceptance. Private discovery requires owner publication; private networks may be offline with their own CA/DNS and public registration is optional. Signed Catalog discovery references do not grant private access; data and ownership remain sovereign. Local device/network index and bootstrap metadata are not a global consensus chain. Protocol scopes assets; participation does not transfer device ownership. IPv6-only remains a requirement, not demonstrated runtime coverage.

## Post-integration status — 2026-11-11

- The signed listener candidate is locally integrated on DMS at `7f2`; earlier F1 Unicode fix remains integrated and is not reopened. This is not a main push or user acceptance.
- `--stoq-bind-address` defaults to `::` and is CLI-only. Explicit loopback skips STOQ and node kernel acceleration before probe/init; `TransportConfig.enable_kernel_acceleration` defaults true for non-loopback. `accept_next` separates peer error from terminal closure; legacy wrapper remains.
- Bounded real bad ALPN, healthy, idle/closed and legacy cases passed. Production anonymous `::1` bind and occupied rejection passed; SIGTERM exited within 0.166 s without `NoIncoming` warning. The prior log flood happened after SIGTERM, not during idle startup.
- `AcceptAll`/no-client-auth is transport configuration, not proof of application admission bypass. Private authenticated E2E, identity/channel binding and replay defense remain unverified; audit those before two-node or readiness claims. Hardware was unavailable.
