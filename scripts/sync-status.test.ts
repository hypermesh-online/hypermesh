// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

// Regression tests for the crate-status.toml parser in sync-status.ts.
// Run: node --experimental-strip-types --test scripts/sync-status.test.ts

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseToml, readRules } from "./sync-status.ts";

function items(toml: string, table = "features.working"): string[] | string {
  return parseToml(toml, "test.toml")[table]["items"];
}

test("comment lines inside an array are skipped, even with a quote or a closing bracket", () => {
  const toml = [
    "[features.in_development]",
    "items = [",
    "    # Reconciled against full-system audit 2026-07-30 — moved out of [working]",
    "    \"first\",",
    "    # say \"hi\", then stop ]",
    "    \"second\",",
    "]",
  ].join("\n");
  assert.deepEqual(items(toml, "features.in_development"), ["first", "second"]);
});

test("an escaped quote decodes to a plain quote", () => {
  assert.deepEqual(items('[features.working]\nitems = ["required-features=[\\"localhost-testing\\"] gate"]\n'), [
    'required-features=["localhost-testing"] gate',
  ]);
});

test("an escaped backslash followed by x02 stays one backslash and literal x02", () => {
  assert.deepEqual(items('[features.working]\nitems = ["BLOCK_MAGIC_V2 = HMB\\\\x02"]\n'), ["BLOCK_MAGIC_V2 = HMB\\x02"]);
});

test("an item whose text ends in ] does not end the array", () => {
  const toml = '[features.working]\nitems = [\n    "Canonical formula [a, b]",\n    "next"\n]\n';
  assert.deepEqual(items(toml), ["Canonical formula [a, b]", "next"]);
});

test("a trailing comma is accepted", () => {
  assert.deepEqual(items('[features.working]\nitems = [\n    "a",\n    "b",\n]\n'), ["a", "b"]);
});

test("a single-line array is read", () => {
  assert.deepEqual(items('[features.working]\nitems = ["a", "b", "c"]\n'), ["a", "b", "c"]);
});

test("# and ] inside strings are text; a comment after the value is ignored", () => {
  assert.deepEqual(items('[features.working]\nitems = ["a # b ]", "c"] # tail ]\n'), ["a # b ]", "c"]);
});

test("unicode escapes and literal strings decode as TOML specifies", () => {
  const toml = "[features.working]\nitems = [\"\\u00e9\\U0001F600\\t\", 'C:\\\\x02 \"q\"']\n";
  assert.deepEqual(items(toml), ["\u00e9\u{1F600}\t", 'C:\\\\x02 "q"']);
});

test("crate fields accept trailing comments", () => {
  const data = parseToml('[crate]\nid = "stoq"  # id\nphase = "alpha" # planning | alpha\n', "test.toml");
  assert.deepEqual(data["crate"], { id: "stoq", phase: "alpha" });
});

test("an unused table is skipped without corrupting the next one", () => {
  const toml = '[tests]\n"Feature ]" = ["a.rs", # c "\n  "b.rs"]\ncount = 3\n[features.working]\nitems = ["z"]\n';
  assert.deepEqual(items(toml), ["z"]);
});

test("an unterminated string throws with file and line", () => {
  const toml = '[features.working]\nitems = [\n    "a,\n    "b",\n]\n';
  assert.throws(() => parseToml(toml, "broken.toml"), /^Error: broken\.toml:3: unterminated string$/);
});

test("other unreadable feature lists throw instead of returning a partial list", () => {
  const cases: Array<[string, RegExp]> = [
    ['[features.working]\nitems = [\n  "a",\n', /:2: unterminated array/],
    ['[features.working]\nitems = ["a" "b"]\n', /:2: expected ',' or ']'/],
    ['[features.working]\nitems = [a]\n', /:2: expected a quoted string/],
    ['[features.working]\nitems = ["\\x41"]\n', /:2: invalid escape/],
    ['[features.working]\nitems = ["a"]\nitems = ["b"]\n', /:3: duplicate key 'items'/],
    ['[crate]\ndescription = """\nx\n"""\n', /:2: multi-line strings are not supported/],
  ];
  for (const [toml, expected] of cases) {
    assert.throws(() => parseToml(toml, "broken.toml"), expected);
  }
});

test("every crate-status.toml in the repository parses into string lists", () => {
  const root = resolve(join(import.meta.dirname ?? ".", ".."));
  const paths = [join(root, "crate-status.toml")];
  for (const entry of readdirSync(root)) {
    paths.push(join(root, entry, "crate-status.toml"));
  }
  const found = paths.filter((path) => existsSync(path));
  assert.ok(found.length > 1, "expected crate-status.toml files in the repository");
  for (const path of found) {
    const data = parseToml(readFileSync(path, "utf-8"), path);
    assert.equal(typeof data["crate"]?.["id"], "string", `${path}: crate.id`);
    for (const kind of ["working", "in_development", "planned"]) {
      const list = data[`features.${kind}`]?.["items"] ?? [];
      assert.ok(Array.isArray(list), `${path}: features.${kind}.items is a list`);
    }
  }
});

test("a rule that holds names scenarios the gate runs, and one that is missing names none", () => {
  const rule = (state: string, shownBy: string) =>
    readRules(parseToml(`[rule.1]\nsays = "a"\nstate = "${state}"\nshown_by = [${shownBy}]\nopen = "b"\n`), "x\nscenarios=(sync share)\n");
  assert.deepEqual(rule("holds", '"sync"'), [{ id: 1, says: "a", state: "holds", shownBy: ["sync"], open: "b" }]);
  assert.equal(rule("missing", "")[0].state, "missing");
  assert.throws(() => rule("holds", ""), /shown_by/);
  assert.throws(() => rule("missing", '"sync"'), /shown_by/);
  assert.throws(() => rule("holds", '"syncs"'), /does not run syncs/);
});
