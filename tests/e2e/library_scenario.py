"""The C library, loaded as a program in Python loads it, against a running node."""
import pathlib
import sys

from harness import check, sha, wait

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "sdk/python"))


def library(gate):
    """Every call of sdk/python/hypermesh/ffi.py that asks a node, through libhypermesh_ffi."""
    from hypermesh.ffi import FFIError, HyperMeshFFI
    a, b, up = gate.pair()
    if not up:
        return
    built = str(gate.binary.parent / "libhypermesh_ffi.so")

    def answers(what, call, good=lambda said: True):
        try:
            said = call()
        except FFIError as error:
            return check(what, False, str(error)[:200])
        check(what, good(said), str(said)[:200])
        return said

    with HyperMeshFFI(str(a.sock), lib_path=built) as node:
        answers("status", node.status, lambda s: s["node_id"] == a.ok("status")["node_id"])
        answers("the peers", node.peers, lambda s: b.ok("status")["node_id"] in str(s))
        path = a.home / "from-c"
        path.write_bytes(b"stored through the C library" * 40)
        stored = answers("store", lambda: node.asset_store(str(path)), lambda s: s["asset_id"])
        answers("the assets", node.asset_list, lambda s: stored["asset_id"] in str(s))
        back = a.home / "back"
        answers("fetch", lambda: node.asset_fetch(stored["asset_id"], str(back)), lambda s: sha(back) == sha(path))
        answers("register a name", lambda: node.dns_register("from-c", "2001:db8::1"))
        answers("the names", node.dns_list, lambda s: "from-c" in str(s))
        answers("look up a name", lambda: node.dns_resolve("from-c"), lambda s: "2001:db8::1" in str(s))
        height = answers("the height of the chain", node.blockchain_height, lambda s: "height" in str(s) or int(s) > 0)
        answers("a block", lambda: node.blockchain_block(1), lambda s: s)
        answers("the topology", node.topology_info)
        answers("register a domain", lambda: node.domain_register("from-c", "private"))
        answers("the domains", node.domain_list, lambda s: "from-c" in str(s))
        board = a.home / "board"
        (board / "pages").mkdir(parents=True)
        (board / "pages/index.html").write_text("<h1>from C</h1>")
        (board / "dashboard.toml").write_text('[dashboard]\nname = "board"\nversion = "1.0.0"\ndescription = "one page"\n'
                                              'domain = "from-c"\n[access]\npublic = "pages"\n')
        answers("deploy a dashboard", lambda: node.dashboard_deploy(str(board)), lambda s: len(s["hash"]) == 64)
        answers("the dashboards", node.dashboard_list, lambda s: "board" in str(s))
        answers("the settings", node.config_show)
        answers("one setting", lambda: node.config_get("lend.storage"))
        answers("payments", node.caesar_overview)
        answers("the payment requests", node.caesar_list)
        answers("prices", lambda: node.caesar_prices(stored["asset_id"]))
        answers("the certificates", node.trustchain_certs)
        answers("issue a certificate", lambda: node.trustchain_issue(stored["asset_id"]))
        answers("the zones", node.trustchain_dns_zones)
        answers("the load it can take", node.ngauge_capacity)
        answers("its traffic", node.ngauge_traffic)
        answers("the types", node.catalog_browse, lambda s: "Dashboard" in str(s))
        answers("search the types", lambda: node.catalog_search("dashboard"), lambda s: "Dashboard" in str(s))
        (board / "package.toml").write_text('[package]\nname = "board"\nversion = "1.0.0"\nlicense = "MIT"\n')
        a.ask("package", "publish", str(board))
        answers("a package", lambda: node.catalog_package_info("board"), lambda s: "1.0.0" in str(s))
        answers("any method by name", lambda: node.call("asset.list"), lambda s: stored["asset_id"] in str(s))
        reserved = [node.catalog_registry_stats, *(getattr(node, f"ngauge_{what}") for what in ("marketplace", "node_metrics", "leases"))]
        for call in (lambda: node.call("no.such.method"), *reserved):
            try:
                check("what no node answers is an error with a reason", False, call())
            except FFIError as error:
                check("what no node answers is an error with a reason", "method not found" in str(error), str(error))
    check("and a goes on after the library let go", wait(lambda: a.peers() == 1, 5))
