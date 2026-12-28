# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Packages: one node publishes folders of files, another installs them with what they need."""
import os
import shutil
import threading
import time

from harness import check, wait
from lend_scenario import restart

KEY = "-----BEGIN PRIVATE " + "KEY-----"  # In two parts, so that no scanner takes this file for one.


def write_package(node, name, version, needs=None):
    """A folder with a program, a large file two folders down, and a hidden one."""
    folder = node.home / "src" / f"{name}-{version}"
    (folder / "data" / "deep").mkdir(parents=True)
    (folder / ".git").mkdir()
    (folder / ".git" / "config").write_text("mine")
    program = folder / "run.sh"
    program.write_text(f"#!/bin/sh\necho {name} {version}\n")
    program.chmod(0o755)
    (folder / "data" / "deep" / "é.bin").write_bytes(os.urandom(1_300_000))
    lines = ["[package]", f'name = "{name}"', f'version = "{version}"', 'license = "MIT"', "[dependencies]"]
    lines += [f'"{package}" = "{versions}"' for package, versions in (needs or {}).items()]
    (folder / "package.toml").write_text("\n".join(lines))
    return folder


def content(folder):
    """Every file that is not hidden: its path, bytes, and whether it can be run."""
    files = (path for path in folder.rglob("*") if path.is_file())
    inside = ((path.relative_to(folder), path) for path in files)
    return {str(rel): (path.read_bytes(), os.access(path, os.X_OK)) for rel, path in inside if not str(rel).startswith(".")}


def publish(node, folder, *options):
    return node.ask("package", "publish", str(folder), *options)


def install(node, into, *what):
    """The version of each package now there, or what was said instead."""
    reply = node.ask("package", "install", *what, "--into", str(into))
    return {p["name"]: p["version"] for p in reply["packages"]} if "packages" in reply else reply.get("said", reply)


def refuses(name, said, expected):
    check(name, isinstance(said, (str, dict)) and expected in str(said), said)


def knows(node, package, version):
    versions = node.rpc("package.info", {"package": package}).get("result", {}).get("versions", [])
    return version in [v["version"] for v in versions]


def bad_ones(a, ident):
    """What a publisher is stopped from doing."""
    refuses("a version that is not higher is refused", publish(a, write_package(a, "tool", "1.0.5")), "needs a higher number")
    linked = write_package(a, "linked", "1.0.0")
    (linked / "passwd").symlink_to("/etc/passwd")
    refuses("a link is not followed", publish(a, linked), "passwd is a link")
    leaky = write_package(a, "leaky", "1.0.0")
    (leaky / "conf.txt").write_text(f"name = x\n{KEY}\n")
    refuses("a private key is not published by mistake", publish(a, leaky), "conf.txt:2 has a private key")
    check("unless the publisher says so", publish(a, leaky, "--allow-secrets").get("name") == "leaky")
    refuses("nor a package that needs what nobody has", publish(a, write_package(a, "lost", "1.0.0", {"ghost": "1"})), f"ghost@{ident}")


def as_soon_as_heard_of(a, b, ident):
    """b installs each version the moment it hears of it, while a goes on publishing."""
    versions = [f"0.{n}.0" for n in range(1, 13)]
    folders = [write_package(a, "quick", version) for version in versions]
    publisher = threading.Thread(target=lambda: [publish(a, folder) for folder in folders])
    publisher.start()
    quick, tried, end = f"quick@{ident}", {}, time.time() + 25
    while len(tried) < len(versions) and time.time() < end:
        for version in versions:
            if version not in tried and knows(b, quick, version):
                tried[version] = install(b, b.home / "quick" / version, quick, "--version", f"={version}")
        time.sleep(0.02)
    publisher.join()
    wrong = [said for version, said in tried.items() if said != {"quick": version}]
    check("every version b hears of can be installed at once", len(tried) == len(versions) and not wrong, wrong[:1] or len(tried))


def changed_by_hand(b, into, tool, everything):
    """A file that somebody edited is not overwritten."""
    script = tool / "run.sh"
    before = script.read_text()
    script.write_text("mine\n")
    refuses("a package that was changed by hand is left alone", install(b, into, "--update"), "is not as a package was installed")
    check("with the change", script.read_text() == "mine\n")
    script.write_text(before)
    check("and it goes on once it is as before", install(b, into) == everything)


def package(gate):
    a, b, up = gate.pair()
    if not up:
        return
    ident = a.ok("status")["node_id"]
    sources = {v: write_package(a, "tool", v) for v in ("1.0.0", "1.1.0")}
    said = [publish(a, folder) for folder in sources.values()]
    check("a publishes two versions of a tool", [s.get("version") for s in said] == ["1.0.0", "1.1.0"], said[-1].get("said", ""))
    check("hidden files stay at home, and a is told", said[0].get("left_out") == [".git"], said[0].get("left_out"))
    app = write_package(a, "app", "1.0.0", {"tool": "^1.0"})
    check("and an app that needs it", publish(a, app).get("name") == "app")
    app_of_a = f"app@{ident}"
    if not check("b learns of the app", wait(lambda: knows(b, app_of_a, "1.0.0"), 15)):
        return

    into = b.home / "packages"
    there = into / ident[:16]
    both = {"app": "1.0.0", "tool": "1.1.0"}
    check("b installs the app, with the newest tool that fits", install(b, into, app_of_a) == both)
    same = content(there / "app") == content(app) and content(there / "tool") == content(sources["1.1.0"])
    check("every file is as a published it", same and len(content(app)) == 3)
    check("again, and nothing changes", install(b, into, app_of_a) == both)

    for version in ("1.2.0", "2.0.0"):
        publish(a, write_package(a, "tool", version))
    check("b learns of newer tools", wait(lambda: knows(b, f"tool@{ident}", "2.0.0"), 15))
    check("the lock file keeps the version", install(b, into, app_of_a) == both)
    copy = b.home / "copy"
    copy.mkdir()
    shutil.copy(into / "package.lock", copy)
    check("a copy of the lock file gives the same", install(b, copy) == both)
    same = content(copy / ident[:16] / "tool") == content(sources["1.1.0"])
    check("to the byte", same)
    both["tool"] = "1.2.0"
    check("an update takes the newest that fits, not the newest", install(b, into, "--update") == both)
    clash = install(b, into, f"tool@{ident}", "--version", "2")
    refuses("a version that does not go with the app is refused", clash, "does not go with")
    changed_by_hand(b, into, there / "tool", both)
    bad_ones(a, ident)
    as_soon_as_heard_of(a, b, ident)

    a.stop()
    wait(lambda: b.peers() == 0, 8)
    check("with a gone, b still installs it elsewhere", install(b, b.home / "alone", app_of_a, "--update") == both)
    check("a starts again", a.start())
    b.cli("config", "set", "packages.blocked", f'["{ident}"]')
    restart(gate, a, b)
    refuses("b's settings can shut a out", install(b, b.home / "none", app_of_a), "admit nothing from")
    check("and then nothing is written", not (b.home / "none").exists())
