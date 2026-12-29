// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

// sync-status.ts - Reads crate-status.toml files and generates website data
// Usage: node --experimental-strip-types scripts/sync-status.ts

import { readFileSync, writeFileSync, readdirSync, statSync, mkdirSync, existsSync } from "fs";
import { join, resolve } from "path";
import { execSync } from "child_process";

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

interface CrateStatus {
  id: string;
  name: string;
  description: string;
  phase: "planning" | "alpha" | "beta" | "stable";
  features: {
    working: string[];
    inDevelopment: string[];
    planned: string[];
  };
  completion: number;
}

interface Rule {
  id: number;
  says: string;
  state: "holds" | "missing";
  shownBy: string[];
  open: string;
}

interface CrateStats {
  id: string;
  files: number;
  linesOfCode: number;
  testCount: number;
}

// ---------------------------------------------------------------------------
// TOML subset parser: [table], key = string | array of strings, basic/literal
// strings with escapes, # comments. Anything else throws "<file>:<line>: ..."
// (bare scalars pass only outside [crate]/[features.*]); no list is dropped.
// ---------------------------------------------------------------------------

interface TomlData {
  [section: string]: { [key: string]: string | string[] };
}

interface TomlCursor {
  text: string;
  pos: number;
  line: number;
  source: string;
}

const TOML_ESCAPES: Record<string, string> = { b: "\b", t: "\t", n: "\n", f: "\f", r: "\r", '"': '"', "\\": "\\" };
const TOML_BARE_KEY = /[A-Za-z0-9_-]+/y;
const TOML_BARE_SCALAR = /[A-Za-z0-9_+.:-]+/y;
const TOML_TABLE_NAME = /^[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)*$/;

function tomlFail(cur: TomlCursor, reason: string, line = cur.line): never {
  throw new Error(`${cur.source}:${line}: ${reason}`);
}

function isTomlControl(ch: string): boolean {
  return (ch < " " && ch !== "\t") || ch === "\x7f";
}

// Skips spaces, tabs and the CR of CRLF; with acrossLines also newlines and # comments.
function skipTrivia(cur: TomlCursor, acrossLines: boolean): void {
  for (;;) {
    const ch = cur.text[cur.pos];
    if (ch === " " || ch === "\t" || (ch === "\r" && cur.text[cur.pos + 1] === "\n")) {
      cur.pos++;
    } else if (acrossLines && ch === "\n") {
      cur.pos++;
      cur.line++;
    } else if (acrossLines && ch === "#") {
      skipComment(cur);
    } else {
      return;
    }
  }
}

function skipComment(cur: TomlCursor): void {
  const end = cur.text.indexOf("\n", cur.pos);
  cur.pos = end < 0 ? cur.text.length : end;
}

function expectLineEnd(cur: TomlCursor): void {
  skipTrivia(cur, false);
  if (cur.text[cur.pos] === "#") {
    skipComment(cur);
  }
  if (cur.pos < cur.text.length && cur.text[cur.pos] !== "\n") {
    tomlFail(cur, `unexpected ${JSON.stringify(cur.text[cur.pos])} after value`);
  }
}

function readEscape(cur: TomlCursor): string {
  const kind = cur.text[cur.pos++] ?? "";
  if (Object.hasOwn(TOML_ESCAPES, kind)) {
    return TOML_ESCAPES[kind];
  }
  const width = kind === "u" ? 4 : kind === "U" ? 8 : 0;
  const hex = cur.text.slice(cur.pos, cur.pos + width);
  const code = parseInt(hex, 16);
  if (width === 0 || hex.length !== width || !/^[0-9A-Fa-f]+$/.test(hex)) {
    tomlFail(cur, `invalid escape after backslash: ${JSON.stringify(kind)}`);
  }
  if (code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) {
    tomlFail(cur, `escape \\${kind}${hex} is not a Unicode scalar value`);
  }
  cur.pos += width;
  return String.fromCodePoint(code);
}

