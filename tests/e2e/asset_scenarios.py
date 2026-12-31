# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Scenarios about what assets are: their types, writing them, and who gets to see them."""
import json
import subprocess
import time

from harness import ADDR, PORT, check, wait

SYSTEM_TYPES = {"Cpu", "Gpu", "Memory", "Storage", "Network", "Dns", "Transmission", "Dashboard",
                "Identity", "KeyRotation", "Invitation", "Message"}
CAR = {"type": "object", "required": ["vin", "wheels"],
       "properties": {"vin": {"type": "string", "pattern": "^[A-Z0-9]{17}$"},
                      "wheels": {"type": "integer", "minimum": 1}}}


def publish(node, name, version, schema):
    """`hypermesh catalog publish`. Returns what it printed."""
    path = node.home / f"{name.replace('/', '_')}.json"
    path.write_text(json.dumps(schema))
    return node.cli("--json", "catalog", "publish", name, "--schema", str(path), "--version", version)


def names(node):
    found = node.ok("catalog.search", {"query": "", "limit": 1000}).get("matches", [])
    return {match["name"] for match in found}


def hardware(node):
    listed = [node.ok("asset.info", {"asset_id": a["asset_id"]})["entries"][0]
              for a in node.ok("asset.list")["assets"]
              if any(kind in a["category"] for kind in ("Cpu", "Memory", "Storage", "Network"))]
    return [a for a in listed if a.get("payload")]


