# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""A node that knows nothing but the address of a gateway joins the network behind it."""
import json
import pathlib
import subprocess
import time

from harness import ADDR, PASSED_ON, PORT, check, wait


def address():
    """Asked for when needed: two_host.py says only at its start where node a is."""
    return f"[{ADDR['a']}]:8443"


class Gateway:
    """The shipped gateway beside node a, with a certificate for a's address."""

    def __init__(self, gate, node):
        self.gate, self.proc, self.log = gate, None, gate.work / "gateway.log"
        self.host = node.host
        self.cert, self.other_cert = self.certificate("server"), self.certificate("other")
        cert, key = (node.home / f"server.{kind}" for kind in ("crt", "key"))
        for path in (cert, key):
            path.write_bytes((gate.work / path.name).read_bytes())
        self.command = [str(self.host.programs / "gateway")]
        self.env = PASSED_ON | {"HOME": str(node.home), "GATEWAY_LISTEN_ADDR": address(),
                                "CERT_PATH": str(cert), "KEY_PATH": str(key), "STOQ_LISTEN_ADDR": "none",
                                "NODE_SOCKET": str(node.home / "public.sock"), "STOQ_PUBLIC_ENDPOINT": f"[{ADDR['a']}]:{PORT}"}

    def certificate(self, name):
        cert = self.gate.work / f"{name}.crt"
        an_hour_ago, tomorrow = (time.strftime("%Y%m%d%H%M%SZ", time.gmtime(time.time() + s)) for s in (-3600, 86400))
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
                        "-not_before", an_hour_ago, "-not_after", tomorrow, "-subj", f"/CN={name}", "-addext", f"subjectAltName=IP:{ADDR['a']}",
                        "-addext", "basicConstraints=critical,CA:FALSE", "-out", str(cert),
                        "-keyout", str(self.gate.work / f"{name}.key")], check=True, capture_output=True)
        return cert

    def start(self):
        self.proc = self.host.popen(self.command, self.env, self.log)
        return wait(lambda: "Gateway ready" in self.log.read_text(errors="replace"), 5)

    def stop(self):
        self.proc.terminate()
        self.proc.wait(10)
        self.log.write_text("")


def joins_through(node, cert, network=None):
    """Start the node with these options from now on, and no peer."""
    data_and_port = node.base[:node.base.index("-s") + 2]
    trusted = node.home / "gateway.crt"
    trusted.write_bytes(cert.read_bytes())
    node.base = data_and_port + ["--stoq-bind-address", ADDR[node.name], "--gateway", address(), "--gateway-cert", str(trusted)]
    if network:
        node.base += ["--network-id", network]


def refused(node, why):
    """The node does not start, and says why."""
    node.launch()
    code = node.proc.wait(20)
    said = [line for line in node.log.read_text(errors="replace").splitlines() if line.startswith("Error")][-1:]
    return code != 0 and why in "".join(said), said


def comes_back(b, ident):
    """Whoever joined through a gateway once need not name it again. Neither order of the words matters."""
    named = b.base
    start, joining = named[:named.index("--gateway")], named[named.index("--gateway"):]
    connect = lambda *options: b.host.popen([*start, "connect", b.mode, *options], b.env, b.log)
    for how, options in (("naming the gateway after `connect`", joining), ("naming no gateway", ())):
        b.stop()
        b.proc = connect(*options)
        linked = b.ready(12) and wait(lambda: [p["node_id"] for p in b.ask("peer", "list")["peers"]] == [ident], 8)
        check(f"b restarts, {how}, and is back on a's network", linked and b.ok("status")["network_id"] == "beta-gate", b.log.read_text(errors="replace")[-200:])
    b.stop()
    b.proc = connect("--gateway", "none")
    check("b starts without it when told to", b.ready(12) and not wait(b.peers, 4))
    b.stop()
    b.start()


