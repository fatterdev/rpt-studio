// API reference build: rustdoc for the Rust workspace, TypeDoc for the
// @rpt-studio/runtime package and the machine IR schema, all copied into
// site/public/api/ BEFORE `astro build` so Pagefind indexes them and the site
// links resolve.
//
//   public/api/rust/               cargo doc --workspace --no-deps (+ crate index)
//   public/api/runtime/            TypeDoc (extension/runtime/src)
//   public/api/schema/ir-schema-v2.json   the machine schema (docs/formats/)
//
// The readable schema page is src/pages/api/schema/ir/index.astro; it reads the
// same JSON at build time. Deterministic: rustdoc/TypeDoc emit no timestamps,
// and the generated crate index is a pure function of the crate list.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import { spawnSync } from "node:child_process";
import { itemBySource } from "../src/data/manifest.mjs";
import { site, withBase } from "../src/data/site.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const repoRoot = path.resolve(siteRoot, "..");
const apiRoot = path.join(siteRoot, "public", "api");
const rustRoot = path.join(apiRoot, "rust");
const runtimeRoot = path.join(apiRoot, "runtime");
const schemaRoot = path.join(apiRoot, "schema");

function fail(message) {
  console.error(`build-api: ${message}`);
  process.exit(1);
}

function run(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, stdio: "inherit" });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

function walk(directory, result = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(absolute, result);
    else if (entry.isFile()) result.push(absolute);
  }
  return result;
}

function escapeHtml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

fs.rmSync(apiRoot, { recursive: true, force: true });
fs.mkdirSync(apiRoot, { recursive: true });

// --- Rustdoc ---------------------------------------------------------------
let docRoot = path.join(repoRoot, "target", "doc");
console.log("build-api: cargo doc --workspace --no-deps");
let status = run("cargo", ["doc", "--workspace", "--no-deps"], repoRoot);
if (status !== 0) {
  // A wasm-only crate may refuse to document on the host; retry on the wasm
  // target the workspace already builds for (rustup target add if needed).
  console.warn("build-api: host cargo doc failed; retrying for wasm32-unknown-unknown");
  status = run(
    "cargo",
    ["doc", "--workspace", "--no-deps", "--target", "wasm32-unknown-unknown"],
    repoRoot
  );
  docRoot = path.join(repoRoot, "target", "wasm32-unknown-unknown", "doc");
}
if (status !== 0) fail("cargo doc failed on the host and on wasm32-unknown-unknown");
if (!fs.existsSync(docRoot)) fail(`rustdoc output not found: ${path.relative(repoRoot, docRoot)}`);

fs.cpSync(docRoot, rustRoot, { recursive: true });

const crateDirs = fs
  .readdirSync(rustRoot, { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && fs.existsSync(path.join(rustRoot, entry.name, "index.html")))
  .map((entry) => entry.name)
  .sort();

if (crateDirs.length === 0) fail("rustdoc output carries no crate documentation");

function crateDescription(crateDir) {
  const manifest = path.join(repoRoot, "crates", crateDir.replace(/_/g, "-"), "Cargo.toml");
  if (!fs.existsSync(manifest)) return "";
  const match = fs.readFileSync(manifest, "utf8").match(/^description\s*=\s*"([^"]+)"/m);
  return match ? match[1] : "";
}

// rustdoc does not emit a workspace index page for `--workspace`; write a
// static one (no scripts) so /api/rust/ is a real landing page.
const crateLinks = crateDirs
  .map((crate) => {
    const description = crateDescription(crate);
    const note = description ? `<span>${escapeHtml(description)}</span>` : "";
    return `      <li><a href="${crate}/index.html"><code>${escapeHtml(
      crate
    )}</code></a>${note}</li>`;
  })
  .join("\n");