def types(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident_a = a.ok("status")["node_id"]
    check("a starts with every defined system type", names(a) == SYSTEM_TYPES, names(a) ^ SYSTEM_TYPES)
    found = hardware(a)
    kinds = {kind for kind in ("Cpu", "Memory", "Storage", "Network") for x in found if kind in x["category"]}
    check("a's hardware is on its chain with what was measured", len(kinds) == 4,
          (sorted(kinds), [x["payload"] for x in found][:1]))
    disks = [x["payload"]["mount_point"] for x in found if "Storage" in x["category"]]
    on = a.host.run(["df", "--output=target", str(a.home / "data")], a.env, 10).stdout.split()[-1]
    check("and with it the storage its data is on", disks and disks[0] == on, (disks, on))
    typed = [x["block_index"] for x in a.ok("asset.list")["assets"] if "catalog.type" in (x["type"] or "")]
    check("the types were there before the hardware", max(typed) < min(x["block_index"] for x in found), typed[:1])

    text = publish(a, "Car", "1.0.0", CAR)
    check("a publishes a type", '"type_hash"' in text, text.strip().splitlines()[-1:])
    for name, version, schema, why in [("Car", "1.0.0", {"type": "array"}, "needs a higher number"), ("cpu", "9.0.0", CAR, "is a system type"),
                                       ("Boat", "1.0.0", {"type": "hull"}, "not a usable JSON Schema")]:
        text = publish(a, name, version, schema)
        check(f"`{name}` {version} is refused: {why}", why in text, text.strip().splitlines()[-1:])

    full_name = f"Car@{ident_a}"
    check("b learns of the type", wait(lambda: full_name in names(b), 10), names(b) - SYSTEM_TYPES)
    ours, theirs = a.ok("catalog.get", {"type": "Car"}), b.ok("catalog.get", {"type": "Car"})
    check("b has the same schema", theirs.get("schema") == CAR and theirs["type_hash"] == ours["type_hash"], theirs)
    check("b knows who published it", theirs.get("publisher") == ident_a)
    check("b received the type and none of a's own system types", len(b.received()) == 1, b.received())

    first = ours["type_hash"]
    publish(a, "Car", "1.1.0", {**CAR, "required": ["vin"]})
    newer = wait(lambda: b.ok("catalog.get", {"type": full_name}).get("version") == "1.1.0", 10)
    check("b gets the new version", newer, b.ok("catalog.get", {"type": full_name}).get("version"))
    check("b still finds the first by its hash", b.ok("catalog.get", {"type": first}).get("version") == "1.0.0")

    height = a.height()
    check("a restarts", a.stop() and a.start())
    check("a keeps its types", names(a) == SYSTEM_TYPES | {"Car"}, names(a) ^ SYSTEM_TYPES)
    check("a wrote no type again", a.height() == height, f"{height} -> {a.height()}")
    check("b keeps a's type while a is away", b.stop() and a.stop() and b.start() and full_name in names(b))


def write_asset(node, type_name, payload, *controls):
    path = node.home / "payload.json"
    path.write_text(json.dumps(payload))
    return node.ask("asset", "write", type_name, str(path), *controls)


def write(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    publish(a, "Car", "1.0.0", CAR)
    car = {"vin": "WVWZZZ1JZXW000001", "wheels": 4}
    for type_name, payload, why in [("Car", {"vin": "x", "wheels": 4}, "vin"), ("Car", {"wheels": 4}, "vin"),
                                    ("Bike", car, "no type 'Bike'"), ("Cpu", car, "is a system type")]:
        said = json.dumps(write_asset(a, type_name, payload))
        check(f"a {type_name} {payload} is refused", "service_error" in said and why in said, said)

    device = write_asset(a, "Car", {**car, "wheels": 3}, "--scope", "device")
    check("a writes a car for this device only", device.get("scope") == "device" and not device["placements"], device)
    private = write_asset(a, "Car", {**car, "wheels": 6}, "--privacy", "private")
    check("a writes a private car", private.get("privacy") == "private", private)
    public = write_asset(a, "Car", car, "--privacy", "public")
    check("a writes a public car", public.get("privacy") == "public", public)
    spread = public.get("placements", [])
    at_b = {"node_id": ident_b, "coordinate": b.ok("status")["coordinate"], "sent": True}
    placed = [{key: p[key] for key in at_b} for p in spread] == [at_b] * public.get("shard_count", -1)
    check("the reply says where in the matrix each shard is", placed, spread[:1])
    again = write_asset(a, "Car", car, "--privacy", "public")
    check("writing it again adds nothing", again.get("already_stored") and again["asset_id"] == public["asset_id"], again)

    check("b learns of the public car", wait(lambda: b.knows(public["asset_id"]), 10))
    check("b learns of the private one", wait(lambda: b.knows(private["asset_id"]), 10))
    check("b does not learn of the device's own", not b.knows(device["asset_id"]))
    seen = {x["asset_id"]: [x["category"], x["type"], x["privacy"], x["scope"]] for x in b.ask("asset", "list")["assets"]}
    want = ["Application", f"Car@{ident_a}", "public", "network"]
    check("b sees that the public one is a Car", seen[public["asset_id"]] == want, seen[public["asset_id"]])
    want = ["Storage", None, "private", "network"]
    check("b does not see what the private one is", seen[private["asset_id"]] == want, seen[private["asset_id"]])
    mine = {x["asset_id"]: x["scope"] for x in a.ask("asset", "list")["assets"]}
    check("a lists the device's own as such", mine[device["asset_id"]] == "device", mine[device["asset_id"]])

    read = b.ask("asset", "read", public["asset_id"])
    check("b reads the public car without an invite", read.get("payload") == car, read)
    check("b holds it to its type", read.get("fits_type") is True and read["type"] == f"Car@{ident_a}", read)
    printed = b.ask("fetch", public["asset_id"])
    check("`fetch` without a file prints the asset, and only that", printed.get("payload") == car, printed)
    refused = json.dumps(b.ask("asset", "read", private["asset_id"]))
    check("b cannot read the private one yet", "is private" in refused and ident_a in refused, refused)
    refused = json.dumps(a.ask("share", "send", device["asset_id"], "--with", ident_b))
    check("a cannot share the device's own", "not on the network" in refused, refused)

    a.ask("share", "send", private["asset_id"], "--with", ident_b)
    invites = wait(lambda: b.ok("share.inbox")["invites"], 5)
    b.rpc("share.accept", {"invite_id": invites[0]["invite_id"]}) if invites else None
    read = b.ask("asset", "read", private["asset_id"])
    check("b reads the private car once it is shared", read.get("payload", {}).get("wheels") == 6 and read["fits_type"], read)

    late = write_asset(a, "Car", {**car, "wheels": 5}, "--privacy", "public")
    check("b learns of another", wait(lambda: b.knows(late["asset_id"]), 10))
    check("a stops", a.stop())
    read = b.ask("asset", "read", late["asset_id"])
    check("b reads it while its owner is away", read.get("payload", {}).get("wheels") == 5, read)


def peers(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    at = {name: f"[{ADDR[name]}]:{PORT}" for name in ADDR}
    gone = a.ask("peer", "disconnect", ident_b)
    check("a disconnects from b", gone.get("was_connected") is True, gone)
    check("both see it", wait(lambda: a.peers() == 0 and b.peers() == 0, 5), f"a={a.peers()} b={b.peers()}")
    secret, want = gate.store(a, 20_000, alone=True)
    quiet = [(a.peers(), b.peers()) for _ in range(16) if not time.sleep(0.5)]
    check("b, which keeps dialling, is not let in", set(quiet) == {(0, 0)}, set(quiet))
    refused = json.dumps(b.ask("peer", "connect", at["a"]))
    check("nor when its user asks", "not connected" in refused, refused)
    check("a restarts", a.stop() and a.start())
    check("a still knows whom it dropped", a.ask("peer", "list").get("dropped") == [ident_b])
    time.sleep(3)
    check("b learned nothing of what a stored", a.peers() == 0 and not b.knows(secret))

    wrong = json.dumps(a.ask("peer", "connect", at["b"], "--node-id", ident_a))
    check("a refuses a node that is not the one named", f"is {ident_b}, not {ident_a}" in wrong, wrong)
    check("which leaves b dropped", a.ask("peer", "list").get("dropped") == [ident_b])
    back = a.ask("peer", "connect", at["b"], "--node-id", ident_b)
    check("a connects to b again", back.get("node_id") == ident_b, back)
    check("b learns of the asset now", wait(lambda: b.knows(secret), 10))
    check("a lists b, and nobody as dropped", [p["node_id"] for p in a.ask("peer", "list")["peers"]] == [ident_b]
          and a.ask("peer", "list")["dropped"] == [])
    check("the link is kept: b restarts and is back", b.stop() and b.start() and wait(lambda: a.peers() == 1, 15))
    a.ask("peer", "disconnect", ident_b)
    b.ask("peer", "disconnect", ident_a)
    refused = json.dumps(a.ask("peer", "connect", at["b"]))
    check("each disconnects from the other: a alone does not get b back, and is told why", "have to connect to it again" in refused, refused)
    back = b.ask("peer", "connect", at["a"])
    check("but both do", back.get("node_id") == ident_a and wait(lambda: a.peers() == 1, 5), back)
    c = gate.node("c", ["none"])
    check("a third node starts", c.start())
    joined = c.ask("peer", "connect", at["a"])
    check("it joins while everything runs", joined.get("node_id") == ident_a and wait(lambda: a.peers() == 2, 5), joined)
    check("and learns of the asset", wait(lambda: c.knows(secret), 10))
    check("it restarts, and nobody has to connect it again", c.stop() and c.start() and wait(lambda: c.peers() == 1, 10))
    b.stop()
    away = json.dumps(c.ask("peer", "connect", at["b"]))
    calling = c.ask("peer", "list").get("calling")
    check("it calls b, which is off: that is an error, and c goes on calling", "no answer" in away and "goes on calling" in away
          and calling == [{"address": at["b"], "node_id": None}], (away, calling))
    check("once b is back they are linked", b.start() and wait(lambda: ident_b in str(c.ask("peer", "list")["peers"]), 45)
          and wait(lambda: c.ask("peer", "list")["calling"] == [], 5), c.ask("peer", "list"))
    check("and c calls b, and nobody else at that address", wait(lambda: ident_b in (c.home / "data" / "called_peers.json").read_text(), 5))
    gone = c.ask("peer", "disconnect", at["b"])
    check("c lets b go by its address", gone.get("node_id") == ident_b and gone.get("was_connected") is True, gone)
    check("and has forgotten it after a restart", c.stop() and c.start() and wait(lambda: c.peers() == 1, 10)
          and c.ask("peer", "list")["calling"] == [] and ident_b not in str(c.ask("peer", "list")["peers"]), c.ask("peer", "list"))


def sdk(gate):
    """The SDK's examples, which check every reply they get, against two nodes."""
    a, b, up = gate.pair()
    if not up:
        return
    for name, args in [("vehicle", [f"[{ADDR['b']}]:{PORT}"]), ("tour", [])]:
        program = [str(gate.binary.parent / "examples" / name), str(a.sock), str(b.sock), *args]
        run = subprocess.run(program, env=a.env, capture_output=True, text=True, timeout=60)
        print(run.stdout, end="")
        check(f"the {name} example runs to its end", run.returncode == 0, run.stderr.strip()[-300:])
