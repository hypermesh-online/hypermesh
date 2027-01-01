# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""The shipped gateway, with its shipped settings, among callers that ask for too much."""
import json
import os
import pathlib
import re
import subprocess
import time
import tomllib

from gateway_scenario import address, Gateway, joins_through
from harness import ADDR, PASSED_ON, check, wait

SHIPPED = pathlib.Path(__file__).parents[2] / "gateway" / "config" / "gateway.toml"
FLOOD, SAME_HOME, STRANGER = "fd00:bad::1", "fd00:bad::2", "fd00:cafe::1"
LOOKUP = "/api/v1/trustchain/dns/resolve"


def shipped_settings(way_in, node, **limits):
    """The gateway runs on the file that is installed with it, with this test's places in it."""
    ours = {"listen_addr": address(), "node_socket": str(node.home / "public.sock"), "cert_path": way_in.env["CERT_PATH"],
            "key_path": way_in.env["KEY_PATH"], "stoq_public_endpoint": way_in.env["STOQ_PUBLIC_ENDPOINT"], **limits}
    text = SHIPPED.read_text()
    for key, value in ours.items():
        text = re.sub(rf"(?m)^{key} = [^#\n]*", f"{key} = {json.dumps(value)} ", text)
    file = way_in.gate.work / "gateway.toml"
    file.write_text(text)
    way_in.command = [str(way_in.host.programs / "gateway"), "--config", str(file)]
    way_in.env = {key: way_in.env[key] for key in (*PASSED_ON, "HOME")}


