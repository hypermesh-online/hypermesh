# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Commands and the node they are for: none opens the node's folder while the node has it open."""
import json
import threading
import time
from concurrent.futures import ThreadPoolExecutor

from harness import check, sha, wait

WRITES, LOOPS = 60, 4
HANDS, EACH = 16, 15


def beside(node):
    """Store assets while commands run all the time. Returns what was stored, and says what failed."""
    writing, asked, odd = True, [], []

    def ask():
        while writing:
            answer = node.ask("status")
            (asked if "node_id" in answer else odd).append(answer)

    loops = [threading.Thread(target=ask) for _ in range(LOOPS)]
    for loop in loops:
        loop.start()
    stored, failed = {}, []
    for number in range(WRITES):
        path = node.home / f"asset-{number}"
        path.write_text(f"asset {number}")
        reply = node.put(path)
        if "result" in reply:
            stored[reply["result"]["asset_id"]] = sha(path)
        else:
            failed.append(reply)
    writing = False
    for loop in loops:
        loop.join()
    check(f"{WRITES} assets are stored beside {len(asked)} commands", not failed, f"{len(failed)} failed {failed[:1]}")
    check("and every command is answered", asked and not odd, f"{len(odd)} failed {odd[:1]}")
    return stored


def many_at_once(gate, node):
    """Many programs store at the same moment, while the node tells three peers of it."""
    peers = [gate.node(name, ["a"]) for name in "bcd"]
    if not check("three nodes link with it", all([p.start(30) for p in peers]) and wait(lambda: node.peers() == 3, 15), node.peers()):
        return

    def hand(number):
        stored = []
        for n in range(EACH):
            path = node.home / f"hand-{number}-{n}"
            path.write_text(f"hand {number}, file {n}")
            stored.append(node.put(path, privacy="public").get("result", {}).get("asset_id"))
        return stored

    with ThreadPoolExecutor(HANDS) as pool:
        stored = {asset for some in pool.map(hand, range(HANDS)) for asset in some}
    check(f"{HANDS} programs at once store {EACH} files each", None not in stored and len(stored) == HANDS * EACH, len(stored))
    check("and all three hear of every one", wait(lambda: all(stored <= p.received() for p in peers), 30), [len(p.received()) for p in peers])
    began, some = time.time(), list(stored)[:20]
    got = [asset for asset in some if peers[0].ok("fetch", {"asset_id": asset})]
    took = time.time() - began
    check("one after the other is fetched without a wait in between", got == some and took < 4, f"{len(got)} in {took:.1f} s")


def elsewhere(node, *command):
    """A command of somebody who looks for the node at another socket."""
    env = node.env | {"HYPERMESH_SOCK": str(node.home / "none.sock")}
    run = node.host.run([*node.base, "--json", *command], env, 45)
    return run.returncode, (run.stdout + run.stderr).strip()[-300:]


def domains(node):
    """The same answers with a daemon and without."""
    made = node.ask("domain", "register", "home.test")
    check("a domain is registered", made.get("status") == "registered", made)
    known = node.ask("domain", "list")
    for command in (["domain", "invite", "home.test", "--peer", "b"], ["domain", "nodes", "home.test"], ["join", "home.test"]):
        said = node.ask(*command).get("said", "")
        check(f"`{' '.join(command[:2])}` says that nobody can join a domain", "no network of its own" in said, said)
    return known


def clients(gate):
    a = gate.node("a", ["none"])
    none = elsewhere(a, "status")
    check("asking for a node that is not there makes none", none[0] and not (a.home / "data").exists(), none)
    if not check("a starts", a.start()):
        return
    height, stored = a.height(), beside(a)
    grown = a.height() - height
    check("the chain has a block for each", grown == len(stored), f"{grown} for {len(stored)}")
    known = domains(a)
    lost = (["status"], ["connect", "private"], ["store", str(a.home / "asset-0")], ["destroy"])
    with ThreadPoolExecutor() as pool:
        answers = list(pool.map(lambda command: elsewhere(a, *command), lost))
    for command, (code, said) in zip(lost, answers):
        known_at = "does not answer at" in said and "set HYPERMESH_SOCK to that" in said and "ctl.sock" in said
        check(f"`{command[0]}` that cannot find the node leaves its folder alone, and says where it is", code and known_at, said)
    check("a stops on SIGTERM", a.stop())
    check("without it, the domains are the same", a.ask("domain", "list") == known, json.dumps(known))
    a.launch()
    first = a.ask("status")
    check("a command given while the node starts is answered", "node_id" in first, first)
    check("a starts again", a.ready(20))
    kept = [a.fetches(asset, want, "kept")[0] for asset, want in list(stored.items())[::6]]
    check("what was stored is there", kept and all(kept), kept)
    many_at_once(gate, a)
