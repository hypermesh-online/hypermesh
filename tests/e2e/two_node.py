#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""The beta gate: real `hypermesh` daemons in one isolated IPv6 namespace, doing what a user does.

usage: two_node.py <hypermesh-binary> <workdir> <private|public> <scenario>

startup  two nodes list each other as peers and start together (docs/guides/PRIVATE_NETWORK.md)
transport  OpenSSL, as an outsider, connects with the hybrid post-quantum key exchange and no other
silent   callers that never finish what they began do not keep a node from its peers
hostile  a linked peer sends malformed messages of every type, and the node carries on
garbled  two peers do all that a node does, and some of their messages arrive damaged
odd      a peer signs assets, messages and invites with one odd value in each
greedy   a linked peer sends more than its share of whatever a node keeps
stalled  160 linked peers from four homes stop in the middle of what they ask for or send
slow     a line of 40 KB a second between two nodes
lossy    a line that loses one packet in 80
anonymous  an anonymous node reports nothing to its peers, not even its assets
share    store, fetch, share, message and dns between two connected nodes
keys     a shared asset's key is handed over, expires, is renewed, and is refused once revoked
sync     a connected peer and a late joiner both learn of a stored asset, and of nothing private
absent   an asset outlives its owner's presence: a peer serves it, even after its own restart
restart  a node keeps its chain, assets, messages, invites and names across a restart and is reconnected to
crash    killed nodes lose nothing they had accepted, and their peers notice and find them again
offline  store and fetch without a daemon, on the files the daemon uses
clients  many commands beside a node that writes; none opens a folder that a node has open; many that store at once
storm    everybody does everything while nodes are killed, frozen and cut off, packets get lost and a disk is full
types    a node starts with the system types, holds its hardware to them, and publishes types to peers
write    typed assets, private or public, for the network or this device; b reads what it may
peers    a peer is dropped, stays out across a restart, and is connected to again
gateway  a node that knows only a gateway joins, and connects to no other node than the one it names
backends the gateway passes lookups on to TrustChain, and nothing that changes something
limits   a gateway among callers that ask for too much, and what it tells and keeps to itself
web      a browser opens the gateway's address: the page, and the same limits over TCP
lend     a node keeps for others as much as it lends, for those it lends to, and tells the rest
gone     shards that a crashed or unwilling peer does not take go to another, without delay
leaving  somebody far away stores something and leaves at once; the next one still gets it, soon
departed a peer that keeps shards is gone, another loses one, then the owner is gone: nothing is lost
homes    two people behind home routers link once both dial, and one gives the other something private
parted   a peer the user disconnects from is not counted on; one that is briefly away is
crowd    an asset is found with the one of many peers that has it
through  a node linked to nobody but a reflector opens what the others stored, also through two of them
unseen   nobody without permission learns that a private asset exists; whom it is shared with opens it
secret   the id of a private asset does not tell what it is
load     nodes tell their peers how busy they are; a full one is not asked to keep more; a gateway shows it
certificate  a node gets, checks and loses a certificate for another's asset; the log, the names
rekey    a node changes its key, also to another algorithm, and stays itself; a copy with the old key is refused
mistakes what people get wrong in their first hour gives nothing away and loses nothing
full     a node without room for more of somebody's assets says so to them
package  folders of files published by one node and installed by another, with what they need
sdk      the examples of hypermesh-sdk, built next to the binary, against two nodes
library  the C library as Python loads it (sdk/python), built next to the binary, every call to a node

