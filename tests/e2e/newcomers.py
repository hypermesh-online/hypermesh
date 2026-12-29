#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Many strangers join one public node at once, as after an announcement: all are let in, and find each other's files.

usage: newcomers.py <hypermesh-binary> <workdir> [how many, 120 if not said]

The public node has two cores, as the machine at trust.hypermesh.online, and the newcomers have the others. Each
newcomer is at a home of its own. It is not one of the scenarios of two_node.py because it needs the machine for itself:
unshare -Urn --kill-child sh -c 'ip link set lo up && exec python3 -I "$@"' sh tests/e2e/newcomers.py ...
"""
import os
import pathlib
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))  # -I leaves it out.
from harness import ADDR, Gate, check, results, sha, wait  # noqa: E402


def used(node):
    """Processor seconds and megabytes."""
    proc = pathlib.Path(f"/proc/{node.proc.pid}")
    fields = proc.joinpath("stat").read_text().rsplit(")", 1)[1].split()
    held = next(line for line in proc.joinpath("status").read_text().splitlines() if line.startswith("VmRSS"))
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"), int(held.split()[1]) // 1024


def join(gate, public, count):
    names = [f"home{i}" for i in range(count)]
    for i, name in enumerate(names):
        ADDR[name] = f"fd00:be7a:1:{i + 1:x}::1"
        subprocess.run(["ip", "-6", "addr", "add", f"{ADDR[name]}/128", "dev", "lo", "nodad"], check=True)
    newcomers = [gate.node(name, ["a"]) for name in names]
    began = time.time()
    for node in newcomers:
        node.launch()
        os.sched_setaffinity(node.proc.pid, range(2, os.cpu_count()))
    up = sum(node.ready(60) for node in newcomers)
    wait(lambda: public.peers() >= count, 20)
    alone = sum(node.peers() == 0 for node in newcomers)
    check(f"all of {count} newcomers are let in", up == count and public.peers() == count and not alone,
          f"{up} started, the public node counts {public.peers()}, {alone} have nobody, {time.time() - began:.1f} s")
    return newcomers


def store(node):
    path = node.home / "mine.bin"
    path.write_bytes(os.urandom(36_000))
    reply = node.rpc("store", {"path": str(path)})
    return reply.get("result", {}).get("asset_id"), sha(path), reply.get("error")


def main():
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 120
    gate = Gate(sys.argv[1], sys.argv[2], "public")
    public = gate.node("a", ["none"])
    public.base.append("--reflector")
    if check("the public node starts", public.start()):
        subprocess.run(["taskset", "-a", "-cp", "0,1", str(public.proc.pid)], check=True, capture_output=True)
        newcomers = join(gate, public, count)
        with ThreadPoolExecutor(16) as many:
            stored = list(many.map(store, newcomers))
            check("each stores a file", all(asset for asset, *_ in stored), [error for *_, error in stored if error][:2])
            last, began = newcomers[-1], time.time()
            heard = lambda: sum(last.knows(asset) for asset, *_ in stored if asset)
            check("the last one hears of every file", wait(lambda: heard() == count, 30, 1), f"{heard()} after {time.time() - began:.1f} s")
            sample = stored[:: max(1, count // 10)]
            fetched = list(many.map(lambda one: last.fetches(one[0], one[1], one[0][:8]) if one[0] else (False, "not stored"), sample))
        check(f"and opens {len(sample)} of them", all(ok for ok, _ in fetched), [said for ok, said in fetched if not ok][:2])
        before, began = used(public)[0], time.time()
        time.sleep(5)
        now, held = used(public)
        busy = (now - before) / (time.time() - began)
        check("the public node then rests", busy < 0.5, f"{busy:.0%} of a core, {held} MB, {now:.1f} s of processor time in all")
    gate.finish()
    print(f"{sum(results)}/{len(results)} checks passed")
    sys.exit(not all(results))


main()
