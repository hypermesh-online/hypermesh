#!/usr/bin/env bash
# Boot a disposable KVM guest for production Rust Aya XDP qualification.
set -euo pipefail
umask 077

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(cd -- "$here/../../.." && pwd)
source_c="$root/hypermesh-ebpf/programs/hypermesh_xdp.c"
fixture="$root/stoq/examples/guest_ebpf_qualification.rs"
unit="$root/systemd/blockmatrix.service"
mode=${HYPERMESH_AYA_QUAL_MODE:-stoq} # stoq: STOQ echo; admission: binding lifecycle
case $mode in
    stoq) ;; admission) fixture="$root/hypermesh-ebpf/examples/guest_admission_qualification.rs" ;;
    *) echo "unknown HYPERMESH_AYA_QUAL_MODE: $mode" >&2; exit 2 ;;
esac
binary=${HYPERMESH_STOQ_AYA_BIN:?set HYPERMESH_STOQ_AYA_BIN to the built guest_ebpf_qualification ELF}
out_root=${HYPERMESH_GUEST_OUT_ROOT:-/usr/lib/hypermesh/verification}
if test -n "${HYPERMESH_GUEST_KERNEL:-}"; then
    kernel=$HYPERMESH_GUEST_KERNEL
elif test -f /boot/vmlinuz-linux && test -r /boot/vmlinuz-linux; then
    kernel=/boot/vmlinuz-linux
else
    kernel="/usr/lib/modules/$(uname -r)/vmlinuz"
fi

for tool in clang gcc ldd cpio gzip qemu-system-x86_64 timeout awk sha256sum \
    grep find cp mktemp date sort; do
    command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 2; }
done
for input in "$source_c" "$fixture" "$binary" "$kernel"; do
    test -f "$input" && test -r "$input" || { echo "missing/unreadable input: $input" >&2; exit 2; }
done
test -x "$binary" || { echo "non-executable binary: $binary" >&2; exit 2; }
test -c /dev/kvm && test -r /dev/kvm && test -w /dev/kvm || {
    echo 'KVM unavailable; refusing emulation fallback' >&2; exit 2;
}
test -d "$out_root" && test -w "$out_root" || {
    echo "unwritable SSD output root: $out_root" >&2; exit 2;
}

out=$(mktemp -d "$out_root/${mode}_aya_qual-XXXXXXXX")
rootfs="$out/rootfs"
mkdir -p "$rootfs/proc" "$rootfs/sys" "$rootfs/dev" \
    "$rootfs/target/bpf" "$rootfs/neg_missing" "$rootfs/neg_corrupt/target/bpf"
printf 'started=%s\nsource=%s\nfixture=%s\nbinary=%s\nkernel=%s\n' \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$source_c" "$fixture" "$binary" "$kernel" \
    > "$out/manifest.txt"
printf 'evidence=%s\n' "$out"

includes=(-I/usr/include -I/usr/include/bpf)
if test -d /usr/include/x86_64-linux-gnu; then
    includes+=(-I/usr/include/x86_64-linux-gnu)
fi
clang -O2 -g -target bpf -c "$source_c" -o "$out/hypermesh_xdp.o" \
    "${includes[@]}" -D__TARGET_ARCH_x86 > "$out/clang.stdout" 2> "$out/clang.stderr"
gcc -O2 -Wall -Wextra -Werror "$here/guest_init_aya.c" -lbpf -o "$out/init" \
    > "$out/gcc.stdout" 2> "$out/gcc.stderr"
