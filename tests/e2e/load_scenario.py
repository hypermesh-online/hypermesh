# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""How busy nodes are: measured, told to peers, used to place shards, and shown."""
import json
import math
import subprocess
import time

from gateway_scenario import address, Gateway
from harness import ADDR, PORT, check, wait
from lend_scenario import set_lend, spread, store

BLUR = 15_000_000  # What the privacy filter may add to a number of bytes, all but never more.


def loads(node):
    """What the node's peers said of themselves, by node id."""
    return {peer["node_id"]: peer["load"] for peer in node.ok("ngauge.capacity").get("peers", [])}


def memory_in_use():
    lines = (line.split() for line in open("/proc/meminfo"))
    kb = {fields[0].rstrip(":"): int(fields[1]) for fields in lines}
    return 1 - kb["MemAvailable"] / kb["MemTotal"]


def is_share(value):
    return isinstance(value, float) and 0 <= value <= 1


def same_report(one, other):
    """The gateway reads a share and writes it again, which may change its last digit."""
    return bool(one and other) and one.keys() == other.keys() and all(
        math.isclose(one[key], other[key], rel_tol=1e-12) if is_share(one[key]) else one[key] == other[key] for key in one)


def lies(gate, a, victim):
    """A peer says how busy another node is, and nonsense of itself."""
    program = [str(gate.binary.parent / "examples" / "hostile_peer"), f"[{ADDR['a']}]:{PORT}", "beta-gate", gate.mode, victim]
    liar = subprocess.Popen(program, env={**a.env, "HOME": str(gate.work)}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    name = liar.stdout.readline().strip()
    heard = wait(lambda: loads(a).get(name), 5)
    check("a peer that claims to be busier than possible is taken for busy", heard and heard["cpu"] == 1.0, heard)
    said = loads(a).get(victim, {})
    check("nobody speaks for another node", said and said["kept_bytes"] < 900_000_000_000 and said["lendable_bytes"] > 0, said)
    liar.communicate()
    check("a peer that is gone is not listed", wait(lambda: name not in loads(a), 10))


def watched(way_in):
    """The events of the first seconds, and the code."""
    run = subprocess.run(["curl", "-sS", "-N", "--http3-only", "--cacert", str(way_in.cert), "-m", "3", "-w", "%{http_code}",
                          f"https://{address()}/api/v1/ngauge/stream"], capture_output=True, text=True)
    events = [json.loads(line[6:]) for line in run.stdout.splitlines() if line.startswith("data: ")]
    return run.stdout[-3:], events


def shown_outside(gate, way_in, a, b, ident):
    """The gateway beside a shows what a tells anybody: its own load, if it is a public node."""
    code, events = watched(way_in)
    if gate.mode == "private":
        return check("a private node tells the outside nothing", code == "503" and not events, code)

    seen = {}

    def same():
        _, events = watched(way_in)
        seen.update(outside=events and events[0]["payload"]["Load"], b_heard=loads(b).get(ident))
        return same_report(seen["outside"], seen["b_heard"])

    check("the gateway streams a's load to anybody", code == "200" and events, (code, events))
    check("the same that a told its peers, so that asking often tells no more", wait(same, 8), seen)


def load(gate):
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a"])
    way_in = Gateway(gate, a)
    if not check("three nodes and the gateway start", a.start() and b.start() and c.start() and way_in.start()):
        return
    set_lend(c, "storage", "0")
    check("c starts again and lends nothing", c.stop() and c.start())
    ident_a, ident_b, ident_c = (node.ok("status")["node_id"] for node in (a, b, c))
    if not check("both have told a how busy they are", wait(lambda: {ident_b, ident_c} <= set(loads(a)), 15), loads(a)):
        return
    of_b, of_c, own = loads(a)[ident_b], loads(a)[ident_c], a.ok("ngauge.capacity")["load"]
    check("the processors are measured", is_share(of_b["cpu"]) and is_share(own["cpu"]) and own["cpu"] > 0, (of_b, own))

    def memory():
        """What is in use, what a measured and what b told a. Other tests on this machine take and give back a lot."""
        return memory_in_use(), a.ok("ngauge.capacity")["load"]["memory"], loads(a)[ident_b]["memory"]
    check("and the memory", wait(lambda: max(memory()) - min(memory()) < 0.1, 30), memory())
    check("b would keep more for others, c nothing", of_b["lendable_bytes"] > BLUR and of_c["lendable_bytes"] == 0, (of_b, of_c))

    large = store(a, 24_000_000)
    given = {p["node_id"] for p in large["placements"] if p["sent"]}
    check("a gives b all shards", spread(large)[0] == large["shard_count"] and given == {ident_b}, spread(large))
    check("and does not even ask c", not large["distributed"]["reasons"], large["distributed"]["reasons"])
    lies(gate, a, ident_b)
    shown_outside(gate, way_in, a, b, ident_a)
    kept = b.ok("status")["lending"]["used_bytes"]
    near = lambda: abs(loads(a).get(ident_b, {}).get("kept_bytes", 0) - kept) < BLUR
    check("a hears how much b keeps by now", wait(near, 45) and kept > 2 * BLUR, (kept, loads(a).get(ident_b)))
    links = {link["node_id"]: link for link in a.ok("ngauge.traffic")["links"]}
    check("a counts what went to b, and how long it takes", links[ident_b]["sent_bytes"] > kept
          and 0 < links[ident_b]["round_trip_ms"] < 2000 and links[ident_c]["sent_bytes"] < BLUR, links)
    said = a.ask("n-gauge", "capacity")
    check("`hypermesh n-gauge capacity` shows it", {ident_b, ident_c} <= {p["node_id"] for p in said.get("peers", [])}, said)

    check("b stops, and its figures go with it", b.stop() and wait(lambda: set(loads(a)) == {ident_c}, 10), loads(a))
    second = store(a, 40_000)
    check("with nobody else there c is asked all the same", "lends no more" in spread(second)[2], spread(second))
    way_in.stop()
