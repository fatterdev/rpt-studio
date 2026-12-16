// Copies the web runtime into the site's playground asset folder before the
// Astro build:
//
//   public/playground/runtime/index.js        @rpt-studio/runtime facade
//   public/playground/runtime/rpt-runtime.wasm  the WASM interpreter
//
// Both files are generated (gitignored). The playground imports index.js at
// view time and passes the wasm bytes to createRuntime({ wasm }) — the same
// contract as extension/runtime/test/local.mjs and scripts/build-examples.mjs.
//
// A checkout without the built runtime still builds the site: this script warns
// and removes the stale copy, and /playground/ renders a "not part of this
// build" notice. REQUIRE_RUNTIME=1 (CI) turns the missing runtime into a hard
// failure, exactly like build-examples.mjs.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const repoRoot = path.resolve(siteRoot, "..");
const runtimeDist = path.join(repoRoot, "extension", "runtime", "dist");
const sourceIndex = path.join(runtimeDist, "index.js");
const sourceWasm = path.join(runtimeDist, "rpt-runtime.wasm");
const outputDir = path.join(siteRoot, "public", "playground", "runtime");
const outputIndex = path.join(outputDir, "index.js");
const outputWasm = path.join(outputDir, "rpt-runtime.wasm");
const requireRuntime = ["1", "true"].includes(
  String(process.env.REQUIRE_RUNTIME ?? "").toLowerCase()
);

function fail(message) {
  console.error(`build-playground: ${message}`);
  process.exit(1);
}

function formatBytes(bytes) {
  return bytes >= 1024 * 1024
    ? `${(bytes / (1024 * 1024)).toFixed(2)} MiB`
    : `${(bytes / 1024).toFixed(1)} KiB`;
}

// Always start clean: a stale runtime from an earlier checkout must never be
// published next to a page that was built without one.
fs.rmSync(outputDir, { recursive: true, force: true });

const missing = [
  !fs.existsSync(sourceIndex) ? path.relative(repoRoot, sourceIndex) : null,
  !fs.existsSync(sourceWasm) ? path.relative(repoRoot, sourceWasm) : null,
].filter(Boolean);

if (missing.length > 0) {
  if (requireRuntime) {
    fail(
      `the web runtime is missing (${missing.join(", ")}). ` +
        "Run `cd extension && npm run bootstrap && npm run build:wasm:web` before the site build."
    );
  }
  console.warn(
    `build-playground: the web runtime is missing (${missing.join(", ")}); ` +
      "the playground will show a notice. Run `cd extension && npm run bootstrap && npm run build:wasm:web`."
  );
  process.exit(0);
}

const glue = fs.readFileSync(sourceIndex);
const wasm = fs.readFileSync(sourceWasm);

// The page passes the wasm bytes to createRuntime({ wasm }); the glue still has
// to be the facade that exports createRuntime and references its sibling wasm.
if (!/\bcreateRuntime\b/.test(glue.toString("utf8"))) {
  fail(`${path.relative(repoRoot, sourceIndex)} does not export createRuntime`);
}
if (!glue.toString("utf8").includes("rpt-runtime.wasm")) {
  fail(`${path.relative(repoRoot, sourceIndex)} does not reference rpt-runtime.wasm`);
}
// No eval/new Function in the vendored runtime: the playground runs under the
// same "local scripts only, no dynamic code" constraint as the rest of the site.
if (/\beval\s*\(|new\s+Function\s*\(/.test(glue.toString("utf8"))) {
  fail(`${path.relative(repoRoot, sourceIndex)} contains eval()/new Function()`);
}
if (wasm.subarray(0, 4).toString("latin1") !== "\0asm") {
  fail(`${path.relative(repoRoot, sourceWasm)} is not a WebAssembly module`);
}

fs.mkdirSync(outputDir, { recursive: true });
fs.writeFileSync(outputIndex, glue);
fs.writeFileSync(outputWasm, wasm);

console.log(
  `build-playground: runtime ${formatBytes(glue.length)} + wasm ${formatBytes(wasm.length)} ` +
    `= ${formatBytes(glue.length + wasm.length)} -> public/playground/runtime/`
);
