# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Two people at home, whose routers let nobody in who was not called first, and a node that both reach."""
import subprocess

from harness import ADDR, PORT, check, wait
from hosts import Here

ROUTER = "fe80::1"
# What a home router does with IPv6: answers come in, calls do not.
RULES = """
table inet router {
  chain in {
    type filter hook input priority 0; policy drop;
    iifname "lo" accept
    icmpv6 type { nd-neighbor-solicit, nd-neighbor-advert } accept
    ct state established accept
    counter
  }
}
"""


def do(*command, **how):
    return subprocess.run([str(part) for part in command], check=True, capture_output=True, text=True, **how).stdout


class Home(Here):
    """A network namespace behind such a router. The gate's own is the internet."""

    def __init__(self, gate, name):
        super().__init__(gate.here.programs, gate.here.work)
        self.inside = subprocess.Popen(["unshare", "-n", "sh", "-c", "echo; exec sleep 600"], stdout=subprocess.PIPE)
        self.inside.stdout.readline()
        self.enter, link = ["nsenter", "-n", "-t", str(self.inside.pid)], f"home-{name}"
        do("ip", "addr", "del", f"{ADDR[name]}/128", "dev", "lo")
        do("ip", "link", "add", link, "type", "veth", "peer", "name", "eth0", "netns", self.inside.pid)
        do("ip", "addr", "add", f"{ROUTER}/64", "dev", link, "nodad")
        do("ip", "link", "set", link, "up")
        do("ip", "route", "add", ADDR[name], "dev", link)
        for command in ("link set lo up", f"addr add {ADDR[name]}/128 dev eth0 nodad", "link set eth0 up",
                        f"route add default via {ROUTER} dev eth0 src {ADDR[name]}"):
            do(*self.enter, "ip", "-6", *command.split())
        do(*self.enter, "nft", "-f", "-", input=RULES)

    def popen(self, argv, env, log):
        return super().popen(self.enter + argv, env, log)

    def refused(self):
        """How many calls the router did not let in."""
        return int(do(*self.enter, "nft", "list", "table", "inet", "router").split("counter packets ")[1].split()[0])


def homes(gate):
    do("sysctl", "-qw", "net.ipv6.conf.all.forwarding=1")
    c = gate.node("c", ["none"])
    c.base.append("--reflector")  # as the public node runs: it tells its peers of each other's assets
    a, b = gate.node("a", ["c"]), gate.node("b", ["c"])
    a.host, b.host = Home(gate, "a"), Home(gate, "b")
    if not check("three nodes start, two of them at home", c.start() and a.start() and b.start()):
        return
    check("both homes are linked to the node outside", wait(lambda: c.peers() == 2 and a.peers() == b.peers() == 1, 10))
    public, private = a.home / "public", a.home / "private"
    public.write_bytes(b"for everybody" * 9)
    private.write_bytes(b"for b alone" * 9)
    asset = a.ask("store", str(public), "--privacy", "public").get("asset_id", "?")
    check("what a stores for everybody reaches b by way of that node", wait(lambda: b.knows(asset), 10))
    check("and b fetches it", *b.fetches(asset, do("sha256sum", public).split()[0], "public"))
    asset = a.ask("store", str(private), "--privacy", "private").get("asset_id", "?")
    ids = {node.name: node.ok("status")["node_id"] for node in (a, b)}
    sent = a.ask("share", "send", asset, "--with", ids["b"])
    check("a cannot give b something private: they are not linked", sent.get("status") == "waiting", sent)

    before = b.host.refused()
    a.ask("peer", "connect", f"[{ADDR['b']}]:{PORT}", "--node-id", ids["b"])
    check("a calls b, and b's router does not let it in", wait(lambda: b.host.refused() > before, 5) and a.peers() == 1)
    b.ask("peer", "connect", f"[{ADDR['a']}]:{PORT}", "--node-id", ids["a"])
    check("once b calls a as well, they are linked", wait(lambda: a.peers() == b.peers() == 2, 25), (a.peers(), b.peers()))
    check("now b gets the invite, without a sending it again", wait(lambda: b.ok("share.inbox")["invites"], 10))
    b.ask("share", "accept", sent.get("invite_id", "?"))
    check("and fetches what only it may read", *b.fetches(asset, do("sha256sum", private).split()[0], "private"))
    # A router forgets whom it let answer. Without that b's call alone would do.
    memory = "net.netfilter.nf_conntrack_udp_timeout_stream="
    a.stop()
    do(*a.host.enter, "sysctl", "-qw", f"{memory}1")
    before = a.host.refused()
    check("a is off, and its router lets b in no more", wait(lambda: a.host.refused() > before, 60))
    do(*a.host.enter, "sysctl", "-qw", f"{memory}120")
    check("a starts, and nobody has to call again", a.start() and wait(lambda: a.peers() == b.peers() == 2, 60), (a.peers(), b.peers()))
