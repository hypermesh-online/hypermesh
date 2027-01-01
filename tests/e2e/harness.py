# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""What the gate's scenarios are written with: daemons, checks and waiting."""
import hashlib
import json
import os
import pathlib
import shutil
import signal
import socket
import subprocess
import sys
import time

from hosts import Here

ADDR = {"a": "fd00:be7a::1", "b": "fd00:be7a::2", "c": "fd00:be7a::3", "d": "fd00:be7a::4"}
HOMES = [f"fd00:be7a:0:{i}::1" for i in range(1, 5)]  # Of strangers, each a network of its own.
ADDR |= {name: f"fd00:be7a::1:{i}" for i, name in enumerate(["z", *(f"n{i}" for i in range(9))])}
PORT = 9292
# All that our programs get of this environment. The second is set when lines are counted (scripts/coverage.py).
PASSED_ON = {name: os.environ[name] for name in ("PATH", "LLVM_PROFILE_FILE") if name in os.environ}
ALPN = "stoq/1.0"
T0 = time.time()
results = []


def check(name, ok, detail=""):
    results.append(bool(ok))
    note = f"  -- {str(detail)[:300]}" if detail != "" else ""
    print(f"{time.time() - T0:5.1f}s {'PASS' if ok else 'FAIL'}  {name}{note}", flush=True)
    return bool(ok)


def wait(pred, secs, every=0.3):
    end = time.time() + secs
    while time.time() < end:
        value = pred()
        if value:
            return value
        time.sleep(every)
    return pred()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Node:
    def __init__(self, gate, name, peers):
        self.name, self.host = name, gate.host(name)
        self.home, self.log = self.host.path(name), gate.work / f"{name}.log"
        self.home.mkdir(parents=True)
        self.sock = self.host.socket(self.home / "ctl.sock")
        self.env = PASSED_ON | {"HOME": str(self.home), "HYPERMESH_SOCK": str(self.home / "ctl.sock"),
                                "HYPERMESH_PUBLIC_SOCK": str(self.home / "public.sock"),
                                "TMPDIR": str(self.host.work)}
        self.base = [str(self.host.programs / gate.program), "--data-dir", str(self.home / "data"), "-s", str(PORT),
                     "--network-id", "beta-gate", "--stoq-bind-address", ADDR[name]]
        for peer in peers:
            self.base += ["-b", f"[{ADDR[peer]}]:{PORT}" if peer in ADDR else peer]
        self.mode, self.proc = gate.mode, None

    def launch(self):
        self.proc = self.host.popen(self.base + ["connect", self.mode, "--foreground"], self.env, self.log)

    def ready(self, secs):
        end = time.time() + secs
        while time.time() < end and self.proc.poll() is None:
            try:
                if self.rpc("ping").get("result") == "pong":
                    return True
            except (OSError, ValueError):
                time.sleep(0.2)
        return False

    def start(self, secs=12):
        self.launch()
        return self.ready(secs)

    def is_confined(self):
        """Whether each of its threads has given up what it does not need (node/src/confine.rs)."""
        threads = [task.read_text() for task in pathlib.Path(f"/proc/{self.proc.pid}/task").glob("*/status")]
        return threads and all("NoNewPrivs:\t1" in t and "Seccomp:\t2" in t for t in threads) \
            and "This node is confined to" in self.log.read_text(errors="replace")

    def stop(self):
        if not self.proc or self.proc.poll() is not None:
            return True
        self.proc.send_signal(signal.SIGTERM)
        try:
            self.proc.wait(10)
            return True
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
            return False

    def kill(self):
        self.proc.kill()
        self.proc.wait()

    def rpc(self, method, params=None, file=None):
        """What the node answers. The bytes of `file` go after the request."""
        request = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}}
        if file is not None:
            request["bytes"] = len(file)
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(35)
            s.connect(str(self.sock))
            s.sendall(json.dumps(request).encode() + b"\n" + (file or b""))
            return json.loads(s.makefile("rb").readline())

    def put(self, path, **controls):
        """Store a file as the command does, and return the node's whole answer."""
        return self.rpc("store", {"name": path.name} | controls, path.read_bytes())

    def ok(self, method, params=None):
        return self.rpc(method, params).get("result", {})

    def cli(self, *args):
        """What a command prints: its answer, then its log and errors."""
        run = self.host.run(self.base + list(args), self.env, 45)
        return run.stdout + run.stderr

    def ask(self, *args):
        """A command's JSON answer, or {} with what it printed under "said"."""
        run = self.host.run(self.base + ["--json", *args], self.env, 45)
        try:
            return json.loads(run.stdout)
        except ValueError:
            return {"said": (run.stdout + run.stderr).strip()[-300:]}

    def peers(self):
        return self.ok("status")["peers"]

    def height(self):
        return self.ok("status")["chain_height"]

    def knows(self, asset):
        return asset in json.dumps(self.ok("asset.list"))

    def received(self):
        """The assets this node knows only because a peer presented them."""
        return {a["asset_id"] for a in self.ok("asset.list")["assets"] if a["received"]}

    def fetches(self, asset, want, tag):
        """`hypermesh fetch` writes the original bytes. Returns (ok, detail)."""
        out = self.home / f"fetched-{tag}"
        text = self.cli("fetch", asset, "-o", str(out))
        if out.exists():
            return sha(out) == want, "bytes identical" if sha(out) == want else "BYTES DIFFER"
        return False, (text.strip().splitlines() or ["no output"])[-1]