Run through run.sh, which supplies the namespace. Only the shipped binary is driven. In every
scenario but `startup`, node a gets one unparsable peer entry: that brings its network up without
dialling anyone, so the other scenarios still report while `startup` fails.
"""
import json
import os
import pathlib
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))  # -I leaves it out.
from abuse_scenarios import anonymous, greedy, hostile, lossy, silent, slow, stalled  # noqa: E402
from asset_scenarios import peers, sdk, types, write  # noqa: E402
from client_scenario import clients  # noqa: E402
from storm_scenario import storm  # noqa: E402
from gateway_limits import limits  # noqa: E402
from library_scenario import library  # noqa: E402
from certificate_scenario import certificate  # noqa: E402
from garbled_scenario import garbled  # noqa: E402
from gateway_scenario import backends, gateway  # noqa: E402
from harness import ADDR, ALPN, PORT, T0, Gate, check, results, sha, wait  # noqa: E402
from homes_scenario import homes
from keeping_scenarios import crowd, departed, parted, secret  # noqa: E402
from leaving_scenario import leaving  # noqa: E402
from lend_scenario import gone, lend  # noqa: E402
from load_scenario import load  # noqa: E402
from mistakes_scenario import full, mistakes  # noqa: E402
from odd_scenario import odd  # noqa: E402
from package_scenario import package  # noqa: E402
from payment_scenario import payment  # noqa: E402
from rekey_scenario import rekey  # noqa: E402
from through_scenario import through  # noqa: E402
from unseen_scenario import unseen  # noqa: E402
from web_scenario import web  # noqa: E402


def startup(gate):
    a, b = gate.node("a", ["b"]), gate.node("b", ["a"])
    end = time.time() + 10
    a.launch()
    b.launch()
    up = [n.ready(max(0.5, end - time.time())) for n in (a, b)]
    if check("both nodes answer within 10 s of starting together", all(up), dict(zip("ab", up))):
        check("both nodes see each other", wait(lambda: a.peers() >= 1 and b.peers() >= 1, 8))
    folders = [str(a.home / folder) for folder in ("data", "data/identity")]
    modes = a.host.run(["stat", "-c", "%a", *folders], {"PATH": os.environ["PATH"]}, 10).stdout.split()
    check("no other user can open the folders with a's keys", modes == ["700"] * 2, modes)
    elsewhere = sorted(path.name for path in a.home.iterdir())
    check("a has written nothing outside its own folder", set(elsewhere) <= {"data", "ctl.sock", "public.sock"}, elsewhere)
    faulty = a.home / "faulty.toml"
    faulty.write_text("[network]\nstoq_prot = 9999\n")
    said = a.host.run([a.base[0], "--config", str(faulty), "status"], a.env, 10)
    check("a config file with a misspelt setting is refused by name", said.returncode != 0 and "stoq_prot" in said.stderr, said.stderr[-200:])
    secrets = [(n.home / "data" / "identity" / "recovery_secret").read_text().strip() for n in (a, b)]
    check("each node has a recovery secret of its own", len(set(secrets)) == 2 and all(len(s) == 64 for s in secrets))


def transport(gate):
    a = gate.node("a", ["none"])
    if not check("node a starts", a.start()):
        return
    usage = subprocess.run(["openssl", "s_client", "-help"], capture_output=True, text=True)
    if "-quic" not in usage.stdout + usage.stderr:
        print("SKIP  this openssl has no QUIC client; 3.5 or later is needed", flush=True)
        return

    def connects(groups):
        run = gate.host("b").run(["openssl", "s_client", "-quic", "-alpn", ALPN, "-groups", groups, "-connect",
                                  f"[{ADDR['a']}]:{PORT}"], {"PATH": os.environ["PATH"]}, 20)
        return "New, TLSv1.3, Cipher is TLS_" in run.stdout

    for groups in ("X25519MLKEM768", "X25519:X25519MLKEM768"):
        check(f"a client offering {groups} connects", connects(groups))
    refusals = lambda: a.log.read_text(errors="replace").count("NoKxGroupsInCommon")
    for groups in ("X25519", "P-256:P-384:X448", "MLKEM768"):
        before = refusals()
        refused = not connects(groups) and wait(lambda: refusals() > before, 3)
        check(f"a client offering only {groups} is refused for that reason", refused)


def share_one(a, b, asset, want, size):
    ident_a, ident_b = a.ok("identity.pubkey"), b.ok("identity.pubkey")
    text = a.cli("share", "send", asset, "--with", ident_b["node_id"])
    check(f"`share send` of {size} bytes is accepted by the CLI", '"delivered": true' in text, text.strip().splitlines()[-1:])
    sent = a.rpc("share.send", {"asset_id": asset, "recipient": ident_b["node_id"]})
    signer = sent.get("result", {}).get("sender", "")
    check("the invite is signed by a's node identity", signer == ident_a["node_id"], f"{signer[:12]} vs {ident_a['node_id'][:12]}")
    invites = wait(lambda: [i for i in b.ok("share.inbox")["invites"] if i["asset_id"] == asset], 4)
    if check(f"the {size}-byte asset's invite reaches b", invites, sent.get("result", {}).get("status")):
        reply = b.rpc("share.accept", {"invite_id": invites[0]["invite_id"]})
        check("b accepts the invite", "result" in reply, reply.get("error", ""))
    check(f"b fetches the {size}-byte asset", *b.fetches(asset, want, size))


def share(gate):
    a, b, up = gate.pair()
    if not up:
        return
    stored = {size: gate.store(a, size) for size in (36_000, 3_000_000)}
    idents = [str(p.parent.relative_to(a.home)) for p in (a.home / "data").rglob("falcon_pubkey.der")]
    check("node a has one identity on disk", len(idents) == 1, idents)
    for size, (asset, want) in stored.items():
        check(f"a fetches its own {size}-byte asset", *a.fetches(asset, want, size))
    for size, (asset, want) in stored.items():
        share_one(a, b, asset, want, size)
    a.rpc("message.send", {"recipient": b.ok("status")["node_id"], "body": "hello-gate"})
    check("a message from a reaches b", wait(lambda: "hello-gate" in json.dumps(b.ok("message.inbox")), 4))
    text = a.cli("dns", "register", "gate-a", "--addr", ADDR["a"])
    check("a registered name resolves", ADDR["a"] in json.dumps(a.rpc("dns.resolve", {"name": "gate-a"})), text.strip().splitlines()[-1:])


def keys(gate):
    a, b, up = gate.pair()
    if not up:
        return
    valid, sweep = 8, 5  # Seconds a key is valid, and between two looks for expired ones.
    encrypted = gate.mode == "private"
    ident_b = b.ok("status")["node_id"]
    asset, want = gate.store(a, 36_000)
    lent = b.home / "data" / "lent_keys" / f"{asset}.json"
    a.cli("share", "send", asset, "--with", ident_b, "--valid-for", f"{valid}s")
    invites = wait(lambda: b.ok("share.inbox")["invites"], 4)
    if not check("the invite reaches b", invites):
        return
    reply = b.rpc("share.accept", {"invite_id": invites[0]["invite_id"]})
    accepted = time.time()
    check("b accepts the invite", "result" in reply, reply.get("error", ""))
    check("b holds a lent key only if the asset is encrypted", lent.exists() == encrypted)
    called = lambda node: [it["name"] for it in node.ok("asset.list")["assets"] if it["asset_id"] == asset]
    check("a and b see what the file is called", called(a) == called(b) == ["36000.bin"], (called(a), called(b)))
    listed = a.ask("share", "list").get("shares")
    want_listed = [{"asset_id": asset, "asset_name": "36000.bin", "recipient": ident_b, "encrypted": encrypted,
                    "key_valid_secs": valid if encrypted else None, "delivered": True}]
    check("a sees who may open it", listed == want_listed, listed)
    check("a leaves", a.stop())
    check("b fetches the asset while its key is valid", *b.fetches(asset, want, "valid"))
    if not encrypted:
        time.sleep(max(0, accepted + valid + 1 - time.time()))
        check("an asset without a key does not expire", *b.fetches(asset, want, "later"))
        return
    check("the key was still valid then", time.time() < accepted + valid, f"{time.time() - accepted:.1f}s")
    gone = wait(lambda: not lent.exists(), valid + sweep + 2)
    check("the key is deleted when it expires", gone, f"after {time.time() - accepted:.1f}s")
    ok, detail = b.fetches(asset, want, "expired")
    check("b cannot open the asset without its owner", not ok and "not connected" in detail, detail)

    check("a restarts", a.start())
    check("b is linked to a again", wait(lambda: a.peers() >= 1 and b.peers() >= 1, 20))
    check("b gets a new key from a and fetches", *b.fetches(asset, want, "renewed"))
    c = gate.node("c", ["a"])
    check("node c starts", c.start() and wait(lambda: c.peers() >= 1, 8))
    maps = c.home / "data" / "shard_maps"
    maps.mkdir(exist_ok=True)
    leaked = (b.home / "data" / "shard_maps" / f"{asset}.json").read_bytes()
    (maps / f"{asset}.json").write_bytes(leaked)  # The map leaks; the key must not.
    ok, detail = c.fetches(asset, want, "unshared")
    check("a refuses the key to c, which it did not share with", not ok and "not shared" in detail, detail)
    (maps / f"{asset}.json").unlink()
    time.sleep(3)  # Two rounds of what nodes tell each other.
    check("c does not know that there is such a file", called(c) == [], called(c))

    text = a.cli("share", "revoke", asset, "--with", ident_b)
    check("a revokes the share", '"revoked": true' in text, text.strip().splitlines()[-1:])
    check("then nobody may open it", a.ok("share.list") == {"count": 0, "shares": []}, a.ok("share.list"))
    check("b's last key expires", wait(lambda: not lent.exists(), valid + sweep + 2))
    ok, detail = b.fetches(asset, want, "revoked")
    check("a refuses b a new key", not ok and "not shared" in detail, detail)
    check("a still opens its own asset", *a.fetches(asset, want, "own"))
    check("b still knows the asset", b.knows(asset))


def sync(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident_b = b.ok("status")["node_id"]
    asset, _ = gate.store(a, 36_000, privacy="public")
    stored = time.time()
    # What a does with b, and what it records for itself, is not c's business.
    a.rpc("message.send", {"recipient": ident_b, "body": "for-b-only"})
    a.cli("share", "send", asset, "--with", ident_b)
    a.cli("dns", "register", "gate-a", "--addr", ADDR["a"])
    c = gate.node("c", ["a"])
    check("late joiner c starts", c.start())
    # Chains are presented every 2 s; 20 s leaves room for a loaded machine.
    left = lambda: max(0.5, 20 - (time.time() - stored))
    check("connected peer b learns of the asset", wait(lambda: b.knows(asset), left()), f"height a={a.height()} b={b.height()}")
    check("late joiner c learns of the asset", wait(lambda: c.knows(asset), left()), f"height a={a.height()} c={c.height()}")
    time.sleep(3)  # One more round: whatever else a would present has arrived by now.
    check("c learns of nothing else a recorded", c.received() == {asset}, c.received())
    check("b learns of nothing else a recorded", b.received() == {asset}, b.received())
    listed = [x for x in c.ok("asset.list")["assets"] if x["asset_id"] == asset]
    check("c knows whose asset it is", [x["owner"] for x in listed] == [a.ok("status")["node_id"]], listed)


def absent(gate):
    a, b, up = gate.pair()
    if not up:
        return
    asset, want = gate.store(a, 36_000)
    public = gate.mode == "public"
    if public:
        check("b learns of the asset", wait(lambda: b.knows(asset), 10))
    c = gate.node("c", ["a", "b"])
    check("node c starts", c.start())
    check("c is linked to a and b", wait(lambda: c.peers() >= 2, 10), c.peers())
    text = a.cli("share", "send", asset, "--with", c.ok("status")["node_id"])
    check("a shares the asset with c", '"delivered": true' in text, text.strip().splitlines()[-1:])
    invites = wait(lambda: c.ok("share.inbox")["invites"], 4)
    if check("the invite reaches c", invites):
        check("c accepts the invite", "result" in c.rpc("share.accept", {"invite_id": invites[0]["invite_id"]}))
    check("a leaves", a.stop())
    check("b stops", b.stop())
    check("b restarts", b.start())
    check("c is linked to b again", wait(lambda: b.peers() >= 1 and c.peers() >= 1, 20), f"b={b.peers()} c={c.peers()}")
    check("b knows the asset if it is public, and not that it keeps shards of a private one", b.knows(asset) == public)
    check("c fetches it from b while a is away", *c.fetches(asset, want, "absent"))
    later(b, c, gate.store(b, 20_000), gate.store(b, 21_000)[0])


def later(b, c, kept, taken_back):
    """b shares with c while c is away."""
    ident_c = c.ok("status")["node_id"]
    check("c stops", c.stop() and wait(lambda: b.peers() == 0, 20))
    sent = [b.ask("share", "send", asset, "--with", ident_c).get("status") for asset in (kept[0], taken_back)]
    check("b shares two files with c, which is away: they wait", sent == ["waiting", "waiting"], sent)
    b.ask("share", "revoke", taken_back, "--with", ident_c)
    check("b takes one back, and starts anew", b.stop() and b.start())
    check("c comes back", c.start())
    invites = wait(lambda: c.ok("share.inbox")["invites"], 30) or []
    check("and gets the invite to the other", [invite["asset_id"] for invite in invites] == [kept[0]], invites)
    if invites:
        c.rpc("share.accept", {"invite_id": invites[0]["invite_id"]})
        check("which opens it", *c.fetches(*kept, "later"))


def restart(gate):
    a, b, up = gate.pair()
    if not up:
        return
    asset, want = gate.store(a, 36_000)
    a.cli("dns", "register", "gate-a", "--addr", ADDR["a"])
    b.rpc("message.send", {"recipient": a.ok("status")["node_id"], "body": "before-restart"})
    check("a has the message before the restart", "before-restart" in json.dumps(a.ok("message.inbox")))
    theirs, _ = gate.store(b, 20_000)
    b.cli("share", "send", theirs, "--with", a.ok("status")["node_id"])
    invited = lambda: theirs in json.dumps(a.ok("share.inbox"))
    check("a has an invite before the restart", invited())
    before = a.height()
    check("a stops on SIGTERM", a.stop())
    if check("a restarts", a.start()):
        check("a keeps its chain", a.height() >= before, f"{before} -> {a.height()}")
        check("a keeps its certificate", "Stale certificates detected" not in a.log.read_text(errors="replace"))
        check("a fetches its asset after the restart", *a.fetches(asset, want, "restart"))
        check("a keeps its messages", "before-restart" in json.dumps(a.ok("message.inbox")))
        check("a keeps its invites", invited())
        check("a keeps its names", ADDR["a"] in json.dumps(a.rpc("dns.resolve", {"name": "gate-a"})))
        check("b reconnects to a", wait(lambda: a.peers() >= 1, 15), f"peers a={a.peers()}")
    other_formats(a)


def crash(gate):
    a, b = gate.node("a", ["none"]), gate.node("b", ["a"])
    a.base.append("--debug")  # to be told of each asset that b acknowledges
    if not check("a and b start and are linked", a.start() and b.start() and wait(lambda: a.peers() == 1, 10)):
        return
    c = gate.node("c", ["b"])
    check("c starts and is linked to b", c.start() and wait(lambda: c.peers() == 1, 10), c.peers())
    asset, _ = gate.store(a, 36_000, privacy="public")
    # Looks often: b dies as soon as it has acknowledged the asset, before it could save it later.
    told = lambda: f"has the chain of asset {asset}" in a.log.read_text(errors="replace")
    known = wait(told, 10, 0.01)
    b.kill()
    check("b acknowledges an asset and is killed", known)
    check("b starts again", b.start())
    check("b still knows the asset", b.knows(asset))
    own, want = gate.store(b, 20_000, alone=True)
    b.kill()
    check("b stores its own, is killed and starts again", b.start())
    check("b still has it", *b.fetches(own, want, "own"))
    # b dials only a, so c has to notice by itself that the b it was linked to is gone.
    check("both peers are linked to b again", wait(lambda: b.peers() == 2, 60), b.peers())


def other_formats(node):
    """A node does not touch data that another version wrote."""
    height, stopped = node.height(), node.stop()
    metadata = next(iter((node.home / "data").rglob("metadata.json")))
    written = metadata.read_text()
    check("the data folder says which format it has", stopped and '"format": 1,' in written, written)
    for other, says in (('"format": 2,', "data format 2"), ("", "alpha version")):
        metadata.write_text(written.replace('"format": 1,', other))
        refused = not node.start(5) and says in node.log.read_text(errors="replace")
        check(f"data of {says} is refused", refused, node.log.read_text(errors="replace")[-250:])
    metadata.write_text(written)
    check("and nothing was lost by it", node.start() and node.height() >= height)


def offline(gate):
    a = gate.node("a", ["none"])
    path = a.home / "offline.bin"
    original = os.urandom(36_000)
    path.write_bytes(original)
    if not check("node a starts and stops", a.start() and a.stop()):
        return
    refused = [a.ask("store", str(path), *scope).get("said", "") for scope in ((), ("--scope", "network"))]
    check("a does not store for others without a daemon, and says so", all("nobody else would ever get this" in said for said in refused), refused)
    stored = a.ask("store", str(path), "--scope", "device")
    asset = stored.get("asset_id", "")
    check("a stores without a daemon", (a.home / "data" / "shard_maps" / f"{asset}.json").exists(), stored)
    check("for this device, encrypted", (stored.get("scope"), stored.get("privacy")) == ("device", "private"), stored)
    path.write_bytes(os.urandom(2_000))
    clear = a.ask("store", str(path), "--privacy", "public", "--scope", "device")
    check("in the clear when told to", clear.get("privacy") == "public", clear)
    check("and fetches that", *a.fetches(clear.get("asset_id", ""), sha(path), "clear"))
    path.write_bytes(original)
    check("a fetches it without a daemon", *a.fetches(asset, sha(path), "offline"))
    if check("node a starts", a.start()):
        check("the daemon fetches it too", *a.fetches(asset, sha(path), "daemon"))
        online, want = gate.store(a, 40_000, alone=True)
        check("a stops on SIGTERM", a.stop())
        check("an asset the daemon stored is fetched without it", *a.fetches(online, want, "after"))


SCENARIOS = {scenario.__name__: scenario for scenario in (
    startup, transport, silent, hostile, garbled, odd, greedy, stalled, slow, lossy, anonymous, share, keys, sync, absent, restart, crash, offline, clients, types, write, peers, sdk, library, gateway, backends, limits, web, lend, leaving, gone, departed, parted, homes, crowd, secret, load, certificate, rekey, mistakes, full, package, payment, storm, through, unseen)}


def main():
    binary, work, mode, name = sys.argv[1:5]
    gate = Gate(binary, work, mode)
    try:
        SCENARIOS[name](gate)
    finally:
        gate.finish()
    print(f"{sum(results)}/{len(results)} checks passed: {mode} {name}, {time.time() - T0:.0f}s")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
