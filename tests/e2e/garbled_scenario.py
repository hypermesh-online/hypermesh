# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Peers that do all a node does, but for some of their messages, which arrive damaged (stoq/src/garble.rs)."""
import os
import random
import re
import time
from concurrent.futures import ThreadPoolExecutor

from harness import ADDR, check, sha, wait

SECONDS = int(os.environ.get("GARBLE_SECONDS", "25"))
# For each of 16 hands. After about twice as many a node keeps no more for one other (fair_share.rs).
ROUNDS = 2 * SECONDS


def busy(node, other, assets, n):
    """What people do with a node, one after the other. Whether it works is not asked."""
    address = ADDR[node.name]
    path = node.home / f"note-{n}.bin"
    path.write_bytes(os.urandom(2_000 + 40_000 * (n % 3)))
    stored = node.put(path, **({} if n % 2 else {"privacy": "public"})).get("result", {}).get("asset_id")
    name = f"garbled-{node.name}-{n}"
    if stored:
        assets.append(stored)
        node.ask("share", "send", stored, "--with", other, "--valid-for", "3600s")
        node.ask("dns", "register", name, "--addr", address, "--asset", stored)
        node.ask("caesar", "request", stored, f"--from={other}", "--amount=3 EUR", "--quantity=1")
    node.rpc("message.send", {"recipient": other, "body": f"note {n}"})
    asset = random.choice(assets) if assets else "0" * 64
    node.rpc("fetch", {"asset_id": asset})
    node.ask("trustchain", "issue", asset, "--from", other, "--name", name, "--address", address)
    node.ask("trustchain", "log", other)
    for invite in node.ok("share.inbox").get("invites", [])[-2:]:
        node.rpc("share.accept", {"invite_id": invite.get("invite_id")})


def garbled(gate):
    """Two peers of a send damaged messages, a third does not and must not notice."""
    seed = int(os.environ.get("GARBLE_SEED") or random.randrange(1 << 32))
    random.seed(seed)
    a, b, c, d = gate.node("a", ["b"]), gate.node("b", ["a"]), gate.node("c", ["a"]), gate.node("d", ["a", "b"])
    for number, node in enumerate((b, d)):
        node.base[0] = str(gate.binary.parent / "examples" / "gate_node")
        node.env["HYPERMESH_GARBLE"] = str(seed + number)
    if not check("the nodes start", all([n.start(30) for n in (a, b, c, d)]), f"GARBLE_SEED={seed}"):
        return
    ids = {n.name: n.ok("status")["node_id"] for n in (a, b, c, d)}
    check("and find each other in the end", wait(lambda: a.peers() == 3, 40), a.peers())
    assets, end, everyone = [], time.time() + SECONDS, (a, b, c, d)
    up = lambda: [node.name for node in everyone if node.proc.poll() is None]

    def keep_busy(hand):
        """Several do so at each node, as a damaged message is waited for in vain."""
        node, n = everyone[hand % 4], hand
        while time.time() < end and n < 16 * ROUNDS and len(up()) == 4:
            busy(node, ids["b" if node is a else "a"], assets, n)
            n += 16
        return n // 16

    with ThreadPoolExecutor(16) as pool:
        rounds = sum(pool.map(keep_busy, range(16)))
    if not check("each is still there after that", len(up()) == 4, f"{up()} after {rounds} rounds, GARBLE_SEED={seed}"):
        return
    counts = {node.name: re.findall(r"garbled 0x(..)", node.log.read_text(errors="replace")) for node in (b, d)}
    kinds = sorted({kind for all_ in counts.values() for kind in all_})
    check("messages of many kinds were damaged", all(len(all_) > 100 for all_ in counts.values()) and len(kinds) > 7,
          f"{ {name: len(all_) for name, all_ in counts.items()} } of kinds {' '.join(kinds)}")
    for keeps, asks in ((a, c), (c, a)):
        path = keeps.home / "after.bin"
        path.write_bytes(os.urandom(36_000))
        asset = keeps.put(path, privacy="public").get("result", {}).get("asset_id", "0" * 64)
        check(f"{keeps.name} still serves {asks.name}", wait(lambda: asks.fetches(asset, sha(path), "after")[0], 20))
    check("a starts again with all that it kept", a.stop() and a.start(30) and a.knows(asset))