const rustIndex = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>rpt-studio — Rust API</title>
    <meta name="description" content="rustdoc for the rpt-studio Rust workspace (${crateDirs.length} crates)." />
    <style>
      :root { color-scheme: dark; }
      body { margin: 0; padding: 3rem 1.5rem; background: #0b1220; color: #f7f5f0;
        font: 16px/1.6 ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
      main { max-width: 46rem; margin: 0 auto; }
      h1 { font-size: clamp(1.8rem, 4vw, 2.4rem); letter-spacing: -0.02em; margin: 0 0 0.5rem; }
      p { color: #8fa0bf; margin: 0 0 2rem; }
      a { color: #fbbf24; }
      a:focus-visible { outline: 2px solid #fbbf24; outline-offset: 2px; }
      ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 0.75rem; }
      li { display: grid; gap: 0.15rem; padding: 0.9rem 1rem; border: 1px solid #22304a;
        border-radius: 0.6rem; background: #111a2b; }
      li span { color: #8fa0bf; font-size: 0.9rem; }
      code { font-family: ui-monospace, SFMono-Regular, Consolas, monospace; font-size: 1.05rem; }
    </style>
  </head>
  <body>
    <main>
      <h1>Rust API</h1>
      <p>rustdoc for the ${crateDirs.length} crates of the ${escapeHtml(site.name)} workspace,
        generated with <code>cargo doc</code> from the workspace sources. Internal items are not
        published.</p>
      <ul>
${crateLinks}
      </ul>
    </main>
  </body>
</html>
`;
fs.writeFileSync(path.join(rustRoot, "index.html"), rustIndex, "utf8");

// Rustdoc renders Markdown links from doc comments verbatim: a `../../docs/
// LOSS-MAP.md` target is a repository path, not a site path. Map every such
// link onto the published route when the manifest owns the document; leave
// anything else alone so a genuinely missing file stays visible to check-links.
function rewriteRepoDocLinks(file) {
  const relative = path.relative(rustRoot, file).split(path.sep).join("/");
  const directory = path.posix.dirname(relative);
  const html = fs.readFileSync(file, "utf8");
  let changed = false;
  const next = html.replace(/href="([^"]+)"/g, (match, href) => {
    if (/^(?:[a-z][a-z0-9+.-]*:|\/\/|#)/i.test(href)) return match;
    const hashIndex = href.search(/[?#]/);
    const pathname = hashIndex === -1 ? href : href.slice(0, hashIndex);
    const suffix = hashIndex === -1 ? "" : href.slice(hashIndex);
    const resolved = path.posix.normalize(path.posix.join(directory, pathname));
    // Doc comments are written against the source file, not the rendered page:
    // `../../docs/LOSS-MAP.md` means the repository `docs/LOSS-MAP.md`.
    const stripped = pathname.replace(/^(?:\.\.\/)+/, "");
    const item = itemBySource.get(resolved) ?? itemBySource.get(stripped);
    if (!item) return match;
    changed = true;
    return `href="${withBase(`/${item.slug}/`)}${suffix}"`;
  });
  if (changed) fs.writeFileSync(file, next, "utf8");
}

for (const file of walk(rustRoot)) {
  if (file.endsWith(".html")) rewriteRepoDocLinks(file);
}

// --- TypeDoc ---------------------------------------------------------------
console.log("build-api: typedoc extension/runtime/src");
const typedocBin = path.join(siteRoot, "node_modules", "typedoc", "bin", "typedoc");
if (!fs.existsSync(typedocBin)) fail("typedoc is not installed (npm ci in site/)");

const typedocArgs = [
  typedocBin,
  "--entryPoints",
  // TypeDoc treats entry points as globs and rejects Windows separators.
  "extension/runtime/src/index.ts",
  "extension/runtime/src/pageTokens.ts",
  "--tsconfig",
  path.join(repoRoot, "extension", "runtime", "tsconfig.json"),
  "--out",
  runtimeRoot,
  "--name",
  "@rpt-studio/runtime",
  "--readme",
  "none",
  "--disableSources",
  "--hideGenerator",
  "--validation.notExported",
  "false",
  "--cleanOutputDir",
];

status = run(process.execPath, typedocArgs, repoRoot);
if (status !== 0) {
  // Without the generated wasm glue (extension/runtime/wasm/, gitignored and
  // produced by `npm run build:wasm:web`) the module import cannot be resolved.
  // Documenting the public surface is still possible: skip the type errors, keep
  // every exported declaration. Local runs with the wasm build keep full checks.
  console.warn(
    "build-api: typedoc failed (missing wasm glue or type errors); retrying with --skipErrorChecking"
  );
  status = run(process.execPath, [...typedocArgs, "--skipErrorChecking"], repoRoot);
}
if (status !== 0) fail("typedoc failed");

if (!fs.existsSync(path.join(runtimeRoot, "index.html"))) {
  fail("typedoc produced no index.html");
}

// --- IR schema -------------------------------------------------------------
const schemaSource = path.join(repoRoot, "docs", "formats", "ir-schema-v2.json");
if (!fs.existsSync(schemaSource)) fail("docs/formats/ir-schema-v2.json is missing");
const schema = JSON.parse(fs.readFileSync(schemaSource, "utf8"));
if (!schema.$schema || !schema.properties) fail("ir-schema-v2.json is not a JSON Schema document");
fs.mkdirSync(schemaRoot, { recursive: true });
fs.copyFileSync(schemaSource, path.join(schemaRoot, "ir-schema-v2.json"));

const rustFiles = walk(rustRoot).length;
const runtimeFiles = walk(runtimeRoot).length;
const rustBytes = walk(rustRoot).reduce((total, file) => total + fs.statSync(file).size, 0);

console.log(
  `build-api: rustdoc ${crateDirs.length} crate(s), ${rustFiles} file(s), ` +
    `${(rustBytes / 1024 / 1024).toFixed(1)} MiB; typedoc ${runtimeFiles} file(s); ` +
    `schema ${(fs.statSync(schemaSource).size / 1024).toFixed(0)} KiB`
);
