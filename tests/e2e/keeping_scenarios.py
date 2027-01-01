# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Who keeps the shards of an asset, and what happens when one of them no longer does."""
import time

from harness import check, sha, wait
from lend_scenario import lent_bytes, store

GONE = 6


def configure(node, key, value):
    said = node.cli("config", "set", key, value)
    check(f"{node.name}: {key} = {value}", f"Set {key}" in said, "" if f"Set {key}" in said else said.strip()[-200:])


def keepers(node, asset):
    """Who keeps each of the asset's shards, as its owner knows it; None for a shard nobody keeps."""
    known = node.ok("asset.info", {"asset_id": asset}).get("entries", [{}])[0]
    return [shard["holder"] for shard in known.get("shards_kept_by", [])]


def files(node, asset):
    """The asset's shards in the folder of what the node keeps for others."""
    wanted = set(asset["shard_hashes"])
    return [f for folder in (node.home / "data").glob("*/shards") for f in folder.iterdir() if f.name in wanted]


def departed(gate):
    """One peer that keeps shards is gone, another loses some, and then the owner is gone."""
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a"])
    d = gate.node("d", ["a", "b", "c"])
    configure(a, "network.gone_after", f"{GONE}s")
    configure(d, "lend.storage", "0")
    for node in (b, c):
        configure(node, "lend.keep", "40s")  # Longer than a may wait for the answer of one that was killed.
    if not check("a starts", a.start()):
        return
    early = store(a, 20_000)
    check("alone, a stores an asset that nobody else keeps", keepers(a, early["asset_id"]) == [None] * 6, keepers(a, early["asset_id"]))
    if not check("three others start", all(node.start() for node in (b, c, d))):
        return
    if not check("a is linked to the others, and d to all", wait(lambda: (a.peers(), d.peers()) == (3, 3), 15), (a.peers(), d.peers())):
        return
    names = {node.ok("status")["node_id"]: node for node in (b, c)}
    check("then its shards go to them", wait(lambda: set(keepers(a, early["asset_id"])) <= set(names), 15), keepers(a, early["asset_id"]))
    asset = store(a, 36_000)
    ident, original = asset["asset_id"], sha(a.home / "file-36000.bin")
    check("d learns of the asset", wait(lambda: d.knows(ident), 10))
    held = {name: len(files(node, asset)) for name, node in names.items()}
    check("b and c have its 6 shards", sum(held.values()) == 6, held)
    check("and a knows which", {name: keepers(a, ident).count(name) for name in names} == held, keepers(a, ident))

    most = max(held, key=held.get)
    lost = names.pop(most)
    rest, left = next(iter(names.items()))
    lost.kill()
    check("the one that has most is killed: after a while the other has all",
          wait(lambda: len(files(left, asset)) == 6, GONE + 25), len(files(left, asset)))
    of_both = lambda: keepers(a, ident) + keepers(a, early["asset_id"])
    check("and a knows it", wait(lambda: of_both() == [rest] * 12, 3), of_both())

    configure(lost, "lend.keep", "1h")
    check("the killed one returns", lost.start())
    check("and gives back what is no longer with it", wait(lambda: lent_bytes(lost) == 0, 40),
          (lent_bytes(lost), [name == most for name in keepers(a, early["asset_id"])]))

    content = {f.name: f.read_bytes() for f in files(left, asset)}
    spoilt, missing = files(left, asset)[:2]
    spoilt.write_bytes(bytes(len(content[spoilt.name])))
    missing.unlink()

    def intact():
        at = {rest: files(left, asset), most: files(lost, asset)}
        kept = zip(asset["shard_hashes"], keepers(a, ident))
        return sum(content[name] in [f.read_bytes() for f in at.get(node, []) if f.name == name] for name, node in kept)
    check("one of its files is lost and one spoilt: a notices, and has all 6 kept again", wait(lambda: intact() == 6, 30), intact())

    a.kill()
    lost.kill()
    began = time.time()
    check("the owner and one keeper are killed: d still gets the asset", *d.fetches(ident, original, "departed"))
    took = time.time() - began
    check("within 15 s", took < 15, f"{took:.1f}s")
    check("nothing is kept for long for an owner that does not ask any more", wait(lambda: lent_bytes(left) == 0, 60), lent_bytes(left))


