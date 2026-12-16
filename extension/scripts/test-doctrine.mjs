// Doctrine gate (D018 / CE6): the retired doctrine vocabulary has zero
// occurrences. The gate scans the same roots as the repo-wide `rg` check; the
// pattern is assembled at runtime so this file never matches itself.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");

const PATTERN = `${["hon", "est"].join("")}|${["on", "est"].join("")}`;
const MATCH = new RegExp(PATTERN, "gi");

// Scan roots (D018 / CE1, tightened in CE6). `extension/README.md` is included
// alongside the directories the work package names: it is public documentation.
const ROOTS = [
  "AGENTS.md",
  "README.md",
  "docs",
  "crates",
  "extension/src",
  "extension/webview/src",
  "extension/scripts",
  "extension/runtime",
  "extension/README.md",
];
// `wasm` under extension/runtime is wasm-pack build output, not source: its
// glue repeats doc comments from the Rust crates already scanned.
const IGNORED_DIRS = new Set(["node_modules", "target", "vendor", "dist", ".git", "wasm"]);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

/** @returns {Map<string, number>} repo-relative POSIX path -> occurrence count */
function scan() {
  const counts = new Map();
  const walk = (abs) => {
    const stat = fs.statSync(abs);
    if (stat.isDirectory()) {
      for (const entry of fs.readdirSync(abs, { withFileTypes: true })) {
        if (entry.isDirectory() && IGNORED_DIRS.has(entry.name)) continue;
        walk(path.join(abs, entry.name));
      }
      return;
    }
    if (!stat.isFile()) return;
    const bytes = fs.readFileSync(abs);
    // Mirror rg: binary files (NUL bytes) are not text occurrences.
    if (bytes.includes(0)) return;
    const text = bytes.toString("utf8");
    const matches = text.match(MATCH);
    if (matches) counts.set(path.relative(repoRoot, abs).replaceAll("\\", "/"), matches.length);
  };
  for (const root of ROOTS) walk(path.join(repoRoot, root));
  return counts;
}

const counts = scan();
const total = [...counts.values()].reduce((sum, n) => sum + n, 0);
const files = [...counts.keys()].sort();

check(
  "the retired doctrine vocabulary has zero occurrences",
  total === 0,
  files.length === 0 ? "clean" : `${total} in ${files.length} file(s): ${files.join(", ")}`,
);

if (failed > 0) process.exit(1);
