#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Scenarios of two_node.py about strangers and hostile peers, and about what a node keeps to itself."""
import json
import socket
import subprocess
import threading
import time

from harness import ADDR, ALPN, PORT, check, wait
from lend_scenario import resident
from load_scenario import loads


def one_way(target):
    """The port of a relay that passes on what a caller sends and swallows every answer."""
    near, far = (socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) for _ in range(2))
    near.bind(("::1", 0))

    def pass_on():
        while True:
            far.sendto(near.recv(65535), target)
    threading.Thread(target=pass_on, daemon=True).start()
    return near.getsockname()[1]


def silent(gate):
    """Callers that never finish what they began must not keep a node from its peers."""
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])

    def seconds_to_link():
        began = time.time()
        return time.time() - began if b.start() and wait(lambda: a.peers() >= 1 and b.peers() >= 1, 20) else None

    # How long a node takes to start is the machine's business, so b does it once without the callers.
    alone = seconds_to_link() if a.start() else None
    if not check("node a starts, and b reaches it", alone is not None and b.stop(), alone):
        return
    there = (ADDR["a"], PORT)
    calls = [("::1", one_way(there)) for _ in range(40)] + [there] * 10
    callers = [subprocess.Popen(["openssl", "s_client", "-quic", "-alpn", ALPN, "-groups", "X25519MLKEM768", "-connect", f"[{host}]:{port}"],
                                stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for host, port in calls]
    try:
        time.sleep(1)
        crowded = seconds_to_link()
        check("50 silent callers keep b from a for less than 5 s", crowded is not None and crowded < alone + 5, f"{alone:.1f} s without them, {crowded} s with them")
        cut = lambda: a.log.read_text(errors="replace").count("did not prove who it is in time")
        check("a cuts off the 10 that connected and never said who they are", wait(lambda: cut() == 10, 15), cut())
        check("b is still linked", a.peers() >= 1 and b.peers() >= 1)
    finally:
        for caller in callers:
            caller.kill()


def hostile(gate):
    """A peer that proves who it is and then sends nonsense must not bring a node down."""
    a, b, up = gate.pair()
    if not up:
        return
    program = [str(gate.binary.parent / "examples" / "hostile_peer"), f"[{ADDR['a']}]:{PORT}", "beta-gate", gate.mode]
    run = subprocess.run(program, env={**a.env, "HOME": str(gate.work)}, capture_output=True, text=True, timeout=200)
    check("the hostile peer is let in, and all of its messages are read", run.returncode == 0, (run.stdout + run.stderr).strip()[-200:])
    where = [line for line in a.log.read_text(errors="replace").splitlines() if "panicked at" in line]
    if not check("a has not failed on any of them", a.proc.poll() is None and not where, sorted(set(where))[:4]):
        return
    asset, want = gate.store(a, 36_000)
    check("a still serves b", a.peers() >= 1 and a.fetches(asset, want, "after")[0])


def greedy(gate):
    """What one peer can make a node keep has an end, and leaves room for what others bring."""
    a, b, up = gate.pair()
    if not up:
        return
    before = resident(a)
    program = [str(gate.binary.parent / "examples" / "hostile_peer"), f"[{ADDR['a']}]:{PORT}", "beta-gate", gate.mode, "greedy"]
    run = subprocess.run(program, env={**a.env, "HOME": str(gate.work)}, capture_output=True, text=True, timeout=200)
    said = [line[:200] for line in run.stdout.splitlines()]
    if not check("a peer that sends without end is told so, and a is still there", run.returncode == 0 and a.proc.poll() is None, said + [run.stderr[-200:]]):
        return
    refused = [line for line in said if "keeps no more for you" in line]
    check("a takes some of its messages and assets, and no more", len(refused) == 2 and "message 1:" not in run.stdout and "chain 1:" not in run.stdout, said)
    check("and nothing larger than a message may be", said[0].startswith("message of 3 MB") and "Accepted" not in said[0], said[0])
    grown, kept = (resident(a) - before) // 1_000_000, sum(f.stat().st_size for f in (a.home / "data").rglob("*") if f.is_file()) // 1_000_000
    check("a has not grown much by it", grown < 150 and kept < 100, f"{grown} MB of memory, {kept} MB on disk")
    asset, _ = gate.store(b, 36_000)
    check("a learns of b's asset all the same", wait(lambda: a.knows(asset), 10))
    ident_a = a.ok("status")["node_id"]
    b.rpc("message.send", {"recipient": ident_a, "body": "is there room?"})
    check("and gets b's message", "is there room?" in json.dumps(a.ok("message.inbox")))
    long = b.rpc("message.send", {"recipient": ident_a, "body": "x" * 70_000})
    check("a longer text than fits a message is not sent, and b is told what to do", "as a file" in json.dumps(long.get("error")), long)
    check("a starts again with all of it", a.stop() and a.start(30) and a.knows(asset) and "is there room?" in json.dumps(a.ok("message.inbox")))


def anonymous(gate):
    """An anonymous node tells its peers nothing about itself: no assets, no metrics."""
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["b"])
    a.mode = "anonymous"
    if not check("the nodes start, a as an anonymous one", a.start() and b.start() and c.start()):
        return
    linked = lambda: a.peers() == 1 and b.peers() == 2 and c.peers() == 1
    if not check("b is linked to a and to c", wait(linked, 10), (a.peers(), b.peers(), c.peers())):
        return
    asset, _ = gate.store(a, 20_000, alone=True)
    ident_a, ident_c = a.ok("status")["node_id"], c.ok("status")["node_id"]
    # Every node measures itself in the same rounds, so a's silence means something once c has reported.
    check("b hears how busy c is", wait(lambda: ident_c in loads(b), 15), loads(b))
    time.sleep(6)
    check("and nothing from a, not even of its asset", ident_a not in loads(b) and not b.knows(asset), loads(b))
    check("a knows its own load", a.ok("ngauge.capacity")["load"])
    check("and tells it to nobody who asks", a.ok("ngauge.public") == {"found": False}, a.ok("ngauge.public"))