def parted(gate):
    """A peer that the user disconnects from is not counted on any longer."""
    a, b, c = gate.node("a", ["none"]), gate.node("b", ["a"]), gate.node("c", ["a"])
    configure(a, "network.gone_after", "8s")
    if not check("a and b start", a.start() and b.start() and wait(lambda: a.peers() == 1, 15)):
        return
    ident_b = b.ok("status")["node_id"]
    asset = store(a, 36_000)["asset_id"]
    check("b keeps all shards", keepers(a, asset) == [ident_b] * 6, keepers(a, asset))
    check("a peer that is all there is stays counted on while it is away", b.stop() and time.sleep(12) is None
          and keepers(a, asset) == [ident_b] * 6, keepers(a, asset))
    check("b is back, and c comes", b.start() and c.start() and wait(lambda: a.peers() == 2, 20), a.peers())
    ident_c = c.ok("status")["node_id"]
    a.cli("peer", "disconnect", ident_b)
    check("a disconnects from b: c has them now", wait(lambda: keepers(a, asset) == [ident_c] * 6, 15), keepers(a, asset))


def crowd(gate):
    """An asset that one of many peers has is found, whichever it is."""
    count = 9
    crowd = [gate.node(f"n{i}", ["none"]) for i in range(count)]
    z = gate.node("z", [node.name for node in crowd])
    configure(z, "lend.storage", "0")
    for node in crowd:
        node.launch()
    if not check(f"{count} nodes start", all(node.ready(20) for node in crowd)):
        return
    assets = [store(node, 30_000 + i) for i, node in enumerate(crowd)]
    check("each stores an asset", all(asset.get("asset_id") for asset in assets))
    if not check("another is linked to all of them", z.start(20) and wait(lambda: z.peers() == count, 20), z.peers()):
        return
    check("and learns of the assets", wait(lambda: all(z.knows(asset["asset_id"]) for asset in assets), 20))
    fetched = [z.fetches(asset["asset_id"], sha(node.home / f"file-{30_000 + i}.bin"), i)
               for i, (asset, node) in enumerate(zip(assets, crowd))]
    check("it fetches every one of them", all(ok for ok, _ in fetched), [said for ok, said in fetched if not ok][:2])
    kept = keepers(z, store(z, 36_000)["asset_id"])
    check("nobody keeps more than 2 of the 6 shards of its own: 4 are left without any one peer",
          len(kept) == 6 and None not in kept and max(map(kept.count, kept)) <= 2, kept)


def secret(gate):
    """What a private asset is does not show in its id."""
    a, b, up = gate.pair()
    if not up:
        return
    guess = b"a file that somebody might guess\n" * 100
    stored = {}
    for node, privacy in [(a, "private"), (b, "public")]:
        path = node.home / "guessed.txt"
        path.write_bytes(guess)
        stored[node] = node.put(path, privacy=privacy).get("result", {})
    ours, theirs = stored[a]["asset_id"], stored[b]["asset_id"]
    check("a learns of b's public one, and b not of a's private one", wait(lambda: a.knows(theirs), 10) and not b.knows(ours))
    check("its id is not what the same content has as a public asset", ours != theirs, (ours, theirs))
    again = a.put(a.home / "guessed.txt", privacy="private").get("result", {})
    check("a finds it again when it stores the same", again.get("already_stored") and again["asset_id"] == ours, again)
    public = a.put(a.home / "guessed.txt", privacy="public")
    check("a does not make it public by mistake", "already stored as private" in str(public.get("error")), public)
    said = a.cli("share", "send", ours, "--with", b.ok("status")["node_id"])
    invites = wait(lambda: b.ok("share.inbox")["invites"], 5)
    if check("a shares it with b", '"delivered": true' in said and invites, said.strip()[-200:]):
        b.rpc("share.accept", {"invite_id": invites[0]["invite_id"]})
        check("who opens it", *b.fetches(ours, sha(a.home / "guessed.txt"), "secret"))