class Callers:
    """curl, and the crowd example, each from an address of its own."""

    def __init__(self, way_in):
        self.way_in, self.programs = way_in, way_in.gate.binary.parent
        for address in (FLOOD, SAME_HOME, STRANGER):
            subprocess.run(["ip", "-6", "addr", "add", f"{address}/128", "dev", "lo", "nodad"], check=True)

    def curl(self, source, path, *options, wait_for=True):
        run = subprocess.Popen(["curl", "-sS", "--http3-only", "--interface", source, "--cacert", str(self.way_in.cert),
                                "-m", "20", *options, f"https://{address()}{path}"], stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True)
        return run.communicate()[0] if wait_for else run

    def code(self, source, path, *options):
        return self.curl(source, path, "-o", "/dev/null", "-w", "%{http_code}", *options)[-3:]

    def answer(self, source, path):
        said = self.curl(source, path, "-w", "%{http_code}")
        return said[-3:], said[:-3]

    def flood(self, source, path, count):
        """All at once, a hundred at a time over one connection."""
        return self.curl(source, f"{path}?[1-{count}]", "-Z", "--parallel-max", "100", "-o", "/dev/null",
                         "-w", "%{http_code}\\n", wait_for=False)

    def crowd(self, source, count, how):
        return subprocess.Popen([str(self.programs / "examples" / "crowd"), source, address(), str(count), how],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def one_home(callers):
    """Two addresses of one home, both asking without end, share what one home may have."""
    may = tomllib.loads(SHIPPED.read_text())["limits"]
    began = time.time()
    floods = [callers.flood(source, "/health", 500) for source in (FLOOD, SAME_HOME)]
    served = [flood.communicate()[0].split().count("200") for flood in floods]
    most = may["burst"] + may["requests_per_second"] * (time.time() - began) + 1
    check("a second address of the same home is not another caller", may["burst"] <= sum(served) <= most,
          f"served {served}, {most:.0f} at most")


def too_many_requests(callers, a, b):
    flood = callers.flood(FLOOD, "/health", 3000)
    time.sleep(0.5)
    others = [callers.code(STRANGER, "/health") for _ in range(4)]
    check("while one address asks without end, another is served", others == ["200"] * 4, others)
    joins_through(b, callers.way_in.cert)
    check("a node still joins", b.start() and wait(lambda: a.peers() == 1, 8), b.log.read_text(errors="replace")[-300:])
    codes = flood.communicate()[0].split()
    check("most of the flood is refused", codes.count("429") > 2000 and "200" in codes,
          {code: codes.count(code) for code in set(codes)})
    said = callers.curl(FLOOD, "/health", "-D", "-", "-o", "/dev/null", "-Z", f"https://{address()}/health?[1-300]")
    check("and told when to come back", "retry-after:" in said.lower(), said[-200:])
    check("which then works", wait(lambda: callers.code(FLOOD, "/health") == "200", 10))


def too_much(callers):
    big = callers.way_in.gate.work / "big"
    big.write_bytes(b"x" * 1_000_000)
    check("a lookup of a megabyte is refused", callers.code(STRANGER, LOOKUP, "--data-binary", f"@{big}") == "413")
    head = f"x-long: {'x' * 100_000}"
    code = callers.code(STRANGER, "/health", "-H", head)
    check("and so is a head of a hundred kilobytes", code != "200", code)
    code, said = callers.answer(STRANGER, "/nowhere")
    check("what is not there is not found", code == "404", (code, said))
    code, said = callers.answer(STRANGER, "/api/v1/caesar/x")
    check("a service that is down gives nothing away", code in ("502", "503") and "[::1]" not in said and "timed" not in said
          and "aborted" not in said, (code, said))
    said = callers.curl(STRANGER, "/health", "-D", "-", "-o", "/dev/null", "-H", "Origin: http://localhost:5173")
    check("no other website may read the answers", "access-control" not in said.lower(), said)


def too_many_streams(callers):
    """Each stream lasts until its caller hangs up."""
    path, code = "/api/v1/ngauge/stream", lambda source: callers.code(source, "/api/v1/ngauge/stream", "-m", "2")
    if callers.way_in.gate.mode == "private":
        return check("a private node's load is not shown", code(STRANGER) == "503", code(STRANGER))
    check("a public node's load is streamed", wait(lambda: code(STRANGER) == "200", 10), code(STRANGER))
    watching = [callers.curl(FLOOD, path, "-N", "-m", "5", wait_for=False) for _ in range(4)]
    time.sleep(1)
    check("one address watches only so many streams", code(FLOOD) == "429", code(FLOOD))
    check("meanwhile another may watch", code(STRANGER) == "200")
    said = [stream.communicate()[0] for stream in watching]
    check("the ones that were let in get their events", all("data: " in s for s in said), [s[-100:] for s in said])
    check("and those that hung up are not counted any more", wait(lambda: code(FLOOD) == "200", 5), code(FLOOD))


def too_many_connections(callers):
    crowd = callers.crowd(FLOOD, 300, "silent")
    got = json.loads(crowd.stdout.readline())["open"]
    check("one address holds only so many connections", 0 < got <= 64, got)
    check("meanwhile another is served", callers.code(STRANGER, "/health") == "200")
    closed = json.loads(crowd.communicate(timeout=30)[0])
    check("a connection that asks nothing is closed", closed["all_closed_after"] < 15, closed)
    crowd = callers.crowd(FLOOD, 5, "slow")
    out = [json.loads(line) for line in crowd.communicate(timeout=30)[0].splitlines()]
    check("a request that is never finished is given up", out[-1]["answers"] == [408] * 5, out)


def limits(gate):
    a, b = gate.node("a", ["none"]), gate.node("b", [])
    way_in = Gateway(gate, a)
    shipped_settings(way_in, a, idle_secs=4, deadline_secs=4)
    check("node a and the gateway start", a.start() and way_in.start(), way_in.log.read_text()[-300:])
    callers = Callers(way_in)
    try:
        one_home(callers)
        too_many_requests(callers, a, b)
        too_much(callers)
        too_many_streams(callers)
        too_many_connections(callers)
        check("/health says that nodes can join", '"healthy"' in callers.curl(STRANGER, "/health"))
        a.stop()
        said = wait(lambda: (s := callers.curl(STRANGER, "/health")) and '"degraded"' in s and s, 8)
        check("and that they cannot, once the node is gone", said, callers.curl(STRANGER, "/health"))
        way_in.proc.terminate()
        code = way_in.proc.wait(10)
        log = way_in.log.read_text(errors="replace")
        check("told to stop, it stops in order", code == 0 and "Gateway stopped" in log, (code, log[-200:]))
        check("without a panic, or a log of every refusal", "panicked" not in log and log.count("\n") < 1500, log.count("\n"))
    finally:
        way_in.proc.kill()