cp "$out/init" "$rootfs/init"
cp "$out/hypermesh_xdp.o" "$rootfs/target/bpf/hypermesh_xdp.o"
printf 'not-an-elf-object\n' > "$rootfs/neg_corrupt/target/bpf/hypermesh_xdp.o"
if test "$mode" = admission; then
    # The guest child holds exactly the unit's ambient capabilities as an unprivileged user.
    # HYPERMESH_ADMISSION_CAPS overrides them only for negative controls.
    caps=${HYPERMESH_ADMISSION_CAPS:-$(sed -n 's/^AmbientCapabilities=//p' "$unit")}
    mask=0
    for cap in ${caps//,/ }; do
        bit=$(awk -v c="$cap" '$1 == "#define" && $2 == c {print $3}' /usr/include/linux/capability.h)
        [[ $bit =~ ^[0-9]+$ ]] || { echo "unknown capability: $cap" >&2; exit 2; }
        mask=$((mask | 1 << bit))
    done
    test "$mask" -ne 0 || { echo "no capabilities from $unit" >&2; exit 2; }
    printf '%x\n' "$mask" > "$rootfs/admission"
    printf 'capabilities=%s\nmask=%x\n' "$caps" "$mask" >> "$out/manifest.txt"
fi
cp "$binary" "$rootfs/stoq_aya_qual"
ldd "$out/init" > "$out/init.ldd"
ldd "$binary" > "$out/stoq.ldd"
if grep -q 'not found' "$out/init.ldd" "$out/stoq.ldd"; then
    echo "missing guest runtime dependency; see $out" >&2; exit 2
fi
awk '$2=="=>" && $3 ~ "^/" {print $3} $1 ~ "^/" {print $1}' \
    "$out/init.ldd" "$out/stoq.ldd" | sort -u > "$out/libraries.txt"
while IFS= read -r lib; do
    test -f "$lib" || { echo "missing runtime library: $lib" >&2; exit 2; }
    cp -L --parents "$lib" "$rootfs"
done < "$out/libraries.txt"
chmod -R go+rX "$rootfs" # root-owned in the guest, readable by its unprivileged child
(cd "$rootfs" && find . -print0 | cpio --null -o -H newc -R 0:0 2> "$out/cpio.stderr") \
    | gzip -1 > "$out/initramfs.cpio.gz"
sha256sum "$source_c" "$fixture" "$here/guest_init_aya.c" "$here/run_aya_qual.sh" \
    "$root/Cargo.lock" "$root/stoq/Cargo.toml" "$unit" "$binary" \
    "$out/hypermesh_xdp.o" "$out/init" "$out/initramfs.cpio.gz" "$kernel" \
    > "$out/hashes.txt"

printf 'qemu_start=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$out/manifest.txt"
printf '%s\n' 'qemu=KVM q35, 768MiB, 2vCPU, -nic none, no disks/host mounts, 90s timeout' \
    >> "$out/manifest.txt"
set +e
timeout -s TERM -k 3s 90s qemu-system-x86_64 \
    -machine q35,accel=kvm -cpu host -m 768M -smp 2 -nic none \
    -kernel "$kernel" -initrd "$out/initramfs.cpio.gz" \
    -append 'console=ttyS0 rdinit=/init panic=1 quiet' \
    -no-reboot -display none -serial stdio -monitor none \
    < /dev/null > "$out/qemu.stdout" 2> "$out/qemu.stderr"
qemu_exit=$?
set -e
printf 'qemu_exit=%s\nqemu_end=%s\n' \
    "$qemu_exit" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$out/manifest.txt"
sha256sum "$out/qemu.stdout" "$out/qemu.stderr" >> "$out/hashes.txt"
cat "$out/qemu.stdout"
if test "$qemu_exit" -ne 0; then
    echo "QEMU failed: exit $qemu_exit; see $out" >&2; exit "$qemu_exit"
fi
required=(
    'GUEST: mount_bpffs=0'
    'GUEST: pre_query=0 pre_id=0'
    'QUAL_FAIL_CLOSED_NEG:PASS'
    'QUAL_ATTACH:prog_id='
    'GUEST: attached_query=0'
    'STOQ_ROUNDTRIP:ON:'
    'STOQ_ROUNDTRIP:OFF:'
    'QUAL_NEG_CONTROL:PASS'
    'QUAL_DETACH_ISOLATION:PASS'
    'GUEST: detach_verify post_query=0 post_id=0'
    'STOQ_RESULT:PASS'
    'GUEST: result=PASS code=0'
)
test "$mode" = stoq || required=(
    'GUEST: pre_query=0 pre_id=0'
    'GUEST: child_caps uid_ok=1 sets_equal=5/5'
    'GUEST: witness=S write=0 session_entries=0'
    'GUEST: admission_stages=AFSOAD child_pass=1'
    'ADMIT_RESULT:PASS'
    'GUEST: result=PASS code=0'
)
for marker in "${required[@]}"; do
    if ! grep -Fq -- "$marker" "$out/qemu.stdout"; then
        echo "missing required marker '$marker'; see $out" >&2; exit 1
    fi
done
printf 'guest_result=PASS\n' >> "$out/manifest.txt"