function readBasicString(cur: TomlCursor): string {
  let value = "";
  cur.pos++;
  for (;;) {
    const ch = cur.text[cur.pos++];
    if (ch === '"') {
      return value;
    }
    if (ch === undefined || ch === "\n") {
      tomlFail(cur, "unterminated string");
    }
    if (isTomlControl(ch)) {
      tomlFail(cur, "control character in string");
    }
    value += ch === "\\" ? readEscape(cur) : ch;
  }
}

function readLiteralString(cur: TomlCursor): string {
  const start = cur.pos + 1;
  const end = cur.text.indexOf("'", start);
  const newline = cur.text.indexOf("\n", start);
  if (end < 0 || (newline >= 0 && newline < end)) {
    tomlFail(cur, "unterminated string");
  }
  const value = cur.text.slice(start, end);
  if ([...value].some(isTomlControl)) {
    tomlFail(cur, "control character in string");
  }
  cur.pos = end + 1;
  return value;
}

function readQuoted(cur: TomlCursor): string {
  const quote = cur.text[cur.pos];
  if (cur.text.startsWith(quote.repeat(3), cur.pos)) {
    tomlFail(cur, "multi-line strings are not supported");
  }
  return quote === '"' ? readBasicString(cur) : readLiteralString(cur);
}

function readBare(cur: TomlCursor, pattern: RegExp, reason: string): string {
  pattern.lastIndex = cur.pos;
  const match = pattern.exec(cur.text);
  if (!match) {
    tomlFail(cur, reason);
  }
  cur.pos += match[0].length;
  return match[0];
}

function readScalar(cur: TomlCursor, contract: boolean): string {
  const ch = cur.text[cur.pos];
  if (ch === '"' || ch === "'") {
    return readQuoted(cur);
  }
  if (contract) {
    tomlFail(cur, "expected a quoted string");
  }
  return readBare(cur, TOML_BARE_SCALAR, "unsupported value");
}

function skipArrayTrivia(cur: TomlCursor, openLine: number): void {
  skipTrivia(cur, true);
  if (cur.pos >= cur.text.length) {
    tomlFail(cur, "unterminated array", openLine);
  }
}

function readArray(cur: TomlCursor, contract: boolean): string[] {
  const openLine = cur.line;
  const items: string[] = [];
  cur.pos++;
  for (;;) {
    skipArrayTrivia(cur, openLine);
    if (cur.text[cur.pos] === "]") {
      cur.pos++;
      return items;
    }
    items.push(readScalar(cur, contract));
    skipArrayTrivia(cur, openLine);
    if (cur.text[cur.pos] === ",") {
      cur.pos++;
    } else if (cur.text[cur.pos] !== "]") {
      tomlFail(cur, "expected ',' or ']' after array item");
    }
  }
}

function readTableHeader(cur: TomlCursor): string {
  const end = cur.text.indexOf("]", cur.pos);
  const newline = cur.text.indexOf("\n", cur.pos);
  const name = cur.text.slice(cur.pos + 1, end).trim().replace(/\s*\.\s*/g, ".");
  if (end < 0 || (newline >= 0 && newline < end) || !TOML_TABLE_NAME.test(name)) {
    tomlFail(cur, "unsupported table header");
  }
  cur.pos = end + 1;
  return name;
}

function readKeyValue(cur: TomlCursor, entries: TomlData[string], contract: boolean): void {
  const ch = cur.text[cur.pos];
  const key = ch === '"' || ch === "'"
    ? readQuoted(cur)
    : readBare(cur, TOML_BARE_KEY, "expected a key, table header or comment");
  skipTrivia(cur, false);
  if (cur.text[cur.pos] !== "=") {
    tomlFail(cur, `expected '=' after key '${key}'`);
  }
  if (Object.hasOwn(entries, key)) {
    tomlFail(cur, `duplicate key '${key}'`);
  }
  cur.pos++;
  skipTrivia(cur, false);
  entries[key] = cur.text[cur.pos] === "[" ? readArray(cur, contract) : readScalar(cur, contract);
}

