// Optimizes every generated wasm artifact with Binaryen's wasm-opt -Oz.
//
// The wasm-pack output keeps a large `name` custom section (function names) and
// unoptimized code; `-Oz` strips it and shrinks the bundles substantially
// (runtime/import ~55-58% on the current build). The JS glue and the
// wasm-bindgen ABI are unchanged — the full extension suite runs against the
// optimized artifacts.
//
// PR6 measured the flag matrix on copies (see docs/PACKAGING.md): -Oz already
// runs the size passes (strip-debug/dwarf, remove-unused-*, vacuum, dce,
// memory-packing); extra flags changed the output by <0.1% or regressed it.
// Feature-gated passes (`--all-features`, `--enable-gc`)
// save ~6% but emit `stringref`/`call_ref`, which Node 20/Electron 29 cannot
// compile — rejected. Plain `-Oz` stays the safe set.
//
// Run after every wasm-pack build (`npm run build:wasm` / `build:wasm:web`).
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, renameSync, rmSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const cli = path.join(root, "node_modules", "wasm-opt", "dist", "cli.js");
if (!existsSync(cli)) {
  console.error(
    "wasm-opt is not installed; run `npm install` in extension/ (devDependency wasm-opt)."
  );
  process.exit(1);
}

// Scope the pass to the artifacts the caller just built (`node` for
// `build:wasm`, `web` for `build:wasm:web`; no argument = all). A second -Oz
// pass is not idempotent, so optimizing the other build's artifacts would make
// sizes depend on build order and break the budget gate's reproducibility.
// `runtime/dist/rpt-runtime.wasm` is a copy made by runtime/build.mjs from the
// already-optimized `runtime/wasm` output, so it is never optimized directly.
const scope = process.argv[2] ?? "all";
const groups = {
  node: ["vendor/rpt-import", "vendor/rpt-export", "vendor/rpt-runtime"],
  web: ["runtime/wasm"],
  all: ["vendor/rpt-import", "vendor/rpt-export", "vendor/rpt-runtime", "runtime/wasm"],
};
if (!(scope in groups)) {
  console.error(`unknown wasm target scope "${scope}" (use node, web or all)`);
  process.exit(1);
}
const targets = [];
for (const dir of groups[scope]) {
  const absolute = path.join(root, dir);
  if (!existsSync(absolute)) continue;
  for (const name of readdirSync(absolute)) {
    if (name.endsWith("_bg.wasm")) targets.push(path.join(absolute, name));
  }
}

if (targets.length === 0) {
  console.error("no wasm artifacts found; run the wasm-pack builds first");
  process.exit(1);
}

for (const file of targets) {
  const before = statSync(file).size;
  const optimized = `${file}.opt`;
  try {
    execFileSync(process.execPath, [cli, "-Oz", file, "-o", optimized], {
      stdio: "inherit",
    });
    renameSync(optimized, file);
  } catch (error) {
    rmSync(optimized, { force: true });
    throw error;
  }
  const after = statSync(file).size;
  const percent = ((after - before) / before) * 100;
  console.log(
    `  ${path.relative(root, file)}: ${before} -> ${after} bytes (${percent.toFixed(1)}%)`
  );
}
