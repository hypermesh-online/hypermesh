#!/usr/bin/env bash
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
# Inside a gate VM: addresses, then an SSH server for the one key in /seed.
set -eu
number=$(sed -n 's/.*gate\.number=\([0-9]*\).*/\1/p' /proc/cmdline)
mkdir -p /dev/pts /dev/shm /sys/fs/bpf /var/tmp
mount -t ext4 /dev/vda /var/tmp
mount -t devpts devpts /dev/pts
mount -t tmpfs tmpfs /dev/shm
mount -t bpf bpf /sys/fs/bpf
printf 'root:*:0:0::/root:/usr/bin/bash\nsshd:*:22:22::/:/usr/bin/nologin\nnobody:*:65534:65534::/:/usr/bin/nologin\n' >/etc/passwd
printf 'root:x:0:\nsshd:x:22:\nnobody:x:65534:\n' >/etc/group
printf '%032x\n' "$((0xbe7a0000 + number))" >/etc/machine-id
cp -r /seed/etc/. /etc/
hostname "gate-$number"
ip link set lo up
for link in /sys/class/net/*; do
  link=${link##*/}
  case $(cat "/sys/class/net/$link/address") in
    52:54:00:be:7a:*) ip link set "$link" name eth0 up; ip -6 addr add "fd00:be7a::$number/64" dev eth0 nodad;;
    52:54:00:55:55:*) ip link set "$link" name ssh0 up; ip addr add 10.0.2.15/24 dev ssh0;;
  esac
done
install -m 600 /seed/host_key /run/host_key
exec /usr/bin/sshd -D -e -h /run/host_key -o UsePAM=no -o StrictModes=no -o PasswordAuthentication=no \
  -o PermitRootLogin=prohibit-password -o AuthorizedKeysFile=/seed/authorized_keys -f /dev/null