export function parseToml(content: string, source = "<toml>"): TomlData {
  const cur: TomlCursor = { text: content, pos: 0, line: 1, source };
  const result: TomlData = {};
  let table = "";
  for (skipTrivia(cur, true); cur.pos < cur.text.length; skipTrivia(cur, true)) {
    if (cur.text[cur.pos] === "[") {
      table = readTableHeader(cur);
      if (Object.hasOwn(result, table)) {
        tomlFail(cur, `duplicate table [${table}]`);
      }
      result[table] = {};
    } else {
      const contract = table === "crate" || table === "features" || table.startsWith("features.");
      readKeyValue(cur, (result[table] ??= {}), contract);
    }
    expectLineEnd(cur);
  }
  return result;
}

// ---------------------------------------------------------------------------
// Project Type Detection
// ---------------------------------------------------------------------------

type ProjectType = "rust" | "typescript";

function detectProjectType(crateDir: string): { type: ProjectType; srcDir: string } | null {
  // Rust crate: has src/ directory
  const rustSrc = join(crateDir, "src");
  if (existsSync(rustSrc)) {
    return { type: "rust", srcDir: rustSrc };
  }

  // TypeScript/JS project: has a subdirectory containing package.json
  // (e.g., ui/frontend/package.json)
  try {
    const entries = readdirSync(crateDir);
    for (const entry of entries) {
      const subDir = join(crateDir, entry);
      if (entry === "node_modules" || entry.startsWith(".")) continue;
      try {
        const stat = statSync(subDir);
        if (stat.isDirectory() && existsSync(join(subDir, "package.json"))) {
          return { type: "typescript", srcDir: subDir };
        }
      } catch {
        // Skip inaccessible entries
      }
    }
  } catch {
    // Skip inaccessible directories
  }

  return null;
}

// ---------------------------------------------------------------------------
// Code Metrics Collection - Rust
// ---------------------------------------------------------------------------

