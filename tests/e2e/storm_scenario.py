# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Everybody does everything at once, while nodes are killed, stopped, frozen and cut off, and the line loses packets.
What a node has said is done must be so afterwards. STORM_SEED repeats a run as far as chance allows, STORM_SECONDS
sets its length, STORM_LOSS how many of 256 packets are lost, STORM_DISK the megabytes of d's disk (0: this one)."""
import base64
import hashlib
import json
import os
import random
import re
import signal
import subprocess
import threading
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

from harness import ADDR, PORT, check, wait

SECONDS, LOSS = int(os.environ.get("STORM_SECONDS", "25")), int(os.environ.get("STORM_LOSS", "3"))
HANDS = 24
MOST = 900  # Of one node's files. From some 1,200 on the others list no more (fair_share.rs).
LINE = """table inet storm {
  set cut { type ipv6_addr; }
  chain in { type filter hook input priority 0;
    ip6 saddr @cut drop
    ip6 daddr @cut drop
    meta l4proto udp @th,200,8 < %d drop
  }
}"""
QUESTIONS = ("ping", "status", "asset.list", "dns.list", "share.inbox", "message.inbox", "network.peers", "package.list", "ngauge.capacity",
             "trustchain.status", "caesar.overview", "domain.list")


def nft(rules):
    subprocess.run(["nft", "-f", "-"], input=rules, text=True, check=True, capture_output=True)


