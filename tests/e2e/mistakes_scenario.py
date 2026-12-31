# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""What people get wrong in their first hour: the node says so, and nothing is lost or given away by it."""
import errno
import json
import socket
import subprocess
import time

from harness import ADDR, PORT, check, wait

INVALID_PARAMS, NOT_FOUND, REFUSED, NOT_REACHABLE = -32602, -32001, -32002, -32003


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


def code_of(answer):
    return (answer.get("error") or {}).get("code")


def reasons(a, b, note):
    """Every refusal has a code that says what a program can do about it (docs/guides/SDK.md, Errors)."""
    unknown = (("asset.info", {"asset_id": "0" * 64}), ("fetch", {"asset_id": "0" * 64}), ("asset.read", {"asset_id": "0" * 64}),
               ("dns.resolve", {"name": "nobody-has-this"}), ("blockchain.block", {"index": 10**9}), ("catalog.get", {"type": "Nothing"}),
               ("asset.write", {"type": "Nothing", "payload": {}}), ("package.info", {"package": "nothing"}),
               ("message.read", {"message_id": "msg-0"}), ("share.accept", {"invite_id": "inv-0"}), ("dashboard.info", {"name": "nothing"}),
               ("caesar.show", {"id": "0" * 64}), ("config.get", {"key": "no.such"}))
    said = {method: a.rpc(method, params) for method, params in unknown}
    wrong = {method: answer for method, answer in said.items() if code_of(answer) != NOT_FOUND}
    check("what a node does not know is an error with a code of its own", not wrong, wrong)
    asset = a.ask("store", str(note), "--privacy", "private").get("asset_id", "")
    wait(lambda: "entries" in b.ok("asset.info", {"asset_id": asset}), 10)
    said = b.rpc("fetch", {"asset_id": asset})
    check("what its owner has to share first has another", code_of(said) == REFUSED, said)
    said = {"message.send": a.rpc("message.send", {"recipient": "ab" * 32, "body": "hello"}),
            "network.connect": a.rpc("network.connect", {"address": "[::1]:9"})}
    a.rpc("network.disconnect", {"address": "[::1]:9"})
    wrong = {method: answer for method, answer in said.items() if code_of(answer) != NOT_REACHABLE}
    check("and whoever is not there a third", not wrong, wrong)


def spoken(node, line):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(10)
        s.connect(str(node.sock))
        s.sendall(line.encode() + b"\n")
        return json.loads(s.makefile("rb").readline())


def requests(a):
    """What JSON-RPC 2.0 says of ids, and of lines that are no request."""
    said = spoken(a, '{"jsonrpc": "2.0", "method": "status", "id": "a-7"}')
    check("a request may have a text as its id, and no params", said["id"] == "a-7" and "node_id" in said.get("result", {}), said)
    said = [spoken(a, line) for line in ("{", '{"jsonrpc": "2.0", "id": 5}')]
    check("what is no JSON, and what is no request, have codes of their own", [code_of(it) for it in said] == [-32700, -32600], said)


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
    reasons(a, b, note)
    requests(a)

    asset = a.ask("store", str(note), "--privacy", "private").get("asset_id", "")
    for command in (("share", "send", asset, "--with", "robin"), ("message", "send", "--to", "robin", "hello")):
        code, said = said_by(a, *command)
        check(f"`{' '.join(command[:2])}` to somebody who is no node is refused", code and "must be a node id" in said, said)
    ident_b = b.ok("status")["node_id"]
    check("and to b it is delivered", a.ask("share", "send", asset, "--with", ident_b).get("delivered") is True)
    code, said = said_by(b, "fetch", asset)
    check("b opens it before accepting, and is told how to", code and "hypermesh share accept inv-" in said, said)
    waiting = a.rpc("share.send", {"asset_id": asset, "recipient": "ab" * 32})["result"]
    check("one that did not arrive says that it goes out by itself", waiting["delivered"] is False and "goes out by itself" in waiting["delivery_error"], waiting)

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
    crammed(gate, a, ident_a)


def crammed(gate, a, ident_a):
    """c's disk is full. Its user can send a away all the same, and hears that a restart will not know of it."""
    c = gate.node("c", ["none"])
    subprocess.run(["mount", "-t", "tmpfs", "-o", "size=8m", "small", str(c.home)], check=True)
    if not check("c starts on a small disk", c.start() and c.ask("peer", "connect", f"[{ADDR['a']}]:{PORT}").get("node_id") == ident_a):
        return
    filler = c.home / "filler"
    with open(filler, "wb", buffering=0) as file:
        try:
            while file.write(b"x" * 512):
                pass
        except OSError as error:
            check("its disk gets full", error.errno == errno.ENOSPC, error)
    said = json.dumps(c.ask("peer", "disconnect", ident_a))
    check("c disconnects from a, and is told for how long", "disconnected, but only until this node restarts" in said, said)
    check("a is not let in", {c.peers() for _ in range(8) if not time.sleep(0.5)} == {0}, c.peers())
    said = json.dumps(c.ask("peer", "connect", f"[{ADDR['a']}]:{PORT}"))
    check("c connects again, and is told the same", "linked, but only until this node restarts" in said and c.peers() == 1, said)
    c.ask("peer", "disconnect", ident_a)
    filler.unlink()
    said = c.ask("peer", "disconnect", ident_a)
    check("once there is room it can be made to last", said.get("was_connected") is False, said)
    left = c.stop() and c.start() and {c.peers() for _ in range(8) if not time.sleep(0.5)}
    check("and does", left == {0} and c.ask("peer", "list")["dropped"] == [ident_a], (left, c.ask("peer", "list")))
