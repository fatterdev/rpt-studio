// Optimizes every committed wasm artifact with Binaryen's wasm-opt -Oz.
//
// The wasm-pack output keeps a large `name` custom section (function names) and
// unoptimized code; `-Oz` strips it and shrinks the bundles substantially
// (runtime/import ~35% on the wave-1 build). The JS glue and the wasm-bindgen
// ABI are unchanged — the full extension suite runs against the optimized
// artifacts.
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

const targets = [];
for (const dir of ["vendor/rpt-import", "vendor/rpt-export", "vendor/rpt-runtime", "runtime/wasm"]) {
  const absolute = path.join(root, dir);
  if (!existsSync(absolute)) continue;
  for (const name of readdirSync(absolute)) {
    if (name.endsWith("_bg.wasm")) targets.push(path.join(absolute, name));
  }
}
const distWasm = path.join(root, "runtime", "dist", "rpt-runtime.wasm");
if (existsSync(distWasm)) targets.push(distWasm);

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