class Storm:
    def __init__(self, nodes, seed):
        self.nodes, self.dice, self.end = nodes, random.Random(seed), time.time() + SECONDS
        self.ids = {n.name: n.ok("status")["node_id"] for n in nodes}
        self.kept, self.told, self.opened, self.sent = [], [], [], []  # What nodes have said is done.
        self.small = None  # On a full disk a change of peers lasts only until a restart.
        self.parted = set()  # Who disconnected from whom, and has not said that they are linked again.
        self.wrong, self.late = [], []
        self.did, self.faults, self.refusals = Counter(), Counter(), Counter()
        self.calm = {n.name: 0.0 for n in nodes}  # Since when nothing was done to a node; inf: something is.

    def ask(self, node, method, params=None, file=None):
        """The result, or None. An undisturbed node has to answer in time."""
        began, calm = time.time(), self.calm[node.name]
        try:
            answer = node.rpc(method, params, file)
        except (OSError, ValueError) as error:
            if calm < began and self.calm[node.name] == calm:
                self.late.append((node.name, method, repr(error)[:80]))
            return None
        self.did[method] += 1
        if "error" in answer:
            if re.search(r"(refused|refused the message): .*/", answer["error"]["message"]):
                self.wrong.append((node.name, "was told of another's folders", answer["error"]["message"][:160]))
            if "os error 28" in answer["error"]["message"]:
                self.wrong.append((node.name, "was not told plainly that its disk is full", answer["error"]["message"][:160]))
            why = re.sub(r"[0-9a-f]{12,}|\d+", "#", answer["error"]["message"])
            self.refusals[f"{method}: {why[:160]}"] += 1
        return answer.get("result")

    def fetch(self, node, kept):
        """Whether the node has the asset. Wrong bytes are never right."""
        answer = self.ask(node, "fetch", {"asset_id": kept["asset"]})
        if answer and hashlib.sha256(base64.b64decode(answer["data"])).digest() != kept["sum"]:
            self.wrong.append((node.name, kept["asset"]))
        return bool(answer)

    def store(self, node, dice, number):
        if sum(kept["owner"] is node for kept in self.kept) >= MOST:
            return
        data, public = dice.randbytes(int(10 ** dice.uniform(2, 5.4))), dice.random() < 0.5
        answer = self.ask(node, "store", {"name": f"storm-{number}", "privacy": "public" if public else "private"}, data)
        if answer:
            self.kept.append({"asset": answer["asset_id"], "owner": node, "sum": hashlib.sha256(data).digest(), "public": public})

    def share(self, node, other, dice):
        mine = [k for k in self.kept if k["owner"] is node and not k["public"]]
        if mine and other is not node:
            asset = dice.choice(mine)["asset"]
            if self.ask(node, "share.send", {"asset_id": asset, "recipient": self.ids[other.name]}):
                self.sent.append((node, other, asset))
        for invite in ((self.ask(other, "share.inbox") or {}).get("invites") or [])[-1:]:
            if self.ask(other, "share.accept", {"invite_id": invite["invite_id"]}):
                self.opened.append((other, invite["asset_id"]))

    def write(self, node, other, number):
        said = other is not node and self.ask(node, "message.send", {"recipient": self.ids[other.name], "body": f"storm {number}"})
        if said:
            self.told.append((other, said["message_id"]))

    def quarrel(self, node, other):
        """One sends the other away, and calls it back a moment later."""
        if other is not node is not self.small and self.ask(node, "network.disconnect", {"node_id": self.ids[other.name]}):
            self.parted.add((node, other))
            time.sleep(0.5)
            self.make_up(node, other)

    def make_up(self, node, other):
        back = {"address": f"[{ADDR[other.name]}]:{PORT}", "node_id": self.ids[other.name]}
        if self.ask(node, "network.connect", back):
            self.parted.discard((node, other))
        return (node, other) not in self.parted

    def hand(self, number):
        dice = random.Random(self.dice.random())
        while time.time() < self.end:
            node, other = dice.choice(self.nodes), dice.choice(self.nodes)
            what = dice.random()
            if what < 0.4:
                self.store(node, dice, number)
            elif what < 0.6 and self.kept:
                self.fetch(node, dice.choice(self.kept))
            elif what < 0.7:
                self.share(node, other, dice)
            elif what < 0.85:
                self.write(node, other, number)
            elif what < 0.853:
                self.quarrel(node, other)
            else:
                self.ask(node, dice.choice(QUESTIONS))

    def fault(self, node):
        """One thing happens to a node, which is then well again."""
        kind, secs = self.dice.choice(("kill", "stop", "freeze", "cut")), self.dice.uniform(0.2, 6)
        self.calm[node.name] = float("inf")
        self.faults[kind] += 1
        if kind == "freeze":
            node.proc.send_signal(signal.SIGSTOP)
            time.sleep(secs)
            node.proc.send_signal(signal.SIGCONT)
        elif kind == "cut":
            nft(f"add element inet storm cut {{ {ADDR[node.name]} }}")
            time.sleep(secs)
            nft(f"delete element inet storm cut {{ {ADDR[node.name]} }}")
        else:
            if kind == "stop" and not node.stop():
                self.wrong.append((node.name, "does not stop"))
            elif kind == "kill":
                node.kill()
            time.sleep(secs / 3)
            if not node.start(60):
                self.wrong.append((node.name, f"does not start again after {kind}"))
        self.calm[node.name] = time.time()

    def weather(self, nodes):
        while time.time() < self.end:
            time.sleep(self.dice.uniform(0.3, 2))
            self.fault(self.dice.choice(nodes))

    def tell_refusals(self):
        for why, times in self.refusals.most_common():
            print(f"       {times:5} x {why}")
        self.refusals.clear()

    def rage(self):
        half = len(self.nodes) // 2
        weather = [threading.Thread(target=self.weather, args=(some,)) for some in (self.nodes[:half], self.nodes[half:])]
        for thread in weather:
            thread.start()
        with ThreadPoolExecutor(HANDS) as pool:
            list(pool.map(self.hand, range(HANDS)))
        for thread in weather:
            thread.join()


