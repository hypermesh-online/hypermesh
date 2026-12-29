#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Throwaway virtual machines for two_host.py: each its own kernel, network card and root user.

Needs qemu, /dev/kvm, gcc, mkfs.ext4 and an installed kernel; no root, nothing downloaded.
A VM sees this machine's /usr and one seed folder, both read-only. The VMs share a network that ends
at this machine's loopback; the only other way in is SSH on a loopback port, with a key made for the run.
"""
import os
import pathlib
import socket
import subprocess
import time

HERE = pathlib.Path(__file__).resolve().parent
MODULES = ("failover", "net_failover", "virtio_net", "netfs", "9pnet", "9pnet_virtio", "9p")


def kernel():
    """The running kernel, or another that is installed: an upgrade takes the running one's modules away."""
    installed = sorted(path.parent for path in pathlib.Path("/usr/lib/modules").glob("*/vmlinuz"))
    return next((path for path in installed if path.name == os.uname().release), installed[0])


def free_port(kind=socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET, kind) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Vms:
    def __init__(self, count, work, memory=2048):
        self.work, self.running = pathlib.Path(work), []
        self.work.mkdir(parents=True)
        self.kernel = kernel()
        self._seed()
        self._initramfs()
        self.wire = free_port(socket.SOCK_DGRAM)
        for number in range(1, count + 1):
            self.running.append(self._boot(number, memory))

    def _seed(self):
        seed = self.work / "seed"
        (seed / "etc/ssl").mkdir(parents=True)
        for name in ("key", "seed/host_key"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "gate", "-f", str(self.work / name)], check=True)
        (seed / "authorized_keys").write_bytes((self.work / "key.pub").read_bytes())
        (seed / "guest.sh").write_bytes((HERE / "guest.sh").read_bytes())
        (seed / "etc/ssl/openssl.cnf").write_bytes(pathlib.Path("/etc/ssl/openssl.cnf").read_bytes())

    def _initramfs(self):
        root = self.work / "initramfs"
        root.mkdir()
        subprocess.run(["gcc", "-static", "-O1", "-Wall", "-o", str(root / "init"), str(HERE / "vm_init.c")], check=True)
        for name in MODULES:
            packed = next((self.kernel / "kernel").rglob(f"{name}.ko*"))
            subprocess.run(["zstd", "-dqf", str(packed), "-o", str(root / f"{name}.ko")], check=True)
        (root / "modules").write_text("".join(f"/{name}.ko\n" for name in MODULES))
        subprocess.run("find . -print0 | cpio --null -o -H newc --quiet > ../initramfs.cpio", shell=True, cwd=root, check=True)

    def _boot(self, number, memory):
        port, disk = free_port(), self.work / f"disk-{number}.img"
        with open(disk, "wb") as image:
            image.truncate(8 << 30)  # Sparse: it takes the room of what is written to it.
        subprocess.run(["mkfs.ext4", "-q", "-E", "lazy_itable_init=1,discard", str(disk)], check=True)
        share = "local,security_model=none,readonly=on,multidevs=remap,mount_tag={0},path={1}"
        command = [
            "qemu-system-x86_64", "-accel", "kvm", "-cpu", "host", "-smp", "2", "-m", str(memory), "-nodefaults", "-no-user-config",
            "-display", "none", "-no-reboot", "-serial", f"file:{self.work}/console-{number}.log",
            "-smbios", f"type=1,serial=gate-{number},uuid=be7a0000-0000-4000-8000-{number:012d}",
            "-kernel", str(self.kernel / "vmlinuz"), "-initrd", str(self.work / "initramfs.cpio"),
            "-append", f"console=ttyS0 quiet panic=-1 gate.number={number}",
            "-virtfs", share.format("usr", "/usr"), "-virtfs", share.format("seed", self.work / "seed"),
            "-drive", f"file={disk},format=raw,if=virtio,discard=unmap,cache=writeback",
            "-netdev", f"socket,id=wire,mcast=239.190.122.1:{self.wire},localaddr=127.0.0.1",
            "-device", f"virtio-net-pci,netdev=wire,mac=52:54:00:be:7a:{number:02x}",
            "-netdev", f"user,id=ssh,restrict=on,ipv6=off,hostfwd=tcp:127.0.0.1:{port}-:22",
            "-device", f"virtio-net-pci,netdev=ssh,mac=52:54:00:55:55:{number:02x}"]
        vm = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=open(self.work / f"qemu-{number}.log", "wb"), stderr=subprocess.STDOUT)
        vm.address, vm.target = f"fd00:be7a::{number:x}", "root@127.0.0.1"
        vm.options = ["-F", "none", "-p", str(port), "-i", str(self.work / "key"), "-o", "UserKnownHostsFile=/dev/null", "-o",
                      "StrictHostKeyChecking=no", "-o", "LogLevel=ERROR"]
        return vm

    def ready(self, secs=30):
        end = time.time() + secs
        for vm in self.running:
            probe = ["ssh", *vm.options, "-o", "BatchMode=yes", "-o", "ConnectTimeout=2", vm.target, "true"]
            while subprocess.run(probe, stdin=subprocess.DEVNULL, capture_output=True).returncode:
                if time.time() > end or vm.poll() is not None:
                    return False
                time.sleep(0.3)
        return True

    def stop(self):
        for vm in self.running:
            vm.terminate()
        for vm in self.running:
            vm.wait()
