#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Bring the counts quoted in README.md, ARCHITECTURE.md and CLAUDE.md in line with the
crate-status.toml files and scripts/output/stats.ts. Run by sync-status.sh. Only numbers are
replaced; a quote that is no longer where it was is an error, so that none goes stale unseen."""
import datetime
import json
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
MEMBERS = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]


def features(folder):
    """(working, all, integrated) of one crate-status.toml."""
    lists = {k: v.get("items", []) for k, v in tomllib.loads((ROOT / folder / "crate-status.toml").read_text())["features"].items()}
    working = lists["working"]
    return len(working), sum(map(len, lists.values())), sum(item.startswith("[integrated]") for item in working)


def rules():
    """The table of the eight rules in the root crate-status.toml."""
    table = tomllib.loads((ROOT / "crate-status.toml").read_text())["rule"]
    rows = [f"| {number} | {rule['says']} | {'yes' if rule['state'] == 'holds' else '**not yet**'} | {rule['open']} |\n"
            for number, rule in table.items()]
    return "| | | Holds | What to know |\n|---|---|---|---|\n" + "".join(rows)


def main():
    folders = [str(f.parent.relative_to(ROOT)) for f in ROOT.glob("*/crate-status.toml")]
    count = {folder: features(folder) for folder in [*folders, "."]}
    working, total, integrated = (sum(column) for column in zip(*count.values()))
    stats = json.loads(re.search(r"= (\[.*?\n\]);", (ROOT / "scripts/output/stats.ts").read_text(), re.S)[1])
    ids = {tomllib.loads((ROOT / f / "crate-status.toml").read_text())["crate"]["id"]: f for f in folders}
    code = {ids[entry["id"]]: entry for entry in stats if entry["id"] in ids}
    files, lines, tests = (f"{sum(code[m][k] for m in MEMBERS):,}" for k in ("files", "linesOfCode", "testCount"))
    today, missing = datetime.date.today().isoformat(), []

    def rewrite(name, rules):
        text = (ROOT / name).read_text()
        for pattern, new in rules:
            text, found = re.subn(pattern, new, text, flags=re.M)
            if not found:
                missing.append(f"{name}: {pattern}")
        (ROOT / name).write_text(text)

    top = [(r"\*\*\d+ workspace (members|crates)\*\*", rf"**{len(MEMBERS)} workspace \1**"),
           (r"\*\*[\d,]+ Rust source files\*\* \| \*\*[\d,]+ lines( of Rust)?\*\* \| \*\*[\d,]+ test functions\*\*",
            rf"**{files} Rust source files** | **{lines} lines\1** | **{tests} test functions**"),
           (r"\*\*\d+ of \d+ tracked features working\*\*", f"**{working} of {total} tracked features working**")]
    rewrite("README.md", [*top[:1], (r"\*\*[\d,]+ Rust source files\*\* \| \*\*[\d,]+ lines of Rust\*\* \| \*\*[\d,]+ test functions\*\*",
                                     f"**{files} Rust source files** | **{lines} lines of Rust** | **{tests} test functions**"),
                          (r"(?s)(<!-- rules: .*? -->\n).*?(<!-- /rules -->)", lambda found: found[1] + rules() + found[2])])
    per_crate = [(rf"^(\*\*Crate\*\*: `{re.escape(folder)}/` \| )\*\*[\d,]+ lines\*\* \| \*\*[\d,]+ test functions\*\*(.*?)\d+ of \d+ tracked",
                  rf"\g<1>**{code[folder]['linesOfCode']:,} lines** | **{code[folder]['testCount']:,} test functions**\g<2>{count[folder][0]} of {count[folder][1]} tracked")
                 for folder in re.findall(r"^\*\*Crate\*\*: `(.*?)/`", (ROOT / "ARCHITECTURE.md").read_text(), re.M)]
    rewrite("ARCHITECTURE.md", [*top, (r"\(the `crate-status.toml` files, [\d-]+\)", f"(the `crate-status.toml` files, {today})"), *per_crate])
    share = {f: f"{round(100 * w / t)}% ({w}/{t})" for f, (w, t, _) in count.items()}
    rows = [(rf"^(\| \*\*[^|]*\*\* \| `/{re.escape(f)}` \| \S+ \*\*)\d+% \(\d+/\d+\)", rf"\g<1>{share[f]}")
            for f in folders if f not in ("desktop", "mobile")]
    rewrite("CLAUDE.md", [*rows, (r"^(\| \*\*Desktop / Mobile\*\*.*?\*\*).*?(\*\*)", rf"\g<1>{share['desktop']} / {share['mobile']}\g<2>"),
                          (r"\([\d-]+; \d+ working entries marked", f"({today}; {integrated} working entries marked"),
                          (r"\d+ of \d+ tracked features working \([\d-]+\), [\d,]+ Rust test functions in the \d+ workspace",
                           f"{working} of {total} tracked features working ({today}), {tests} Rust test functions in the {len(MEMBERS)} workspace")])
    if missing:
        sys.exit("quoted counts not found:\n  " + "\n  ".join(missing))
    print(f"Quoted: {working} of {total} features working, {integrated} integrated, {tests} tests")


main()
