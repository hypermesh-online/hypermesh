"""What a node gets that is linked to nobody but a reflector.

    o ---+--- p, q        o stores. a is a reflector, linked to o, p and q.
         a --- r          r is linked to a alone, and s to r, which is a reflector too.
               s
"""
import os
import signal
import time

from harness import ADDR, check, sha, wait

ADDR.update({name: f"fd00:be7a::2:{i}" for i, name in enumerate("opqrs")})
SIZES = [1, 900, 40_000, 40_001, 3_000_000]


def store(node, size):
    path = node.home / f"file-{size}"
    path.write_bytes(os.urandom(size))
    return node.put(path, privacy="public")["result"]["asset_id"], sha(path)


def opens(node, asset, want, tag):
    began = time.time()
    good, detail = node.fetches(asset, want, tag)
    return good, time.time() - began, detail


def through(gate):
    a, r = gate.node("a", ["none"]), gate.node("r", ["a"])
    p, q, o, s = gate.node("p", ["a"]), gate.node("q", ["a"]), gate.node("o", ["a", "p", "q"]), gate.node("s", ["r"])
    for reflector in (a, r):
        reflector.base.append("--reflector")
    if not check("six nodes start", all([node.start(30) for node in (a, p, q, o, r, s)])):
        return
    check("o is linked to three nodes, r to two, s to one",
          wait(lambda: (o.peers(), r.peers(), s.peers()) == (3, 2, 1), 30), (o.peers(), r.peers(), s.peers()))
    files = [store(o, size) for size in SIZES + SIZES[1:3]]
    known = {asset for asset, _ in files}
    check("r and s hear of all that o stored", wait(lambda: known <= r.received() and known <= s.received(), 30))
    got = [opens(r, *file, f"r{i}") for i, file in enumerate(files[:-2])]
    check("r opens it through the reflector", all(good for good, *_ in got), got)
    check("and has not waited for it", max(took for _, took, _ in got) < 3, [round(took, 2) for _, took, _ in got])
    later = [store(o, 5_000) for _ in range(6)]
    check("s hears of more", wait(lambda: {asset for asset, _ in later} <= s.received(), 30))
    got = [opens(s, *file, f"s{i}") for i, file in enumerate(later[:2])]
    check("s opens it through two reflectors", all(good for good, *_ in got), got)
    q.proc.send_signal(signal.SIGSTOP)
    good, took, detail = opens(r, *later[2], "frozen")
    check("one frozen holder does not keep it from r", good and took < 5, (round(took, 1), detail))
    q.proc.send_signal(signal.SIGCONT)
    o.stop()
    check("a and r notice that o is gone", wait(lambda: a.peers() == 3, 40), a.peers())
    got = [opens(node, *file, f"gone{i}") for i, (node, file) in enumerate(zip((r, s, r), later[3:]))]
    check("without its owner it opens too", all(good for good, *_ in got), got)
    began = time.time()
    unknown = r.rpc("fetch", {"asset_id": "ab" * 32})
    check("what nobody has is refused at once", "error" in unknown and time.time() - began < 3, unknown)
