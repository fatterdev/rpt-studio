// Playground data: the embedded sample and the copied runtime assets.
//
// The playground is a client-side page: the template and data of the sample are
// embedded into the built HTML at build time (no fetch), and the runtime glue +
// wasm are copied to public/playground/runtime/ by scripts/build-playground.mjs
// before Astro runs. This module only reads those build inputs; it never loads
// the runtime itself.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));

/**
 * The site root, resolved without relying on `import.meta.url`: Astro bundles
 * this module for the page build, so the bundled URL no longer points at
 * site/src/data. Both entry points (the site scripts and Astro) run with the
 * site directory as cwd; the repo root is accepted too. The URL-based fallback
 * keeps a direct `node site/scripts/...` working.
 */
function resolveSiteRoot() {
  const candidates = [process.cwd(), path.resolve(process.cwd(), "site")];
  for (const candidate of candidates) {
    const manifest = path.join(candidate, "package.json");
    if (!fs.existsSync(manifest)) continue;
    try {
      if (JSON.parse(fs.readFileSync(manifest, "utf8")).name === "@rpt-studio/site") {
        return candidate;
      }
    } catch {
      // Not the site package; keep looking.
    }
  }
  return path.resolve(here, "..", "..");
}

const siteRoot = resolveSiteRoot();
const repoRoot = path.resolve(siteRoot, "..");

/** Where build-playground.mjs copies the runtime (gitignored, generated). */
export const playgroundRuntimeDir = path.join(siteRoot, "public", "playground", "runtime");
export const playgroundRuntimeFiles = {
  index: path.join(playgroundRuntimeDir, "index.js"),
  wasm: path.join(playgroundRuntimeDir, "rpt-runtime.wasm"),
};

/** The sample embedded into /playground/: no request, no external asset. */
export const playgroundPresetSource = {
  id: "periods",
  title: "Periods and conditional styles",
  source: "samples/periods/report.rpts",
  dataSource: "samples/periods/sample-data.json",
};

function readJson(relative) {
  const absolute = path.join(repoRoot, relative);
  if (!fs.existsSync(absolute)) {
    throw new Error(`playground preset file does not exist: ${relative}`);
  }
  const text = fs.readFileSync(absolute, "utf8").replace(/^\uFEFF/, "");
  try {
    return JSON.parse(text);
  } catch (error) {
    throw new Error(`playground preset file is not valid JSON: ${relative} (${error.message})`);
  }
}

/**
 * Reads the preset template and data. The caller embeds the returned values in
 * the page; the client never fetches samples/ at view time.
 */
export function readPlaygroundPreset() {
  return {
    ...playgroundPresetSource,
    template: readJson(playgroundPresetSource.source),
    data: readJson(playgroundPresetSource.dataSource),
  };
}

/**
 * The copied runtime assets, when build-playground.mjs ran with a built web
 * runtime. A local checkout without the runtime still builds the page; it
 * renders the "not part of this build" notice instead of a broken preview.
 */
export function readPlaygroundRuntime() {
  const sizeOf = (file) => {
    try {
      return fs.statSync(file).size;
    } catch {
      return 0;
    }
  };
  const index = sizeOf(playgroundRuntimeFiles.index);
  const wasm = sizeOf(playgroundRuntimeFiles.wasm);
  return {
    available: index > 0 && wasm > 0,
    bytes: { index, wasm, total: index + wasm },
  };
}
