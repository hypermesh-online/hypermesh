# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""A peer that signs odd things: assets, messages and invites that are in order but for one value
(blockmatrix/examples/hostile/odd.rs). Whoever takes them must still answer for them."""
import json
import os
import random
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor

from asset_scenarios import CAR, publish, write_asset
from harness import ADDR, PORT, check, wait
from package_scenario import publish as publish_package, write_package


def one_of_each(node, ident, other):
    """An asset of every kind that peers show each other."""
    path = node.home / "holiday.jpg"
    path.write_bytes(os.urandom(5_000))
    photo = node.put(path, privacy="public")["result"]["asset_id"]
    path.write_bytes(os.urandom(5_000))
    private = node.put(path, privacy="private")["result"]["asset_id"]
    publish(node, "Car", "1.0.0", CAR)
    write_asset(node, "Car", {"vin": "WVWZZZ1JZXW000001", "wheels": 4}, "--privacy", "public")
    publish_package(node, write_package(node, "tool", "1.0.0"))
    node.ask("dns", "register", "photos", "--addr", ADDR[node.name], "--asset", photo)
    node.ask("domain", "register", "home.test")
    node.ask("trustchain", "issue", photo, "--from", ident, "--name", "photos", "--address", ADDR[node.name])
    node.ask("share", "send", private, "--with", other)


def questions(node, odd):
    """All that people and gateways ask about assets. Returns what was not answered."""
    asked = [("asset.list", {}), ("catalog.search", {"query": "", "limit": 1000}), ("package.list", {}), ("dns.list", {}),
             ("dns.resolve", {"name": "photos"}), ("domain.list", {}), ("dashboard.list", {}), ("caesar.list", {}),
             ("caesar.overview", {}), ("caesar.prices", {"asset": "gold"}), ("trustchain.certs", {}), ("trustchain.status", {}),
             ("trustchain.public", {}), ("ngauge.public", {}), ("ngauge.capacity", {}), ("message.inbox", {}), ("share.inbox", {}),
             ("network.peers", {}), ("status", {}), ("package.info", {"package": "tool"}), ("package.resolve", {"wishes": []}),
             ("catalog.get", {"type": "Car"}), ("chain.lookup_cross_receipt", {})]
    for asset in odd:
        asked += [("asset.info", {"asset_id": asset}), ("fetch", {"asset_id": asset}), ("trustchain.issue", {"asset_id": asset})]

    def ask(question):
        try:
            return None if "id" in node.rpc(*question) else question
        except (OSError, ValueError) as e:
            return [question, repr(e)]

    with ThreadPoolExecutor(16) as pool:
        return [what for what in pool.map(ask, asked) if what]


def odd(gate):
    seed = int(os.environ.get("GARBLE_SEED") or random.randrange(1 << 32))
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])
    c, d = gate.node("c", ["none"]), gate.node("d", ["c"])
    c.base.append("--reflector")
    if not check("two pairs of nodes start", all([n.start(30) for n in (a, b, c, d)]), f"GARBLE_SEED={seed}"):
        return
    check("and are linked", wait(lambda: a.peers() == 1 and c.peers() == 1, 10))
    ident_a, ident_b, ident_c = (n.ok("status")["node_id"] for n in (a, b, c))
    one_of_each(b, ident_b, ident_a)
    wait(lambda: "tool" in json.dumps(a.ok("package.list")) and "photos" in json.dumps(a.ok("asset.list")), 10)
    seen = a.home / "data" / ident_a / "received"
    program = [str(gate.binary.parent / "examples" / "hostile_peer"), f"[{ADDR['c']}]:{PORT}", "beta-gate", gate.mode, "odd", str(seen), str(seed)]
    run = subprocess.run(program, env={**a.env, "HOME": str(gate.work)}, capture_output=True, text=True, timeout=200)
    (gate.work / "odd.txt").write_text(run.stdout + run.stderr)
    said = f"GARBLE_SEED={seed} " + (run.stdout + run.stderr).strip()[-300:]
    if not check("c answers a peer that signs odd things", run.returncode == 0 and c.proc.poll() is None, said):
        return
    taken = re.findall(r"^taken (\w+)", run.stdout, re.M)
    counts = re.search(r"chains: (\d+) taken, (\d+) refused", run.stdout)
    check("and takes some of them, and refuses others", counts and min(map(int, counts.groups())) > 0, counts and counts[0])
    some = random.Random(seed).sample(taken, min(30, len(taken)))
    for node, whose in ((c, "c"), (d, "d, which heard of them from c,")):
        unanswered = questions(node, some)
        check(f"{whose} answers whatever is asked about them", not unanswered and node.proc.poll() is None, (f"GARBLE_SEED={seed}", unanswered[:3]))
    asset, want = gate.store(d, 36_000)
    check("c still serves d", wait(lambda: d.fetches(asset, want, "after")[0], 20))
    known = len(c.received())
    # Unoptimised, a node counts all its chains anew for each that it loads.
    check("c starts again with them", c.stop() and c.start(120) and len(c.received()) == known, (known, len(c.received())))
    check("and answers again", not questions(c, some[:20]), f"GARBLE_SEED={seed}")
