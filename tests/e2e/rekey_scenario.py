# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""A node changes the key it signs with, twice, the second time to another algorithm, and stays the same node."""
import json
import pathlib
import shutil

from certificate_scenario import verdict
from harness import check, sha, wait


def linked(*nodes):
    """Whether each of `nodes` has all the others as peers within 25 s."""
    return wait(lambda: all(n.peers() == len(nodes) - 1 for n in nodes), 25)


def offers(a, name, privacy):
    path = a.home / name
    path.write_bytes(name.encode() * 3_000)
    return a.put(path, privacy=privacy).get("result", {}).get("asset_id"), sha(path)


def changes_key(node, node_id, algorithm, count):
    check("the node stops", node.stop())
    said = node.ask("trustchain", "new-key", "--algorithm", algorithm)
    check(f"its key is changed to one of {algorithm}, and its id stays",
          (said.get("node_id"), said.get("algorithm"), said.get("changes")) == (node_id, algorithm, count), said)
    check("it starts with the new key", node.start() and node.ok("status").get("node_id") == node_id)


def rekey(gate):
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a", "b"])
    for node in (a, b):  # These know a second algorithm. c is an ordinary node.
        node.base[0] = str(gate.binary.parent / "examples" / "gate_node")
    if not (check("the nodes start", all([n.start() for n in (a, b, c)])) and check("and link", linked(a, b, c))):
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    ours, ours_want = offers(a, "ours.txt", "private")
    everyones, everyones_want = offers(a, "everyones.txt", "public")
    a.ask("share", "send", ours, "--with", ident_b, "--valid-for", "3600s")
    invites = wait(lambda: b.ok("share.inbox")["invites"], 5)
    check("b accepts what a shares", "result" in b.rpc("share.accept", {"invite_id": invites[0]["invite_id"]}))
    held = b.ask("trustchain", "issue", ours, "--from", ident_a)
    check("b has a certificate from a", verdict(c, held).get("valid") is True, held)
    check("and c knows the public asset", wait(lambda: c.knows(everyones), 10))

    said = a.ask("trustchain", "new-key")
    check("the key of a running node is not changed", "Stop it first" in json.dumps(said), said)
    a.stop()
    stolen = gate.work / "stolen"
    shutil.copytree(a.home / "data", stolen)

    changes_key(a, ident_a, "falcon-1024", 1)
    check("its peers take it for the same node", linked(a, b, c), [n.peers() for n in (a, b, c)])
    noted = lambda: a.log.read_text(errors="replace").count("The change of this node's key is block")
    check("the change is on its own chain", noted() == 1, noted())
    check("nothing of the old key is left", not (a.home / "data/identity/falcon_secretkey.der").exists())
    check("b opens what was shared before", *b.fetches(ours, ours_want, "before"))
    check("the certificate from before is good", verdict(c, held).get("valid") is True, verdict(c, held))
    later, later_want = offers(a, "later.txt", "public")
    check("c learns of what a stores now", wait(lambda: c.knows(later), 10) and c.fetches(later, later_want, "later")[0])
    b.rpc("message.send", {"recipient": ident_a, "body": "to the new key"})
    a.rpc("message.send", {"recipient": ident_b, "body": "from the new key"})
    read = lambda node, text: wait(lambda: text in json.dumps(node.ok("message.inbox")), 5)
    check("messages go both ways", read(a, "to the new key") and read(b, "from the new key"))
    is_refused(gate, a, b, stolen)

    changes_key(a, ident_a, "trial", 2)
    check("b, which knows the algorithm, links", wait(lambda: b.peers() == 2, 25), b.peers())
    check("both changes are on its chain, and none twice", noted() == 2, noted())
    check("b opens what was shared before both", *b.fetches(ours, ours_want, "both"))
    newest, newest_want = offers(a, "newest.txt", "public")
    check("and learns of what a signs now", wait(lambda: b.knows(newest), 10) and b.fetches(newest, newest_want, "newest")[0])
    check("the certificate from before both is good", verdict(b, held).get("valid") is True, verdict(b, held))
    check("c, which does not know it, says so", wait(lambda: "is not known to this version of HyperMesh"
                                                      in c.log.read_text(errors="replace"), 45))
    check("and does without a", wait(lambda: c.peers() == 1, 10), c.peers())
    check("but reads what a signed before", *c.fetches(everyones, everyones_want, "without"))
    check("also after a restart", c.stop() and c.start() and c.knows(everyones) and c.knows(later))


def is_refused(gate, a, b, stolen: pathlib.Path):
    """Somebody has a copy of a's folder from before the change, and starts it at another address."""
    check("a is away", a.stop() and wait(lambda: b.peers() == 1, 40), b.peers())
    thief = gate.node("d", ["b"])
    shutil.copytree(stolen, thief.home / "data")
    check("a copy of a with its old key starts", thief.start())
    said = lambda: "has changed its key since" in b.log.read_text(errors="replace")
    check("b refuses it for that", wait(said, 15) and b.peers() == 1, b.peers())
    check("also after a restart", b.stop() and b.start() and wait(lambda: b.peers() == 1, 20)
          and not wait(lambda: b.peers() > 1, 6), b.peers())
    thief.stop()
    check("a comes back", a.start() and wait(lambda: a.peers() == 2, 25), a.peers())
