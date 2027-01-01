# Guest-only HyperMesh XDP kernel diagnostic

`./tools/demo_gate/guest_xdp/run.sh` compiles the **tracked**
`hypermesh-ebpf/programs/hypermesh_xdp.c` with its `build.rs` BPF flags and
boots a disposable Linux guest. The guest uses direct libbpf to load the exact
object, attach generic XDP to guest loopback, drive its binding gate
(`hm_binding.h`) with **real UDP packets**, detach, and confirm that the kernel
reports no attachment.
This is not STOQ protocol traffic or the production Aya loader.

Requirements: Linux KVM (`/dev/kvm`), packaged kernel (default
`/boot/vmlinuz-linux`), clang BPF target, GCC, libbpf headers/runtime, QEMU,
`ldd`, `cpio`, gzip, timeout, and a writable SSD output root (default
`/usr/lib/hypermesh/verification`). Set `HYPERMESH_GUEST_KERNEL` or
`HYPERMESH_GUEST_OUT_ROOT` to override. No installation or download occurs.
The script refuses KVM failure rather than silently falling back to emulation.

Isolation: 512 MiB, one vCPU, 90-second direct QEMU timeout, `-nic none`, no
disks or host mounts. Guest root is a minimal initramfs with only this runner,
the project BPF object, and host-distro runtime libraries. All artifacts and
raw logs stay in a mode-0700 SSD directory printed as `evidence=...`; nothing
is written to the host kernel or tracked source tree by the run.

Pass requires each `GUEST: item=<name> pass=1` line listed in `run.sh`: 37
authority-pinned vectors and 24 scenario packets on 9292 (three behind a
destination-options header or fragmented, with lo MTU 1280) delivered or dropped
as expected, each moving exactly its gate counter; a raw fragment pair whose
first fragment ends inside its extension chain, to 9292 and to 9293, never
delivered and moving no counter; 9293 (plain, destination options, fragmented)
and IPv4 controls; `post_id=0`.
Each also moves `hm_bootstrap.spent` only on admission and `packets_redirected` only for equilibrium: a claim with no binding drops as CONTEXT, and a bootstrap admission reaches only the local stack despite an active matrix route, an AF_XDP socket in `xsk_map` and a REDIRECT rule.
Exit is nonzero on any setup, QEMU, guest or item failure. A pass establishes this narrow guest
kernel prerequisite only; it does **not** establish production STOQ/eBPF usage,
PoS/Catalog authorization, transfer-linked counters, two-node functionality,
or asset durability.
