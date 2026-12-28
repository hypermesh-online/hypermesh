#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Join what the unit and integration tests run (cargo tarpaulin's JSON report) with what the end-to-end
gate runs (the lcov report of tests/e2e/coverage.sh). Tarpaulin alone says which lines can run, so
the gate adds hits and never lines. Prints both figures per crate; the last line is the joined percentage.

usage: scripts/coverage.py <tarpaulin-report.json> <gate.lcov>"""
import collections
import json
import os
import pathlib
import sys


def by_tests(report):
    """{file: {line: whether a test ran it}}"""
    files = {os.path.join(*f["path"]): f["traces"] for f in json.loads(pathlib.Path(report).read_text())["files"]}
    root = os.path.commonpath(files)  # Tarpaulin writes whole paths, of the checkout it ran in.
    return {os.path.relpath(path, root): {t["line"]: t["stats"]["Line"] > 0 for t in traces} for path, traces in files.items()}


def by_gate(report):
    """{file: the lines the gate ran}"""
    files, path = collections.defaultdict(set), ""
    for row in pathlib.Path(report).read_text().splitlines():
        kind, _, rest = row.partition(":")
        if kind == "SF":
            path = rest
        elif kind == "DA" and int(rest.split(",")[1]) > 0:
            files[path].add(int(rest.split(",")[0]))
    return files


def main(tests, gate):
    tests, gate = by_tests(tests), by_gate(gate)
    if not any(gate.get(name) for name in tests):
        sys.exit("the gate's report has no line in common with the tests' report")
    crates = collections.defaultdict(lambda: [0, 0, 0])
    for name, lines in tests.items():
        for line, ran in lines.items():
            for total in (crates[name.split("/")[0]], crates["all"]):
                total[0] += 1
                total[1] += ran
                total[2] += ran or line in gate.get(name, ())
    print(f"{'':16}{'lines':>8}{'tests':>9}{'and gate':>10}")
    for name, (lines, ran, joined) in sorted(crates.items(), key=lambda row: row[1][0]):
        print(f"{name:16}{lines:8}{100 * ran / lines:8.1f}%{100 * joined / lines:9.1f}%")
    print(f"{100 * crates['all'][2] / crates['all'][0]:.2f}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
