# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Node a is the certificate authority of its own assets: b gets a certificate for one, and serves with it."""
import json
import pathlib
import subprocess

from gateway_scenario import Gateway
from harness import ADDR, check, wait

NAME = "shop.cedarlane"


def failed(node, why, *args, of="trustchain"):
    """The command fails, and says why."""
    said = node.ask(of, *args)
    return why in json.dumps(said), said


def curl(root, url, *options):
    run = subprocess.run(["curl", "-sS", "--http3-only", "--cacert", str(root), "-m", "10", "-o", "/dev/null",
                          "-w", "%{http_code}", *options, url], capture_output=True, text=True)
    return run.stdout, run.stderr.strip()


def serves(gate, b, held):
    """The shipped gateway with the certificate on b's address, asked by a client that trusts a's root."""
    server = Gateway(gate, b)
    listen = f"[{ADDR['b']}]:8443"
    server.env |= {"CERT_PATH": held["certificate_file"], "KEY_PATH": held["key_file"], "GATEWAY_LISTEN_ADDR": listen}
    if not check("b serves with the certificate", server.start(), server.log.read_text()[-300:]):
        return
    to_b = ("--resolve", f"{NAME}:8443:{listen[:-5]}")
    code, why = curl(held["root_file"], f"https://{NAME}:8443/health", *to_b)
    check("curl that trusts a's root connects by the name", code != "000", why or code)
    code, why = curl(held["root_file"], f"https://{listen}/health")
    check("and by the address", code != "000", why or code)
    code, why = curl(held["root_file"], "https://bank.cedarlane:8443/health", "--resolve", f"bank.cedarlane:8443:{listen[:-5]}")
    check("but not by another name", code == "000" and "bank.cedarlane" in why, why)
    code, why = curl(server.cert, f"https://{listen}/health")
    check("curl that trusts another root does not", code == "000" and "certificate" in why, why)
    server.stop()


def certificate(gate):
    a, b, up = gate.pair()
    c = gate.node("c", ["a", "b"])
    if not (up and check("node c starts", c.start() and wait(lambda: [n.peers() for n in (a, b, c)] == [2, 2, 2], 8))):
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    path = a.home / "shop.bin"
    path.write_bytes(b"the shop" * 4000)
    asset = a.ok("store", {"path": str(path), "privacy": "private"})["asset_id"]
    named = a.ask("dns", "register", NAME, "--addr", ADDR["b"], "--asset", asset)
    check("a registers a name for its asset", a.ok("dns.resolve", {"name": NAME}).get("asset") == asset, named)
    check("but not one of the foundation's", *failed(a, "is reserved", "register", "nike", "--asset", asset, of="dns"))
    unknown = b.ok("dns.resolve", {"name": NAME})
    check("b, who may not know of the asset, does not find the name", unknown.get("address") is None, unknown)

    check("b gets no certificate for an asset not shared with it",
          *failed(b, "not shared with this node", "issue", asset, "--from", ident_a))
    a.ask("share", "send", asset, "--with", ident_b, "--valid-for", "3600s")
    found = b.ask("dns", "resolve", NAME)
    check("once it is shared, b finds it", (found.get("asset"), found.get("owner")) == (asset, ident_a), found)
    check("nor one with a name that is not the asset's",
          *failed(b, "is not registered for the asset", "issue", asset, "--from", ident_a, "--name", "bank.cedarlane"))
    check("nor one with an address that is not its own",
          *failed(b, "not an address of this node", "issue", asset, "--from", ident_a, "--address", "fd00:be7a::9"))
    held = b.ask("trustchain", "issue", asset, "--from", ident_a, "--name", NAME, "--address", ADDR["b"])
    if not check("b gets one for the name and its address", held.get("issuer") == ident_a and held.get("node") == ident_b
                 and held.get("names") == [NAME], held):
        return
    key = pathlib.Path(held["key_file"])
    check("its key is nobody else's to read", key.exists() and not key.parent.parent.stat().st_mode & 0o077)
    check("c, with whom the asset is not shared, gets none", *failed(c, "not shared", "issue", asset, "--from", ident_a))
    serves(gate, b, held)
    stands(gate, a, b, c, ident_a, held)
    ends(a, b, c, asset, ident_a, ident_b, held)


def verdict(node, held):
    return node.ask("trustchain", "validate", held["certificate_file"])