function countRsFiles(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    const output = execSync(
      `find "${srcDir}" -name "*.rs" | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

function countRsLinesOfCode(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    const output = execSync(
      `find "${srcDir}" -name "*.rs" -exec cat {} + 2>/dev/null | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

function countRsTests(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    const output = execSync(
      `grep -rE "#\\[(tokio::)?test\\]" "${srcDir}" 2>/dev/null | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

// ---------------------------------------------------------------------------
// Code Metrics Collection - TypeScript/JavaScript
// ---------------------------------------------------------------------------

function countTsFiles(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    const output = execSync(
      `find "${srcDir}" -not -path "*/node_modules/*" \\( -name "*.ts" -o -name "*.tsx" \\) | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

function countTsLinesOfCode(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    const output = execSync(
      `find "${srcDir}" -not -path "*/node_modules/*" \\( -name "*.ts" -o -name "*.tsx" \\) -exec cat {} + 2>/dev/null | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

function countTsTests(srcDir: string): number {
  if (!existsSync(srcDir)) {
    return 0;
  }
  try {
    // Count test files: *.test.ts(x), *.spec.ts(x), and files inside __tests__/
    const output = execSync(
      `find "${srcDir}" -not -path "*/node_modules/*" \\( -name "*.test.ts" -o -name "*.test.tsx" -o -name "*.spec.ts" -o -name "*.spec.tsx" \\) | wc -l`,
      { encoding: "utf-8" }
    );
    return parseInt(output.trim(), 10) || 0;
  } catch {
    return 0;
  }
}

// ---------------------------------------------------------------------------
// Unified Stats Collection
// ---------------------------------------------------------------------------

function collectCrateStats(crateDir: string, crateId: string): CrateStats {
  const project = detectProjectType(crateDir);
  if (!project) {
    return { id: crateId, files: 0, linesOfCode: 0, testCount: 0 };
  }

  if (project.type === "typescript") {
    return {
      id: crateId,
      files: countTsFiles(project.srcDir),
      linesOfCode: countTsLinesOfCode(project.srcDir),
      testCount: countTsTests(project.srcDir),
    };
  }

  // For Rust crates, also count tests in tests/ and benches/ directories
  let testCount = countRsTests(project.srcDir);
  const testsDir = join(crateDir, "tests");
  const benchesDir = join(crateDir, "benches");
  if (existsSync(testsDir)) {
    testCount += countRsTests(testsDir);
  }
  if (existsSync(benchesDir)) {
    testCount += countRsTests(benchesDir);
  }

  return {
    id: crateId,
    files: countRsFiles(project.srcDir),
    linesOfCode: countRsLinesOfCode(project.srcDir),
    testCount,
  };
}

// ---------------------------------------------------------------------------
// TOML to CrateStatus conversion
// ---------------------------------------------------------------------------

const VALID_PHASES = new Set(["planning", "alpha", "beta", "stable"]);

function tomlToCrateStatus(data: TomlData, filePath: string): CrateStatus | null {
  const crate = data["crate"];
  if (!crate) {
    console.error(`[ERROR] Missing [crate] section in ${filePath}`);
    return null;
  }

  const id = crate["id"];
  const name = crate["name"];
  const description = crate["description"];
  const phase = crate["phase"];

  if (typeof id !== "string" || typeof name !== "string") {
    console.error(`[ERROR] Missing required crate.id or crate.name in ${filePath}`);
    return null;
  }

  const resolvedPhase = (typeof phase === "string" && VALID_PHASES.has(phase))
    ? phase as CrateStatus["phase"]
    : "planning";

  const working = toStringArray(data["features.working"]?.["items"]);
  const inDevelopment = toStringArray(data["features.in_development"]?.["items"]);
  const planned = toStringArray(data["features.planned"]?.["items"]);

  const total = working.length + inDevelopment.length + planned.length;
  const completion = total > 0 ? Math.round((working.length / total) * 100) : 0;

  return {
    id,
    name,
    description: typeof description === "string" ? description : "",
    phase: resolvedPhase,
    features: { working, inDevelopment, planned },
    completion,
  };
}

function toStringArray(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.filter((v): v is string => typeof v === "string");
  }
  return [];
}

// ---------------------------------------------------------------------------
// The eight rules: [rule.N] of the root crate-status.toml
// ---------------------------------------------------------------------------

// Throws when a rule claims to hold without a scenario of the gate, or names one that is not run.
export function readRules(data: TomlData, gate: string): Rule[] {
  const run = new Set(/^scenarios=\((.*)\)$/m.exec(gate)?.[1].split(" "));
  const tables = Object.keys(data).filter((table) => table.startsWith("rule."));
  return tables.map((table, index) => {
    const { says, state, shown_by, open } = data[table];
    const shownBy = toStringArray(shown_by);
    const unknown = shownBy.filter((scenario) => !run.has(scenario));
    if (table !== `rule.${index + 1}` || typeof says !== "string" || typeof open !== "string") {
      throw new Error(`[${table}]: rules are numbered from 1, and have says and open`);
    }
    if ((state !== "holds" && state !== "missing") || (state === "holds") !== shownBy.length > 0) {
      throw new Error(`[${table}]: state is holds, with shown_by, or missing, without`);
    }
    if (unknown.length > 0) {
      throw new Error(`[${table}]: tests/e2e/run.sh does not run ${unknown.join(", ")}`);
    }
    return { id: index + 1, says, state, shownBy, open };
  });
}

// ---------------------------------------------------------------------------
// Output generation
// ---------------------------------------------------------------------------

function generateStatusTs(statuses: CrateStatus[]): string {
  const lines: string[] = [
    "// AUTO-GENERATED by scripts/sync-status.ts",
    "// DO NOT EDIT - update crate-status.toml files instead",
    "",
    'export interface CrateStatus {',
    '  id: string;',
    '  name: string;',
    '  description: string;',
    '  phase: "planning" | "alpha" | "beta" | "stable";',
    '  features: {',
    '    working: string[];',
    '    inDevelopment: string[];',
    '    planned: string[];',
    '  };',
    '  completion: number;',
    '}',
    "",
    `export const crateStatuses: CrateStatus[] = ${formatJson(statuses)};`,
    "",
  ];
  return lines.join("\n");
}

function generateRulesTs(rules: Rule[]): string {
  return [
    "// AUTO-GENERATED by scripts/sync-status.ts",
    "// DO NOT EDIT - update the rules in the root crate-status.toml instead",
    "",
    "export interface Rule {",
    "  id: number;",
    "  says: string;",
    '  state: "holds" | "missing";',
    "  shownBy: string[];",
    "  open: string;",
    "}",
    "",
    `export const rules: Rule[] = ${formatJson(rules)};`,
    "",
  ].join("\n");
}

function generateStatsTs(stats: CrateStats[]): string {
  const totalFiles = stats.reduce((sum, s) => sum + s.files, 0);
  const totalLines = stats.reduce((sum, s) => sum + s.linesOfCode, 0);
  const totalTests = stats.reduce((sum, s) => sum + s.testCount, 0);

  const totalStats = {
    totalFiles,
    totalLines,
    totalTests,
    crateCount: stats.length,
  };

  const lines: string[] = [
    "// AUTO-GENERATED by scripts/sync-status.ts",
    "// DO NOT EDIT - derived from codebase metrics",
    "",
    "export interface CrateStats {",
    "  id: string;",
    "  files: number;",
    "  linesOfCode: number;",
    "  testCount: number;",
    "}",
    "",
    `export const crateStats: CrateStats[] = ${formatJson(stats)};`,
    "",
    `export const totalStats = ${formatJson(totalStats)};`,
    "",
  ];
  return lines.join("\n");
}

function formatJson(value: unknown): string {
  return JSON.stringify(value, null, 2);
}

// ---------------------------------------------------------------------------
// Roadmap validation (optional)
// ---------------------------------------------------------------------------

function validateRoadmapReferences(
  outputDir: string,
  validIds: Set<string>
): void {
  const roadmapPath = join(outputDir, "roadmap.ts");
  if (!existsSync(roadmapPath)) {
    return;
  }

  console.log("[INFO] Validating roadmap references...");
  try {
    const content = readFileSync(roadmapPath, "utf-8");
    // Match id: "..." patterns in the roadmap file
    const idMatches = content.matchAll(/id:\s*"([^"]+)"/g);
    for (const match of idMatches) {
      const refId = match[1];
      if (!validIds.has(refId)) {
        console.warn(`[WARN] Roadmap references unknown crate ID: "${refId}"`);
      }
    }
  } catch (err) {
    console.warn(`[WARN] Could not read roadmap.ts for validation: ${err}`);
  }
}

// ---------------------------------------------------------------------------
// Directory scanning
// ---------------------------------------------------------------------------

function findCrateDirectories(coreDir: string): string[] {
  const entries = readdirSync(coreDir);
  const dirs: string[] = [];

  for (const entry of entries) {
    const fullPath = join(coreDir, entry);
    try {
      const stat = statSync(fullPath);
      if (stat.isDirectory() && !entry.startsWith(".") && entry !== "node_modules") {
        dirs.push(fullPath);
      }
    } catch {
      // Skip inaccessible directories
    }
  }

  return dirs.sort();
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

function main(): void {
  const coreDir = resolve(join(import.meta.dirname ?? ".", ".."));
  const outputDir = join(coreDir, "scripts", "output");

  console.log(`[INFO] Core directory: ${coreDir}`);
  console.log(`[INFO] Output directory: ${outputDir}`);

  // Ensure output directory exists
  if (!existsSync(outputDir)) {
    mkdirSync(outputDir, { recursive: true });
  }

  // No timestamp in output - prevents false-positive staleness in pre-push hook
  const crateDirs = findCrateDirectories(coreDir);
  const statuses: CrateStatus[] = [];
  const stats: CrateStats[] = [];
  let rules: Rule[] = [];
  let hasErrors = false;
  let tomlCount = 0;

  // Check for root-level crate-status.toml (repo-wide milestones)
  const rootTomlPath = join(coreDir, "crate-status.toml");
  if (existsSync(rootTomlPath)) {
    tomlCount++;
    try {
      const content = readFileSync(rootTomlPath, "utf-8");
      const data = parseToml(content, rootTomlPath);
      const status = tomlToCrateStatus(data, rootTomlPath);
      rules = readRules(data, readFileSync(join(coreDir, "tests", "e2e", "run.sh"), "utf-8"));
      if (status) {
        statuses.push(status);
        // No code stats for root-level meta entry
      } else {
        hasErrors = true;
      }
    } catch (err) {
      console.error(`[ERROR] Failed to parse ${rootTomlPath}: ${err}`);
      hasErrors = true;
    }
  }

  for (const crateDir of crateDirs) {
    const dirName = crateDir.split("/").pop() ?? "";
    const tomlPath = join(crateDir, "crate-status.toml");

    // Skip directories that are not a recognized project (no src/ or package.json)
    const project = detectProjectType(crateDir);
    if (!project) {
      continue;
    }

    // Try to read crate-status.toml
    if (existsSync(tomlPath)) {
      tomlCount++;
      try {
        const content = readFileSync(tomlPath, "utf-8");
        const data = parseToml(content, tomlPath);
        const status = tomlToCrateStatus(data, tomlPath);

        if (status) {
          statuses.push(status);
          const crateMetrics = collectCrateStats(crateDir, status.id);
          stats.push(crateMetrics);
        } else {
          hasErrors = true;
        }
      } catch (err) {
        console.error(`[ERROR] Failed to parse ${tomlPath}: ${err}`);
        hasErrors = true;
      }
    } else {
      console.warn(`[WARN] No crate-status.toml found in ${dirName}/`);

      // Still collect code stats using the directory name as ID
      const crateMetrics = collectCrateStats(crateDir, dirName);
      if (crateMetrics.files > 0) {
        stats.push(crateMetrics);
      }
    }
  }

  console.log(`[INFO] Found ${tomlCount} crate-status.toml files`);
  console.log(`[INFO] Parsed ${statuses.length} crate statuses`);
  console.log(`[INFO] Collected stats for ${stats.length} crates`);

  // Fail closed: never write output that is missing a crate or a list
  if (hasErrors) {
    console.error("\n[ERROR] Some crate-status.toml files had errors (see above); outputs not written");
    process.exit(1);
  }

  // Sort by id for deterministic output
  statuses.sort((a, b) => a.id.localeCompare(b.id));
  stats.sort((a, b) => a.id.localeCompare(b.id));

  // Write output files
  const statusPath = join(outputDir, "status.ts");
  const statsPath = join(outputDir, "stats.ts");

  writeFileSync(statusPath, generateStatusTs(statuses), "utf-8");
  console.log(`[INFO] Wrote ${statusPath}`);

  const rulesPath = join(outputDir, "rules.ts");
  writeFileSync(rulesPath, generateRulesTs(rules), "utf-8");
  console.log(`[INFO] Wrote ${rulesPath}`);

  writeFileSync(statsPath, generateStatsTs(stats), "utf-8");
  console.log(`[INFO] Wrote ${statsPath}`);

  // Validate roadmap references
  const validIds = new Set(statuses.map((s) => s.id));
  validateRoadmapReferences(outputDir, validIds);

  // Summary
  const totalFiles = stats.reduce((sum, s) => sum + s.files, 0);
  const totalLines = stats.reduce((sum, s) => sum + s.linesOfCode, 0);
  const totalTests = stats.reduce((sum, s) => sum + s.testCount, 0);

  console.log("");
  console.log("--- Summary ---");
  console.log(`Crates with status: ${statuses.length}`);
  console.log(`Crates with stats:  ${stats.length}`);
  console.log(`Total source files: ${totalFiles}`);
  console.log(`Total lines of code: ${totalLines}`);
  console.log(`Total tests:        ${totalTests}`);

  process.exit(0);
}

// Run only as the entry point, so tests can import parseToml
if (import.meta.main) {
  main();
}
