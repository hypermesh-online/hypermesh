"""A private asset is nobody's business: who has no permission does not learn that there is one.

    o --- m --- r        o stores. m is a reflector, and k a peer. Both keep shards of o's.
     \\   |              r is linked to m alone once o has shared with it.
       - k
"""
import os
import re

from harness import ADDR, check, sha, wait

ADDR.update({name: f"fd00:be7a::3:{i}" for i, name in enumerate("okmr")})


def store(node, name, size, privacy="private"):
    path = node.home / name
    path.write_bytes(os.urandom(size))
    return node.put(path, privacy=privacy).get("result", {}), sha(path)


def traces(node, asset):
    """The files of a node, its log too, that an asset or a shard names or is named in, in any way the node writes an id."""
    raw = bytes.fromhex(asset)
    numbers = rb"\[\s*" + rb",\s*".join(str(byte).encode() for byte in raw) + rb",?\s*\]"
    forms = re.compile(b"|".join([asset.encode(), re.escape(raw), numbers]))
    files = [path for path in (node.home / "data").rglob("*") if path.is_file()] + [node.log]
    return [path.name for path in files if forms.search(path.name.encode() + b"\n" + path.read_bytes())]


def kept(node):
    return sorted(path.stat().st_size for path in (node.home / "data").rglob("*")
                  if path.is_file() and re.fullmatch(r"[0-9a-f]{64}", path.name))


def knows_nothing(node, assets):
    found = {asset[:8]: traces(node, asset) for asset in assets if traces(node, asset)}
    return not found and not any(node.knows(asset) for asset in assets), found


def unseen(gate):
    o, k, m, r = gate.node("o", ["m", "k"]), gate.node("k", ["m"]), gate.node("m", ["none"]), gate.node("r", ["m", "o"])
    m.base.append("--reflector")
    if not check("four nodes start", all(node.start(30) for node in (m, k, o, r))):
        return
    check("they are linked", wait(lambda: (o.peers(), m.peers(), r.peers()) == (3, 3, 2), 30), (o.peers(), m.peers(), r.peers()))
    small, small_sha = store(o, "small", 100)
    large, _ = store(o, "large", 12_000)
    ids = [small["asset_id"], large["asset_id"]]
    check("o stores two private files, and others keep their shards", small["distributed"]["sent"] == 6 and large["distributed"]["sent"] == 6, small)
    sizes = kept(k) + kept(m)
    check("the shards that were kept do not say which file is the larger", sizes and len(set(sizes)) == 1, sizes)
    ids_of = {node.ok("status")["node_id"]: node for node in (k, m, r)}
    shards = [shard for asset in ids for shard in o.ok("asset.info", {"asset_id": asset})["entries"][-1]["shards_kept_by"]]
    at_home = [shard for shard in shards if traces(ids_of[shard["holder"]], shard["shard"])]
    elsewhere = [(node.name, shard["shard"]) for shard in shards for ident, node in ids_of.items()
                 if ident != shard["holder"] and traces(node, shard["shard"])]
    check("each shard is named only where it is kept", len(at_home) == len(shards) == 12 and not elsewhere, (len(at_home), elsewhere))
    public = store(o, "public", 12_000, "public")[0]["asset_id"]
    check("all hear of a public one", wait(lambda: all(node.knows(public) for node in (k, m, r)), 15))
    for node in (k, m, r):
        check(f"{node.name} knows nothing of the private ones: no list, file or log line names them", *knows_nothing(node, ids))
    said = [k.rpc("fetch", {"asset_id": asset}).get("error", {}) for asset in (ids[0], "ab" * 32)]
    check("who asks for one is told what it is told of one that does not exist",
          said[0].get("code") == said[1].get("code") and said[0]["message"].replace(ids[0], "") == said[1]["message"].replace("ab" * 32, ""), said)

    ident_r, ident_o = r.ok("status")["node_id"], o.ok("status")["node_id"]
    o.ask("share", "send", ids[0], "--with", ident_r)
    invites = wait(lambda: r.ok("share.inbox")["invites"], 8)
    accepted = invites and r.rpc("share.accept", {"invite_id": invites[0]["invite_id"]})
    check("r accepts one", "result" in (accepted or {}), accepted)
    listed = {asset["asset_id"]: asset for asset in r.ok("asset.list")["assets"]}.get(ids[0], {})
    check("and sees whose it is", listed.get("owner") == ident_o and listed.get("privacy") == "private", listed)
    check("but nothing of the other", *knows_nothing(r, ids[1:]))
    o.stop()
    check("o is gone: r is linked to the reflector alone", wait(lambda: r.peers() == 1, 40), r.peers())
    check("and opens what was shared with it", *r.fetches(ids[0], small_sha, "shared"))
    check("also after a restart", r.stop() and r.start(30) and r.knows(ids[0]) and r.fetches(ids[0], small_sha, "again")[0])
    for node in (k, m):
        check(f"{node.name} still knows nothing", *knows_nothing(node, ids))
