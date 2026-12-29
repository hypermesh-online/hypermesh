# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""How much of its disk a node lends, and to whom."""
import json
import os
import shutil
import time

from harness import check, wait

LIMIT = 500_000


def lent_bytes(node):
    """What lies in the node's shard folder, whoever it is for."""
    folders = (node.home / "data").glob("*/shards")
    return sum(f.stat().st_size for folder in folders for f in folder.iterdir())


def set_lend(node, key, value):
    """`hypermesh config set lend.<key> <value>`. Returns what it printed."""
    return node.cli("config", "set", f"lend.{key}", value)


def restart(gate, a, b):
    linked = b.stop() and b.start() and wait(lambda: a.peers() >= 1 and b.peers() >= 1, 15)
    check("b restarts and is linked again", linked)


def store(node, size, name="file"):
    """A public asset of random bytes, and what became of its shards."""
    path = node.home / f"{name}-{size}.bin"
    path.write_bytes(os.urandom(size))
    return node.ok("store", {"path": str(path), "privacy": "public"})


def spread(stored):
    told = stored.get("distributed") or {}
    return told.get("sent", -1), told.get("failed", -1), json.dumps(told.get("reasons", []))


def resident(node):
    """Bytes of memory the node's process uses."""
    line = next(x for x in open(f"/proc/{node.proc.pid}/status") if x.startswith("VmRSS"))
    return int(line.split()[1]) * 1024


def lend(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    lending = b.ok("status").get("lending", {})
    disk = shutil.disk_usage(b.home).total
    check("b lends a tenth of its disk unless told otherwise",
          abs(lending.get("limit_bytes", 0) - disk / 10) < disk / 1000, lending)

    for key, value, why in [("storage", "110%", "100"), ("storage", "lots", "lots"), ("peers", '["bob"]', "bob")]:
        said = set_lend(b, key, value)
        check(f"`lend.{key} {value}` is refused", "Set lend" not in said and why in said, said.strip()[-200:])

    before = resident(b)
    large = store(a, 24_000_000)
    count = large.get("shard_count", -1)
    check("b takes the shards of 24 MB", spread(large)[0] == count, spread(large))
    restart(gate, a, b)
    more = (resident(b) - before) // 1_000_000
    check("and does not keep them in memory", more < 15 and lent_bytes(b) > 30_000_000,
          f"{lent_bytes(b) // 1_000_000} MB kept, {more} MB more memory than when empty")
    check("b counts what it keeps for others", b.ok("status")["lending"]["used_bytes"] >= lent_bytes(b), b.ok("status")["lending"])
    bounded(gate, a, b, ident_a, ident_b)


def bounded(gate, a, b, ident_a, ident_b):
    shutil.rmtree(next((b.home / "data").glob("*/shards")))
    # On a public network a stranger gets an eighth of what is lent, on a private one all of it.
    lends = LIMIT * (8 if gate.mode == "public" else 1)
    set_lend(b, "storage", f"{lends // 1000}KB")
    restart(gate, a, b)
    first = store(a, 900_000)
    sent, failed, why = spread(first)
    check("b lends a 500 KB: two shards of 225 KB fit, the others do not", (sent, failed) == (2, 4), (sent, failed))
    check("a is told why", "lends no more storage" in why, why)
    at_b = [p["shard"] for p in first["placements"] if p["sent"]]
    check("and which shards b has", len(at_b) == 2, first["placements"][:1])
    check("b's folder stays below 500 KB", 400_000 < lent_bytes(b) <= LIMIT, lent_bytes(b))

    restart(gate, a, b)
    second = store(a, 800_000)
    check("b still knows after a restart what it holds for others", spread(second)[:2] == (0, 6), spread(second))
    check("and its folder has not grown", lent_bytes(b) <= LIMIT, lent_bytes(b))

    own = store(b, 2_000_000)
    check("b stores what is its own all the same", own.get("asset_id") and lent_bytes(b) > 2_000_000, spread(own))
    used = b.ok("status")["lending"]["used_bytes"]
    check("which does not count as lent", used <= LIMIT, used)
    check("a, which lends more, takes b's shards", spread(own)[0] == own.get("shard_count"), spread(own))

    set_lend(b, "peers", json.dumps([ident_b]))
    restart(gate, a, b)
    third = store(a, 9_000)
    check("b lends to others only: a is refused", spread(third)[0] == 0 and "no shards for you" in spread(third)[2], spread(third))
    set_lend(b, "peers", json.dumps([ident_a]))
    set_lend(b, "storage", "1MB")
    restart(gate, a, b)
    fourth = store(a, 10_000)
    check("b lends to a by name, and more", spread(fourth)[0] == fourth.get("shard_count"), spread(fourth))
    set_lend(b, "storage", "0")
    restart(gate, a, b)
    check("b lends nothing", spread(store(a, 11_000))[0] == 0)
    for asset in (first, second, third, fourth):
        got = a.cli("fetch", asset["asset_id"], "-o", str(a.home / "back"))
        check("a reads its own file", (a.home / "back").stat().st_size == asset["original_size"], got[-100:])


def gone(gate):
    """A peer that crashed, or lends no more, must cost its neighbours neither time nor copies."""
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a"])
    if not check("three nodes start", a.start() and b.start() and c.start()):
        return
    if not check("a is linked to b and c", wait(lambda: a.peers() == 2, 15), a.peers()):
        return
    names = {node.ok("status")["node_id"]: node for node in (b, c)}
    holders = lambda stored: {p["node_id"] for p in stored["placements"] if p["sent"]}
    first = store(a, 36_000)
    check("the shards of an asset reach the peers", spread(first)[:2] == (6, 0), spread(first))
    lost = names.pop(next(iter(holders(first))))
    rest = next(iter(names))
    lost.kill()
    began = time.time()
    second = store(a, 40_000)
    took = time.time() - began
    check("a peer that had some is killed: the next go to the other", holders(second) == {rest}, spread(second))
    check("and all of them", spread(second)[:2] == (6, 0), spread(second))
    check("within 15 s", took < 15, f"{took:.1f}s")
    check("a says who did not answer", len(second["distributed"]["reasons"]) <= 1, spread(second)[2])

    set_lend(names[rest], "storage", "0")
    check("both start again, one lending nothing", names[rest].stop() and names[rest].start() and lost.start())
    # a counts the link to the killed one until it answers no more; its own count is of the new link.
    linked = lambda: a.peers() == 2 and b.peers() == 1 and c.peers() == 1
    check("both are linked to a again", wait(linked, 60), (a.peers(), b.peers(), c.peers()))
    third = store(a, 44_000)
    check("what one peer refuses goes to the other", spread(third)[:2] == (6, 0) and rest not in holders(third), spread(third))