def afterwards(storm, dice, small):
    """The sky is clear: nothing may be missing, and no node may be stuck. `small` cannot note what others store."""
    nodes = storm.nodes
    silent = [(n.name, method) for n in nodes for method in QUESTIONS if storm.ask(n, method) is None]
    check("every node answers every question", not silent, silent)
    # In turns: two that sent each other away get back together only if both ask.
    wait(lambda: all([storm.make_up(n, other) for n, other in list(storm.parted)]), 60, 1)
    check("whoever sent another away gets it back", not storm.parted, [(n.name, other.name) for n, other in storm.parted])
    linked = wait(lambda: all(n.peers() == len(nodes) - 1 for n in nodes), 60)
    check("all are linked again", linked, [n.peers() for n in nodes])
    missing = [(k["owner"].name, k["asset"]) for k in storm.kept if not storm.fetch(k["owner"], k)]
    check("every owner has all that it was told is stored", storm.kept and not missing, f"{len(missing)} of {len(storm.kept)} missing {missing[:3]}")
    public = [k for k in storm.kept if k["public"]]
    some = [(dice.choice([n for n in nodes if n not in (k["owner"], small)]), k) for k in dice.sample(public, min(40, len(public)))]
    lost = [(n.name, k["owner"].name, k["asset"]) for n, k in some if not wait(lambda: storm.fetch(n, k), 30, 1)]
    check("the others can fetch what is public", some and not lost, f"{len(lost)} of {len(some)} missing {lost[:3]}")
    boxes = {n.name: {m["message_id"] for m in n.ok("message.inbox", {"limit": 100_000}).get("messages", [])} for n in nodes}
    gone = [(n.name, message) for n, message in storm.told if message not in boxes[n.name]]
    check("every message that was delivered is there", not gone, f"{len(gone)} of {len(storm.told)} missing {gone[:2]}")
    by_id = {k["asset"]: k for k in storm.kept}
    shut = [(n.name, asset) for n, asset in storm.opened if asset in by_id and not wait(lambda: storm.fetch(n, by_id[asset]), 15, 1)]
    check("what was shared and accepted opens", not shut, f"{len(shut)} of {len(storm.opened)} do not {shut[:2]}")
    shared = {(n.name, asset) for n, asset in storm.opened}

    def on_the_way():
        invited = {(n.name, it["asset_id"]) for n in nodes for it in n.ok("share.inbox", {"limit": 100_000}).get("invites") or []}
        links = {(n.name, peer["node_id"]) for n in nodes for peer in n.ok("network.peers").get("peers") or []}
        return [(n.name, asset) for sender, n, asset in storm.sent if n is not small and (sender.name, storm.ids[n.name]) in links
                and (n.name, asset) not in invited | shared]
    check("and what was sent to a node that was away has arrived", storm.sent and wait(lambda: not on_the_way(), 90, 2),
          f"{len(on_the_way())} of {len(storm.sent)} have not {on_the_way()[:2]}")
    others = [(n, k) for k in storm.kept if not k["public"] for n in nodes if n is not k["owner"] and (n.name, k["asset"]) not in shared]
    lists = {n.name: json.dumps(n.ok("asset.list")) for n in nodes}
    leaked = [(n.name, k["asset"]) for n, k in others if k["asset"] in lists[n.name]]
    leaked += [(n.name, k["asset"]) for n, k in others[-180:] if storm.fetch(n, k)]
    check("and nobody else knows of anything private, or opens it", others and not leaked, leaked[:3])


def storm(gate):
    seed = int(os.environ.get("STORM_SEED") or random.randrange(1 << 32))
    a, b, c, d = nodes = [gate.node("a", ["b", "c", "d"]), gate.node("b", ["a", "c"]), gate.node("c", ["a", "d"]), gate.node("d", ["a", "b"])]
    disk = int(os.environ.get("STORM_DISK", "12" if gate.mode == "public" else "0"))
    if disk:
        subprocess.run(["mount", "-t", "tmpfs", "-o", f"size={disk}m", "small", str(d.home)], check=True)
    if not check("four nodes start and find each other", all([n.start(30) for n in nodes])
                 and wait(lambda: all(n.peers() == 3 for n in nodes), 30), f"STORM_SEED={seed}"):
        return
    nft(LINE % LOSS)
    raging = Storm(nodes, seed)
    raging.small = d if disk else None
    raging.rage()
    nft("delete table inet storm")
    check("nobody got wrong bytes, and every node stops and starts", not raging.wrong, (f"STORM_SEED={seed}", raging.wrong[:4]))
    check("a node that nothing was done to answers in time", not raging.late, (f"STORM_SEED={seed}", len(raging.late), raging.late[:4]))
    print(f"       {dict(raging.faults)} {dict(raging.did)}", flush=True)
    raging.tell_refusals()
    afterwards(raging, random.Random(seed), d if disk else None)
    raging.tell_refusals()