def stands(gate, a, b, c, ident_a, held):
    """What a node that was not there can find out."""
    found = verdict(c, held)
    check("c finds the certificate good, by a's word and log", found.get("valid") is True, found)
    log = c.ask("trustchain", "log", ident_a)
    check("c reads a's log: one certificate, for an asset it is not told",
          [list(entry) for entry in log.get("entries", [])] == [["hidden"]], log)
    path = a.home / "leaflet.bin"
    path.write_bytes(b"for everybody" * 900)
    asset = a.ok("store", {"path": str(path), "privacy": "public"})["asset_id"]
    a.ask("dns", "register", "leaflet", "--addr", ADDR["a"], "--asset", asset)
    a.ask("dns", "register", "printer", "--addr", ADDR["a"])
    found = {name: c.ok("dns.resolve", {"name": name}).get("address") for name in ("leaflet", "printer", NAME, "nobody")}
    check("c finds the name of a public asset and no other",
          found == {"leaflet": ADDR["a"], "printer": None, NAME: None, "nobody": None}, found)
    again = c.ok("store", {"path": str(path), "privacy": "public"})["asset_id"]
    c.ask("dns", "register", "leaflet", "--addr", ADDR["c"], "--asset", again)
    check("two nodes with one name: b is asked which", *failed(b, "say which of", "resolve", "leaflet", of="dns"))
    found = b.ask("dns", "resolve", "leaflet", "--owner", ident_a)
    check("and says it", found.get("address") == ADDR["a"], found)
    mine = a.ask("trustchain", "issue", asset)
    check("a gets a certificate for its own public asset", mine.get("node") == ident_a, mine)
    log = c.ask("trustchain", "log", ident_a)
    check("which c finds in the log", log.get("size") == 2 and log["entries"][1].get("issued", {}).get("asset") == asset, log)

    signed_file(a, c, ident_a, held)
    outsiders(gate, a, ident_a, asset, held)

    check("a restarts", a.stop() and a.start() and wait(lambda: c.peers() >= 1 and a.peers() == 2, 15))
    found = verdict(c, held)
    check("and the certificate is still good", found.get("valid") is True, found)


def signed_file(a, c, ident_a, held):
    """a signs a list of hashes with the root it made for itself; c checks it knowing only a's id, openssl only the root."""
    listed = a.home / "SHA256SUMS"
    listed.write_text("0a1b  leaflet.tar.gz\n")
    said = a.ask("trustchain", "sign", str(listed))
    check("a signs a file while it runs", said.get("signed_by") == ident_a, said)
    found = c.ask("trustchain", "verify", str(listed), "--by", ident_a)
    root = subprocess.run(["openssl", "x509", "-in", held["root_file"], "-noout", "-pubkey"], capture_output=True, text=True).stdout
    check("c finds it signed by a, with the root of a's certificates", root and found.get("root_key") == root, found)
    key = a.home / "root.pub"
    key.write_text(root)
    plain = subprocess.run(["openssl", "dgst", "-sha256", "-verify", str(key), "-signature", f"{listed}.sig", str(listed)], capture_output=True, text=True)
    check("and so does openssl", plain.returncode == 0, plain.stdout + plain.stderr)
    check("but not by b", *failed(c, "another node", "verify", str(listed), "--by", held["node"]))
    listed.write_text("0a1c  leaflet.tar.gz\n")
    check("nor once it is changed", *failed(c, "something else", "verify", str(listed), "--by", ident_a))


def outsiders(gate, a, ident_a, asset, held):
    """What curl learns from the gateway beside a, without a node."""
    way_in = Gateway(gate, a)
    way_in.start()

    def ask(path, *options):
        run = subprocess.run(["curl", "-sS", "--http3-only", "--cacert", str(way_in.cert), "-m", "10", *options,
                              f"https://[{ADDR['a']}]:8443/api/v1/trustchain/{path}"], capture_output=True, text=True)
        return json.loads(run.stdout) if run.stdout else {"said": run.stderr}

    status = ask("status")
    root = pathlib.Path(held["root_file"]).read_text()
    check("curl learns a's root from its gateway", status.get("node_id") == ident_a
          and status["root"].split() == root.split(), status)
    found = ask(f"certificates/{held['serial']}")
    check("and that b's certificate stands", found.get("revoked", "") is None
          and found["certificate"]["node"] == held["node"], found)
    log = ask("certificates?from=1")
    check("and a's log from the second entry on", log.get("size") == 2 and len(log["entries"]) == 1
          and log["entries"][0]["issued"]["asset"] == asset, log)
    names = {name: ask("dns/resolve", "-d", json.dumps({"domain": name})).get("address") for name in ("leaflet", NAME)}
    check("and the names of public assets only", names == {"leaflet": ADDR["a"], NAME: None}, names)
    check("but not what it asks wrongly", "error" in ask("certificates?from=x") and "error" in ask("dns/resolve", "-d", "{"))
    way_in.stop()


def ends(a, b, c, asset, ident_a, ident_b, held):
    said = a.ask("share", "revoke", asset, "--with", ident_b)
    check("a stops sharing the asset, which revokes the certificate", said.get("certificates_revoked") == 1, said)
    found = verdict(c, held)
    check("c is told so", found.get("valid") is False and "no longer shared" in found.get("reason", ""), found)
    check("b gets no other", *failed(b, "not shared", "issue", asset, "--from", ident_a))

    a.stop()
    found = verdict(c, held)
    check("without a nobody calls a certificate good", found.get("valid") is False and "not connected" in found["reason"], found)
    log = next((a.home / "data").glob("**/trustchain/log.jsonl"))
    kept = log.read_text()
    log.write_text("".join(line for line in kept.splitlines(True) if '"revoked"' not in line))
    check("a starts with a revocation taken out of its log", a.start())
    check("but issues and answers nothing", *failed(a, "did not open", "issue", asset))
    a.stop()
    log.unlink()
    (log.parent / "log.head").unlink()
    check("a begins a new log", a.start() and wait(lambda: a.peers() == 2, 15))
    a.ask("trustchain", "issue", asset)
    check("and c, which knows the old one, notices", *failed(c, "before", "log", ident_a))
