# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""What a browser gets that opens the address of the shipped gateway: HTTPS on TCP port 443."""
import re
import socket
import ssl
import subprocess
import time

from gateway_limits import FLOOD, LOOKUP, SAME_HOME, STRANGER, shipped_settings
from gateway_scenario import Gateway
from harness import ADDR, check, wait


class Browser:
    def __init__(self, way_in):
        self.way_in = way_in
        for address in (FLOOD, SAME_HOME, STRANGER):
            subprocess.run(["ip", "-6", "addr", "add", f"{address}/128", "dev", "lo", "nodad"], check=True)

    def curl(self, source, path, *options):
        """The head and body of the answer, over TCP."""
        run = subprocess.run(["curl", "-sS", "-i", "--http1.1", "--interface", source, "--cacert", str(self.way_in.cert),
                              "-m", "20", *options, f"https://[{ADDR['a']}]{path}"], capture_output=True, text=True)
        return run.stdout + run.stderr

    def code(self, source, path, *options):
        return (re.findall(r"^HTTP/1.1 (\d+)", self.curl(source, path, *options), re.M) or ["none"])[-1]

    def connect(self, source, says=b""):
        """A connection that says this much and then nothing."""
        trust = ssl.create_default_context(cafile=str(self.way_in.cert))
        plain = socket.create_connection((ADDR["a"], 443), 5, (source, 0))
        connection = trust.wrap_socket(plain, server_hostname=ADDR["a"])
        connection.settimeout(20)
        connection.sendall(says)
        return connection

    def lasts(self, connection):
        """Seconds until the gateway closes it."""
        began = time.time()
        try:
            while connection.recv(4096):
                pass
        except (ConnectionError, ssl.SSLError):
            pass
        return time.time() - began


def held(browser, source, count):
    """How many of these connections the gateway takes."""
    taken = []
    for _ in range(count):
        try:
            taken.append(browser.connect(source))
        except (ConnectionError, ssl.SSLError):
            pass
    return taken


def web(gate):
    a = gate.node("a", ["none"])
    way_in = Gateway(gate, a)
    shipped_settings(way_in, a, idle_secs=6, deadline_secs=3)
    settings = gate.work / "gateway.toml"
    said = settings.read_text()
    settings.write_text(said.replace('# web_addr = "[::]:443"', f'web_addr = "[{ADDR["a"]}]:443"'))
    check("the shipped settings have it to switch on", settings.read_text() != said)
    check("node a and the gateway start", a.start() and way_in.start(), way_in.log.read_text()[-300:])
    browser = Browser(way_in)
    try:
        page = browser.curl(STRANGER, "/")
        check("a browser gets the page that says how to connect", "HTTP/1.1 200" in page and "How to connect" in page
              and "--gateway trust.hypermesh.online:8443 connect public" in page, page[:300])
        check("and is told of HTTP/3", 'alt-svc: h3=":8443"' in page.lower(), page[:600])
        check("the page may ask nobody but this gateway", "default-src 'none'" in page and "connect-src 'self'" in page, page[:600])
        check("it shows whether nodes can join", '"lets_nodes_in":true' in browser.curl(STRANGER, "/health"))
        check("and which network this is", '"beta-gate"' in browser.curl(STRANGER, "/api/v1/bootstrap"))
        check("and a caller's own address", f'"address":"{STRANGER}"' in browser.curl(STRANGER, "/api/v1/address"))
        check("measurements are streamed over HTTP/3 only", browser.code(STRANGER, "/api/v1/ngauge/stream") == "501")
        check("nothing that changes something is passed on",
              browser.code(STRANGER, "/api/v1/trustchain/certificates/issue", "-d", "{}") == "403")
        big = gate.work / "big"
        big.write_bytes(b"x" * 1_000_000)
        told = [browser.code(STRANGER, LOOKUP, "--data-binary", f"@{big}") for _ in range(10)]
        check("a lookup of a megabyte is refused, and the caller is told", told == ["413"] * 10, told)
        code = browser.code(STRANGER, "/health", "-H", f"x-long: {'x' * 100_000}")
        check("and so is a head of a hundred kilobytes", code in ("431", "none"), code)
        many = browser.curl(FLOOD, "/health?[1-400]", "-o", "/dev/null", "-w", "%{http_code} ", "-Z", "--parallel-max", "10")
        check("one address may ask only so often", many.count("429 ") > 200 and "200 " in many, many[-60:])
        check("over HTTP/3 it is the same caller", browser.code(SAME_HOME, "/health", "-o", "/dev/null") in ("429", "none"))
        check("another is served meanwhile", browser.code(STRANGER, "/health") == "200")

        silent, half = browser.connect(STRANGER), browser.connect(STRANGER, b"GET / HTTP/1.1\r\nhost: x\r\n")
        lasted = browser.lasts(half)
        check("a request that is never finished is given up", lasted < 5, f"{lasted:.1f}s")
        lasted = browser.lasts(silent)
        check("and a connection that says nothing", lasted < 9, f"{lasted:.1f}s")
        taken = held(browser, FLOOD, 60)
        check("one address holds only so many connections", 0 < len(taken) <= 32, len(taken))
        check("meanwhile another is served", browser.code(STRANGER, "/health") == "200")
        check("they are all closed in the end", max(browser.lasts(c) for c in taken) < 12)
        way_in.proc.terminate()
        code = way_in.proc.wait(10)
        log = way_in.log.read_text(errors="replace")
        check("told to stop, it stops in order", code == 0 and "Gateway stopped" in log and "panicked" not in log, (code, log[-200:]))
    finally:
        way_in.proc.kill()
