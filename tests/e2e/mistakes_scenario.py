# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""What people get wrong in their first hour: the node says so, and nothing is lost or given away by it."""
import json

from harness import check, wait

INVALID_PARAMS = -32602


def said_by(node, *command):
    run = node.host.run([*node.base, *command], node.env, 30)
    return run.returncode, (run.stdout + run.stderr).strip()[-400:]


def misspelt(node, note):
    """A name the node does not know could be the one that keeps a file private."""
    height = node.height()
    for method, params, wrong in (("store", {"name": note.name, "privcy": "private"}, "privcy"),
                                  ("asset.write", {"type": "cpu", "payload": {}, "Scope": "device"}, "Scope"),
                                  ("status", {"all": True}, "all")):
        error = node.rpc(method, params).get("error") or {}
        named = error.get("code") == INVALID_PARAMS and f"'{wrong}' is not a parameter" in error.get("message", "")
        check(f"{method} refuses '{wrong}', which it does not know", named, error)
    check("and nothing was stored", node.height() == height)


def changed(a, b):
    """An asset never changes. A name says which one counts now (docs/guides/SDK.md, Data that changes)."""
    found, ident_a = [], a.ok("status")["node_id"]
    for version in ("first", "second"):
        path = a.home / version
        path.write_text(f"the {version} version")
        asset = a.ask("store", str(path), "--privacy", "public")["asset_id"]
        a.rpc("dns.register", {"name": "our-list", "addr": "::1", "asset": asset})
        found.append(wait(lambda: b.ok("dns.resolve", {"name": "our-list", "owner": ident_a}).get("asset") == asset, 10))
    check("b finds what the name stands for, and what it stands for later", all(found), found)


def sockets(a, b):
    """Two nodes with their sockets in one folder: one that was killed gets its own back."""
    a.stop()
    b.stop()
    folder = a.home.parent / "sockets"
    folder.mkdir()
    for node in (a, b):
        node.sock = folder / f"{node.name}.sock"
        node.env = node.env | {"HYPERMESH_SOCK": str(node.sock)}
    check("both nodes start with their sockets in one folder", a.start() and b.start())
    b.kill()
    check("one is killed, starts again and answers", b.sock.exists() and b.start())


def destroyed(a):
    ident = a.ok("status")["node_id"]
    code, said = said_by(a, "destroy", "--chaotic")
    check("a running node is not destroyed", code and "hypermesh disconnect" in said and a.ok("status")["node_id"] == ident, said)
    check("a stops", a.stop())
    code, said = said_by(a, "destroy", "--chaotic")
    left = [str(path) for path in (a.home / "data", *(a.home / ".stoq" / "certs").glob("*")) if path.exists()]
    left += [str(path) for path in (a.home / "data").glob("*")]
    check("destroy leaves nothing of it", code == 0 and not left, left or said)
    before = len(a.log.read_text(errors="replace"))
    check("a node begun anew is another one", a.start() and a.ok("status")["node_id"] != ident)
    check("and signs for its assets", "cannot sign for its assets" not in a.log.read_text(errors="replace")[before:]
          and a.ok("trustchain.status"), a.log.read_text(errors="replace")[before:][:300])


def mistakes(gate):
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])
    note = a.home / "note.txt"
    note.write_text("nobody else is to read this")
    for command in (("store", str(note)), ("store", str(note), "--scope", "device"), ("fetch", "0" * 64), ("dns", "list")):
        code, said = said_by(a, *command)
        check(f"`{' '.join(command[::2])}` where there is no node makes none, and says so",
              code and "there is no node in" in said and "hypermesh connect public" in said and not (a.home / "data").exists(), said)
    if not check("a and b start and are linked", a.start() and b.start() and wait(lambda: a.peers() and b.peers(), 10)):
        return
    misspelt(a, note)

    asset = a.ask("store", str(note), "--privacy", "private").get("asset_id", "")
    for command in (("share", "send", asset, "--with", "robin"), ("message", "send", "--to", "robin", "hello")):
        code, said = said_by(a, *command)
        check(f"`{' '.join(command[:2])}` to somebody who is no node is refused", code and "must be a node id" in said, said)
    ident_b = b.ok("status")["node_id"]
    check("and to b it is delivered", a.ask("share", "send", asset, "--with", ident_b).get("delivered") is True)
    code, said = said_by(b, "fetch", asset)
    check("b opens it before accepting, and is told how to", code and "hypermesh share accept inv-" in said, said)
    waiting = a.rpc("share.send", {"asset_id": asset, "recipient": "ab" * 32})["result"]
    check("one that did not arrive says to send it again", waiting["delivered"] is False and "Send it again" in waiting["delivery_error"], waiting)

    settings = a.home / "settings.toml"
    first = said_by(a, "--config", str(settings), "config", "init")
    said_by(a, "--config", str(settings), "config", "set", "lend.storage", "5GB")
    again = said_by(a, "--config", str(settings), "config", "init")
    kept = "5GB" in settings.read_text()
    check("a second `config init` keeps the settings", first[0] == 0 and again[0] and "there already" in again[1] and kept, again)

    same = {"name": "Vehicle", "version": "1.0.0", "schema": {"type": "object"}}
    types = [a.rpc("catalog.publish", same).get("result", {}).get("type_hash") for _ in range(2)]
    check("the same type published twice is one type", types[0] and types[0] == types[1], types)
    other = a.rpc("catalog.publish", same | {"schema": {"type": "array"}}).get("error") or {}
    check("another one under its number is refused", "needs a higher number" in json.dumps(other), other)

    changed(a, b)
    sockets(a, b)
    destroyed(a)


def full(gate):
    """b lists only so much of one node's. a is told, and not left to believe that others find its files."""
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])
    if not check("a and b start and are linked", a.start() and b.start() and wait(lambda: a.peers() and b.peers(), 10)):
        return
    if not check("b lists all of a's assets", a.ok("status").get("not_listed_by") == [], a.ok("status")):
        return
    # 8 MiB is what b lists of one node: some 1,200 files, or these.
    for number in range(150):
        big = {"name": f"long-{number}", "version": "1.0.0", "schema": {"description": "x" * 60_000}}
        if a.rpc("catalog.publish", big).get("error") or a.ok("status").get("not_listed_by"):
            break
    ident_b = b.ok("status")["node_id"]
    listed = wait(lambda: a.ok("status").get("not_listed_by"), 90) or [{}]
    check("a's status says that b lists no more of them", number > 20 and listed[0].get("node_id") == ident_b and "keeps no more for you" in listed[0]["why"], (number, listed))
    late = a.home / "late.txt"
    late.write_text("one too many")
    stored = a.ask("store", str(late))
    check("and so does the next `store`", "no longer list all of your assets" in (stored.get("warning") or ""), stored)
    ident_a = a.ok("status")["node_id"]
    first, last = (b.rpc("catalog.get", {"type": f"long-{which}@{ident_a}"}) for which in (0, number))
    check("b knows the first of them and not the last", "result" in first and "error" in last, (str(first)[:200], str(last)[:200]))
