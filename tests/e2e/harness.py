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

ADDR = {"a": "fd00:be7a::1", "b": "fd00:be7a::2", "c": "fd00:be7a::3"}
PORT = 9292
ALPN = "stoq/1.0"
T0 = time.time()
results = []


def check(name, ok, detail=""):
    results.append(bool(ok))
    note = f"  -- {str(detail)[:300]}" if detail != "" else ""
    print(f"{time.time() - T0:5.1f}s {'PASS' if ok else 'FAIL'}  {name}{note}", flush=True)
    return bool(ok)


def wait(pred, secs):
    end = time.time() + secs
    while time.time() < end:
        value = pred()
        if value:
            return value
        time.sleep(0.3)
    return pred()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Node:
    def __init__(self, gate, name, peers):
        self.name, self.home = name, gate.work / name
        self.sock, self.log = self.home / "ctl.sock", gate.work / f"{name}.log"
        self.home.mkdir(parents=True)
        self.env = {"HOME": str(self.home), "HYPERMESH_SOCK": str(self.sock),
                    "PATH": os.environ["PATH"], "TMPDIR": str(gate.work)}
        self.base = [str(gate.binary), "--data-dir", str(self.home / "data"), "-s", str(PORT),
                     "--network-id", "beta-gate", "--stoq-bind-address", ADDR[name]]
        for peer in peers:
            self.base += ["-b", f"[{ADDR[peer]}]:{PORT}" if peer in ADDR else peer]
        self.mode, self.proc = gate.mode, None

    def launch(self):
        self.proc = subprocess.Popen(self.base + ["connect", self.mode, "--foreground"],
                                     env=self.env, stdout=open(self.log, "ab"), stderr=subprocess.STDOUT)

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

    def rpc(self, method, params=None):
        request = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}}
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(35)
            s.connect(str(self.sock))
            s.sendall(json.dumps(request).encode() + b"\n")
            return json.loads(s.makefile("rb").readline())

    def ok(self, method, params=None):
        return self.rpc(method, params).get("result", {})

    def cli(self, *args):
        """What a command prints: its answer, then its log and errors."""
        run = subprocess.run(self.base + list(args), env=self.env, capture_output=True, text=True, timeout=45)
        return run.stdout + run.stderr

    def ask(self, *args):
        """A command's JSON answer, or {} with what it printed under "said"."""
        run = subprocess.run(self.base + ["--json", *args], env=self.env, capture_output=True, text=True, timeout=45)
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


class Gate:
    def __init__(self, binary, work, mode):
        self.binary, self.work, self.mode, self.nodes = pathlib.Path(binary).resolve(), pathlib.Path(work), mode, []
        if not str(self.work.resolve()).startswith("/usr/lib/persist/"):
            sys.exit("workdir must be a throwaway folder under /usr/lib/persist/")
        shutil.rmtree(self.work, ignore_errors=True)
        self.work.mkdir(parents=True)
        for addr in ADDR.values():
            subprocess.run(["ip", "-6", "addr", "add", f"{addr}/128", "dev", "lo", "nodad"], check=True)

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

    def store(self, node, size, alone=False):
        path = node.home / f"{size}.bin"
        path.write_bytes(os.urandom(size))
        reply = node.rpc("store", {"path": str(path)})
        asset = reply.get("result", {}).get("asset_id", "")
        spread = reply.get("result", {}).get("distributed") or {}
        check(f"store {size} bytes on {node.name}", asset, reply.get("error") or "")
        if not alone:
            check(f"the {size}-byte asset's shards reach the peer", spread.get("sent", 0) > 0, spread)
        return asset, sha(path)

    def finish(self):
        for n in self.nodes:
            if n.proc and n.proc.poll() is None:
                n.proc.send_signal(signal.SIGTERM)
        clean = {n.name: n.stop() for n in self.nodes}
        panics = {n.name: n.log.read_text(errors="replace").count("panicked at") for n in self.nodes if n.log.exists()}
        check("every node stops on SIGTERM", all(clean.values()), clean)
        check("no panic in any node log", not any(panics.values()), panics)