def throwaway(folder):
    """An empty folder for a test, in place of one that an earlier test left. Nothing else is ever deleted."""
    mark = folder / ".left-by-a-test"
    if folder.exists() and any(folder.iterdir()) and not mark.exists():
        sys.exit(f"{folder} is not empty, and no test made it: name another folder")
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    mark.touch()


class Gate:
    """`hosts` says where nodes run, by name (None is here); without it all run here, on addresses added to lo."""

    def __init__(self, binary, work, mode, hosts=None):
        self.binary, self.work, self.mode, self.nodes = pathlib.Path(binary).resolve(), pathlib.Path(work), mode, []
        self.program, self.hosts = self.binary.name, hosts
        throwaway(self.work)
        self.here = Here(self.binary.parent, self.work)
        for addr in [] if hosts else [*ADDR.values(), *HOMES]:
            subprocess.run(["ip", "-6", "addr", "add", f"{addr}/128", "dev", "lo", "nodad"], check=True)

    def host(self, name):
        return self.hosts and self.hosts[name] or self.here

    def node(self, name, peers):
        self.nodes.append(Node(self, name, peers))
        return self.nodes[-1]

    def pair(self):
        a, b = self.node("a", ["none"]), self.node("b", ["a"])
        up = check("node a starts", a.start()) and check("node b starts and dials a", b.start())
        if up:
            seen = wait(lambda: a.peers() >= 1 and b.peers() >= 1, 8)
            up = check("both nodes report a connected peer", seen, f"a={a.peers()} b={b.peers()}")
        return a, b, up

    def store(self, node, size, alone=False, **controls):
        path = node.home / f"{size}.bin"
        path.write_bytes(os.urandom(size))
        reply = node.put(path, **controls)
        asset = reply.get("result", {}).get("asset_id", "")
        spread = reply.get("result", {}).get("distributed") or {}
        check(f"store {size} bytes on {node.name}", asset, reply.get("error") or "")
        if not alone:
            check(f"the {size}-byte asset's shards reach the peer", spread.get("sent", 0) > 0, spread)
        return asset, sha(path)

    def finish(self):
        confined = {n.name: n.is_confined() for n in self.nodes if isinstance(n.host, Here) and n.proc and n.proc.poll() is None}
        if confined:
            check("every node has given up its other rights on its machine", all(confined.values()), confined)
        for n in self.nodes:
            if n.proc and n.proc.poll() is None:
                n.proc.send_signal(signal.SIGTERM)
        clean = {n.name: n.stop() for n in self.nodes}
        panics = {n.name: n.log.read_text(errors="replace").count("panicked at") for n in self.nodes if n.log.exists()}
        check("every node stops on SIGTERM", all(clean.values()), clean)
        check("no panic in any node log", not any(panics.values()), panics)
