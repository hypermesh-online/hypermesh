#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""The gate's scenarios with every node on a machine of its own.

usage: two_host.py <hypermesh-binary> <workdir> [--mode private|public] [--only a,b] [--filter-file F]
                   [--identity F] [--enter COMMAND] [host ...]

Without hosts, three throwaway VMs are booted here (vms.py). A host is <ssh target>=<its IPv6 address>,
given for nodes a, b and c in that order; two are enough for the scenarios that need no third node. The
target `here` is this machine. The folder /var/tmp/hypermesh-gate on each other one is emptied. The gateway program is taken from beside the binary.
UDP port 9292 and, for `gateway`, 8443 must be open between the hosts; a node that only dials (b, c) may
sit behind a router that lets nothing in.

--identity is the SSH key. --enter is a command on the hosts that runs the programs, for example
"sudo -n nsenter --net=/run/netns/gate setpriv --reuid=me --regid=me --init-groups" where a node already runs.

--filter-file puts hypermesh_xdp.o where a node looks for it and adds the scenario `packet_filter`, which
needs root on the hosts: the filter stays off unless asked for, and shuts other nodes out when it is on.
"""
import argparse
import pathlib
import shutil
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import harness  # noqa: E402
from hosts import Over  # noqa: E402
from two_node import SCENARIOS  # noqa: E402
from vms import Vms  # noqa: E402

NEEDS_THREE = ("keys", "sync", "absent", "crash", "peers")
ORDER = ("startup", "transport", "share", "restart", "types", "write", "gateway", *NEEDS_THREE)
FOLDER = "/var/tmp/hypermesh-gate"


def packet_filter(gate):
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])
    attached = lambda: b"xdp" in a.host.sh("ip -o link").stdout
    linked = lambda: a.peers() >= 1 and b.peers() >= 1
    harness.check("nodes a and b start", a.start() and b.start())
    harness.check("b is connected to a", harness.wait(linked, 8))
    harness.check("a's network card has no packet filter, though the file is there", not attached())
    without = a.base
    a.base = [*without, "--kernel-filter"]
    harness.check("a restarts with --kernel-filter", a.stop() and a.start())
    harness.check("now it has one", attached(), a.host.sh("ip -o link").stdout.decode()[-300:])
    harness.check("which keeps b out", not harness.wait(linked, 10), f"a={a.peers()} b={b.peers()}")
    a.base = without
    harness.check("a restarts without it", a.stop() and a.start() and not attached())
    harness.check("b is back", harness.wait(linked, 20), f"a={a.peers()} b={b.peers()}")


def run(name, args, hosts, mode):
    harness.results.clear()
    harness.T0 = time.time()
    print(f"--- {mode} {name}", flush=True)
    gate = harness.Gate(args.binary, args.work / f"{mode}-{name}", mode, hosts)
    try:
        {**SCENARIOS, "packet_filter": packet_filter}[name](gate)
    except Exception as error:  # One scenario that breaks off must not hide the ones after it.
        harness.check(f"{name} runs to its end", False, repr(error))
    finally:
        gate.finish()
        for host in filter(None, hosts.values()):
            host.close()
    passed, total = sum(harness.results), len(harness.results)
    print(f"{passed}/{total} checks passed: {mode} {name}, {time.time() - harness.T0:.0f}s", flush=True)
    return passed == total


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("binary", type=pathlib.Path)
    parser.add_argument("work", type=pathlib.Path)
    parser.add_argument("--mode", choices=("private", "public"))
    parser.add_argument("--only", type=lambda text: text.split(","))
    parser.add_argument("--filter-file", type=pathlib.Path)
    parser.add_argument("--identity", type=pathlib.Path)
    parser.add_argument("--enter", default="")
    parser.add_argument("host", nargs="*")
    args = parser.parse_args()
    if not str(args.work.resolve()).startswith("/usr/lib/persist/"):
        sys.exit("workdir must be a throwaway folder under /usr/lib/persist/")
    shutil.rmtree(args.work, ignore_errors=True)
    args.work.mkdir(parents=True)
    vms = None
    try:
        if args.host:
            options = ("-i", str(args.identity)) if args.identity else ()
            targets = [(*host.rsplit("=", 1), options) for host in args.host]
        else:
            vms = Vms(3, args.work / "vms")
            if not vms.ready():
                sys.exit(f"the VMs do not start; see {vms.work}")
            targets = [(vm.target, vm.address, vm.options) for vm in vms.running]
        hosts = {}
        for name, (target, address, options) in zip("abc", targets):
            harness.ADDR[name] = address
            if target == "here":
                hosts[name] = None
                continue
            hosts[name] = Over(target, args.binary.resolve().parent, FOLDER, args.work / f"host-{name}", options, args.enter)
            if args.filter_file:
                # The node looks for it below the folder it is started in, which over SSH is the home folder.
                hosts[name].sh("mkdir -p target/bpf && cat > target/bpf/hypermesh_xdp.o", input=args.filter_file.read_bytes())
        names = args.only or [*ORDER, *(["packet_filter"] if args.filter_file else [])]
        names = [n for n in names if len(hosts) > 2 or n not in NEEDS_THREE]
        modes = [args.mode] if args.mode else ["private", "public"]
        failed = [f"{mode} {name}" for mode in modes for name in names if not run(name, args, hosts, mode)]
    finally:
        if vms:
            vms.stop()
    print(f"{len(modes) * len(names) - len(failed)} of {len(modes) * len(names)} scenarios passed", *failed, sep="\n  FAILED ")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
