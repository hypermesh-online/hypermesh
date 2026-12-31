# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Somebody far away comes by, stores something and leaves at once. Whoever comes next still gets it."""
import re
import socket
import threading
import time

from harness import ADDR, PORT, check, sha, wait
from lend_scenario import store

EARLIER = 60


class FarAway(threading.Thread):
    """Makes the node at `there` as far away as another continent: every packet takes `one_way` seconds."""

    def __init__(self, there, port):
        super().__init__(daemon=True)
        self.there, self.ways, self.one_way = (there, PORT), {}, 0.1
        self.here = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
        self.here.bind(("::1", port))
        self.start()

    def later(self, sock, packet, to):
        threading.Timer(self.one_way, sock.sendto, (packet, to)).start()

    def back(self, sock, caller):
        while True:
            self.later(self.here, sock.recv(65536), caller)

    def run(self):
        while True:
            packet, caller = self.here.recvfrom(65536)
            if caller not in self.ways:
                self.ways[caller] = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
                self.ways[caller].bind(("::", 0))
                threading.Thread(target=self.back, args=(self.ways[caller], caller), daemon=True).start()
            self.later(self.ways[caller], packet, self.there)


def shown_since(node, start):
    text = node.log.read_text(errors="replace")[start:]
    return sum(int(n) for n in re.findall(r"took (\d+) asset chains", text))


def leaving(gate):
    c = gate.node("c", ["none"])
    c.base.append("--reflector")  # as the public node runs
    a = gate.node("a", ["c"])
    if not check("a and the public node start", c.start() and a.start()):
        return
    check("a is linked to it", wait(lambda: a.peers() == 1, 10))
    earlier = [store(a, 100 + i) for i in range(EARLIER)]
    check(f"a stores {EARLIER} files, and each is known there when `store` returns",
          all(it.get("known_by") == 1 and not it.get("warning") for it in earlier), earlier[-1])
    before = a.log.stat().st_size
    check("a restarts", a.stop() and a.start() and wait(lambda: a.peers() == 1, 10))
    time.sleep(4)  # Two rounds.
    check("and shows it none of them again", shown_since(a, before) == 0, shown_since(a, before))
    check("a leaves", a.stop())

    way = FarAway(ADDR["c"], 9400)
    near, far = f"[{ADDR['c']}]:{PORT}", "[::1]:9400"
    a.base[a.base.index(near)] = far
    check("a comes back, now from far away", a.start() and wait(lambda: a.peers() == 1, 15, 0.05))
    last = store(a, 20_000)
    check("it stores one more, which is known there when `store` returns", last.get("known_by") == 1, last)
    check("and leaves at once", a.stop())

    # Far enough for a round trip for each to take longer than everything else on a busy machine.
    way.one_way = 0.3
    b = gate.node("b", [far])
    check("b, who was never there, comes from further away", b.start() and wait(lambda: b.peers() == 1, 15, 0.05))
    linked = time.time()
    every = {it["asset_id"] for it in [*earlier, last]}
    each = len(every) * 2 * way.one_way
    check("b knows of all files in much less than a round trip for each",
          wait(lambda: every <= b.received(), 0.6 * each),
          f"{len(every & b.received())} of {len(every)} in {time.time() - linked:.1f} s")
    check("and has the one that was stored last", *b.fetches(last["asset_id"], sha(a.home / "file-20000.bin"), "last"))

    check("the public node stops", c.stop() and wait(lambda: b.peers() == 0, 30))
    alone = store(b, 30_000)
    check("whoever stores something alone is told that nobody knows of it", alone.get("known_by") == 0
          and "no other node knows of it yet" in (alone.get("warning") or ""), alone)