def gateway(gate):
    a, b = gate.node("a", ["none"]), gate.node("b", [])
    way_in = Gateway(gate, a)
    joins_through(b, way_in.cert)
    if not check("the gateway starts, without the node it is for", way_in.start(), way_in.log.read_text()[-300:]):
        return
    check("b is told that no node is there", *refused(b, "503 Service Unavailable"))
    check("node a starts", a.start())
    ident = a.ok("status")["node_id"]

    joins_through(b, way_in.other_cert)
    check("b does not take the word of a gateway with another certificate", *refused(b, "certificate"))
    joins_through(b, way_in.cert, "elsewhere")
    check("nor join a network it was not asked to", *refused(b, "is on network beta-gate, not elsewhere"))

    joins_through(b, way_in.cert)
    check("b starts knowing only the gateway", b.start(), b.log.read_text(errors="replace")[-300:])
    check("b is connected to a", wait(lambda: [p["node_id"] for p in b.ask("peer", "list")["peers"]] == [ident], 8))
    check("on a's network", b.ok("status")["network_id"] == "beta-gate", b.ok("status"))
    asset, _ = gate.store(a, 20_000, privacy="public")
    check("b learns of a's assets", wait(lambda: b.knows(asset), 10))
    asset, _ = gate.store(b, 20_000, privacy="public")
    check("a learns of b's", wait(lambda: a.knows(asset), 10))
    asset, want = gate.store(b, 21_000)
    b.ask("share", "send", asset, "--with", ident)
    invites = wait(lambda: a.ok("share.inbox")["invites"], 5)
    a.rpc("share.accept", {"invite_id": invites[0]["invite_id"]}) if invites else None
    check("b shares one with a", *a.fetches(asset, want, "shared"))

    comes_back(b, ident)
    way_in.stop()
    began = time.time()
    steps = {step: bool(done()) and round(time.time() - began, 1) for step, done in (
        ("stopped", b.stop), ("started", b.start), ("linked", lambda: wait(lambda: b.peers() == 1, 8)))}
    did = all(took is not False for took in steps.values())
    check("b restarts without the gateway", did, (steps, "" if did else b.log.read_text(errors="replace")[-900:]))
    check("b stops, and a", b.stop() and a.stop())
    a.host.move(a.home / "data", a.home / "data-before")
    check("another node starts at a's address", a.start() and a.ok("status")["node_id"] != ident)
    check("b starts", b.start())
    check("b does not connect to it", not wait(lambda: b.peers() or a.peers(), 6), f"a={a.peers()} b={b.peers()}")
    said = b.log.read_text(errors="replace")
    check("and says why", f"not {ident}" in said, said[-300:])
    check("b joins once the gateway names that node, without a restart", way_in.start() and wait(lambda: b.peers() == 1, 45))
    way_in.stop()


def backends(gate):
    """The shipped TrustChain server behind the shipped gateway, asked with curl over HTTP/3."""
    way_in = Gateway(gate, gate.node("a", ["none"]))  # The node is not started: it is not what is asked for.
    way_in.env["TRUSTCHAIN_ADDR"] = "[::1]:50053"  # Where TrustChain listens unless told otherwise.

    def serve():
        return subprocess.Popen([str(gate.binary.parent / "trustchain-http3-server")], stderr=subprocess.STDOUT,
                                env=PASSED_ON | {"HOME": str(gate.work), "RUST_LOG": "info"},
                                stdout=open(gate.work / "trustchain.log", "ab"))

    trustchain = serve()

    env = PASSED_ON | {"HOME": str(gate.work), "TRUSTCHAIN_CONFIG": str(gate.work / "open.toml")}
    shipped = pathlib.Path(__file__).parents[2] / "trustchain" / "config" / "trustchain-http3.toml"
    (gate.work / "open.toml").write_text(shipped.read_text().replace('bind_address = "::1"', 'bind_address = "::"'))
    told = subprocess.run([str(gate.binary.parent / "trustchain-http3-server")], env=env, capture_output=True, text=True, timeout=10)
    check("TrustChain's web server refuses an outside address", told.returncode and "authenticates nobody" in told.stderr, told.stderr)

    def ask(path, *options):
        run = subprocess.run(["curl", "-sS", "--http3-only", "--cacert", str(way_in.cert), "-m", "10", "-w", "%{http_code}",
                              *options, f"https://{address()}{path}"], capture_output=True, text=True)
        body, code = run.stdout[:-3], run.stdout[-3:]
        return code, json.loads(body) if body.startswith("{") else body or run.stderr

    try:
        check("the gateway starts", way_in.start())
        wait(lambda: ask("/health")[1]["backends"]["trustchain"]["status"] == "up", 10)
        asked = time.time()
        code, health = ask("/health")
        up = {name for name, backend in health["backends"].items() if backend["status"] == "up"}
        check("/health says who is up", code == "200" and up == {"trustchain"}, up)
        check("and is not held up by who is down", time.time() - asked < 4, f"{time.time() - asked:.1f}s")
        code, status = ask("/api/v1/trustchain/health")
        check("a lookup reaches TrustChain", code == "200" and status["data"]["status"] == "healthy", status)
        code, found = ask("/api/v1/trustchain/ocsp", "-d", '{"serial_number": "77"}')
        check("with its body", code == "200" and found["data"]["serial_number"] == "77", found)
        code, said = ask("/api/v1/trustchain/dns/resolve", "-d", '{"domain": "trust"}')
        check("nobody answers for the node while it is away", code == "503" and "node" in said["error"], said)
        trustchain.kill()
        trustchain.wait(10)
        trustchain = serve()
        came_back = time.time()
        check("TrustChain crashes and comes back: lookups work again",
              wait(lambda: ask("/api/v1/trustchain/health")[0] == "200", 15), f"after {time.time() - came_back:.1f}s")
        for path in ("certificates/issue", "certificates/revoke", "dns/register"):
            code, said = ask(f"/api/v1/trustchain/{path}", "-d", "{}")
            check(f"nobody reaches {path} from outside", code == "403", said)
        check("the gateway is still running", way_in.proc.poll() is None and "panicked" not in way_in.log.read_text())
    finally:
        way_in.stop()
        trustchain.terminate()
        trustchain.wait(10)
