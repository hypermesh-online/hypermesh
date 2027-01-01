#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Three nodes in three VMs, used without a break: does anything get lost, stuck or ever larger?

usage: long_run.py <hypermesh-binary> <workdir> [--hours 24.5] [--round 300] [--fault 3600]

Every round one node stores an asset and shares it with the next, which fetches it. After every --fault
seconds one stores 16 at the same moment, and b or c is stopped or killed and started again; a is never touched, so its memory, open files and
threads show leaks. The default length passes the 45 minutes after which links are renewed and the
24 hours after which a lent key expires. Samples: <workdir>/samples.jsonl. The end fetches every asset.
"""
import argparse
import json
import pathlib
import random
import sys
import time
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import harness  # noqa: E402
from harness import check, wait  # noqa: E402
from hosts import Over  # noqa: E402
from vms import Vms  # noqa: E402


class LongRun:
    def __init__(self, gate, args):
        self.gate, self.args, self.assets, self.faults, self.rounds = gate, args, [], 0, 0
        self.private = set()
        self.nodes = [gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a", "b"])]
        self.samples = open(args.work / "samples.jsonl", "w")
        self.first = {}

    def linked(self):
        return all(node.peers() == 2 for node in self.nodes)

    def sample(self):
        for node in self.nodes:
            script = (f"p=/proc/$(cat {node.proc.pidfile}); awk '/VmRSS|Threads/ {{print $2}}' $p/status; ls $p/fd | wc -l; "
                      f"du -sk {node.home}/data | cut -f1")
            numbers = [int(word) for word in node.host.sh(script).stdout.split()]
            row = {"hour": round((time.time() - harness.T0) / 3600, 3), "node": node.name, "peers": node.peers(),
                   **dict(zip(("rss_kb", "threads", "files", "disk_kb"), numbers)), "log_kb": node.log.stat().st_size // 1024,
                   "assets": len(self.assets)}
            self.samples.write(json.dumps(row) + "\n")
            self.samples.flush()
            if node.name == "a" and row["hour"] * 3600 > min(3600, self.args.hours * 900):
                self.first.setdefault("a", row)
                self.last = row

    def round(self):
        owner, other = self.nodes[self.rounds % 3], self.nodes[(self.rounds + 1) % 3]
        self.rounds += 1
        asset, want = self.gate.store(owner, random.randrange(20_000, 400_000))
        self.assets.append((owner, other, asset, want))
        self.private.add(asset)
        said = owner.cli("share", "send", asset, "--with", other.ok("status")["node_id"])
        invite = wait(lambda: [i for i in other.ok("share.inbox")["invites"] if i["asset_id"] == asset], 10)
        if check(f"{other.name} is invited to it", invite, said.strip().splitlines()[-1:]):
            other.rpc("share.accept", {"invite_id": invite[0]["invite_id"]})
            check(f"{other.name} fetches it", *other.fetches(asset, want, "round"))
        owner, other, asset, want = random.choice(self.assets)
        check(f"{other.name} still opens an older one of {owner.name}'s", *other.fetches(asset, want, "older"))
        self.sample()

    def many(self):
        """16 programs store at the same moment."""
        owner, other = self.nodes[self.faults % 3], self.nodes[(self.faults + 1) % 3]

        def store(number):
            path = owner.home / f"many-{self.faults}-{number}"
            path.write_text(f"{owner.name}, {self.faults}, {number}")
            return owner, other, owner.put(path, privacy="public").get("result", {}).get("asset_id"), harness.sha(path)

        with ThreadPoolExecutor(16) as pool:
            stored = [row for row in pool.map(store, range(16)) if row[2]]
        self.assets += stored
        check(f"{owner.name} stores 16 assets at once", len(stored) == 16, len(stored))

    def fault(self):
        node, kill = self.nodes[1 + self.faults % 2], self.faults % 4 >= 2
        self.faults += 1
        node.kill() if kill else check(f"{node.name} stops", node.stop())
        check(f"{node.name} starts again after it was {'killed' if kill else 'stopped'}", node.start(30))
        check("all three are linked within 60 s", wait(self.linked, 60, 1), [n.peers() for n in self.nodes])

    def run(self):
        check("the three nodes start", all(node.start(30) for node in self.nodes))
        check("and are linked", wait(self.linked, 30))
        end, next_fault = harness.T0 + self.args.hours * 3600, harness.T0 + self.args.fault
        while time.time() < end:
            began = time.time()
            self.round()
            if time.time() > next_fault:
                self.many()
                self.fault()
                next_fault += self.args.fault
            time.sleep(max(0, min(self.args.round - (time.time() - began), end - time.time())))
        self.finish()

    def finish(self):
        check("all three are linked at the end", wait(self.linked, 60, 1), [n.peers() for n in self.nodes])
        lost = [asset for owner, _, asset, want in self.assets if not owner.fetches(asset, want, "end")[0]]
        check(f"every owner still has its assets, {len(self.assets)} in all", not lost, lost[:3])
        shut = [asset for _, other, asset, want in self.assets if not other.fetches(asset, want, "end")[0]]
        check("whoever they were shared with still opens them", not shut, shut[:3])
        wrong = {n.name: sum(n.knows(asset) != (asset not in self.private or n in (owner, other)) for owner, other, asset, _ in self.assets)
                 for n in self.nodes}
        check("every node knows what is public or shared with it, and of nothing else", not any(wrong.values()), wrong)
        for what, factor in (("rss_kb", 2), ("files", 1.5), ("threads", 1.5)):
            check(f"a's {what} did not grow {factor}-fold", self.last[what] < factor * self.first["a"][what],
                  f"{self.first['a'][what]} -> {self.last[what]}")
        pace = [row["log_kb"] / row["hour"] for row in (self.first["a"], self.last)]
        check("a's log did not grow twice as fast as at first", pace[1] < 2 * pace[0], "%d -> %d KB per hour" % tuple(pace))


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("binary", type=pathlib.Path)
    parser.add_argument("work", type=pathlib.Path)
    parser.add_argument("--hours", type=float, default=24.5)
    parser.add_argument("--round", type=float, default=300)
    parser.add_argument("--fault", type=float, default=3600)
    args = parser.parse_args()
    harness.throwaway(args.work)
    vms = Vms(3, args.work / "vms")
    try:
        if not vms.ready():
            sys.exit(f"the VMs do not start; see {vms.work}")
        hosts = {}
        for name, vm in zip("abc", vms.running):
            harness.ADDR[name] = vm.address
            hosts[name] = Over(vm.target, args.binary.resolve().parent, "/var/tmp/hypermesh-gate", args.work / f"host-{name}", vm.options)
        harness.T0 = time.time()
        gate = harness.Gate(args.binary, args.work / "nodes", "private", hosts)
        try:
            LongRun(gate, args).run()
        except Exception as error:
            check("the run gets to its end", False, repr(error))
        finally:
            gate.finish()
    finally:
        vms.stop()
    print(f"{sum(harness.results)}/{len(harness.results)} checks passed in {(time.time() - harness.T0) / 3600:.1f} h")
    return 0 if all(harness.results) else 1


if __name__ == "__main__":
    sys.exit(main())
