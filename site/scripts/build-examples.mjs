// Generated examples: render the `.rpts` samples with the Node runtime and
// publish a self-contained preview, a byte-direct PDF, the template, the data
// and the diagnostics for each one.
//
//   public/examples/<id>/index.html     runtime HTML, CSS inline, print-ready
//   public/examples/<id>/<id>.pdf       byte-direct PDF 1.4
//   public/examples/<id>/template.rpts  the source document
//   public/examples/<id>/data.json      the data the preview was rendered with
//   public/examples/<id>/meta.json      warnings, errors, pages, byte sizes
//   public/examples/sources/<file>      the legacy import fixtures (downloads)
//   .cache/examples.json                build status read by the Astro pages
//
// The runtime is the same one extension/runtime/test/local.mjs exercises:
// extension/runtime/dist/index.js + extension/runtime/wasm/rpt-runtime_bg.wasm,
// initialised from bytes (no fetch). Output is deterministic — no timestamps,
// stable JSON key order — and two consecutive builds are byte-identical.
//
// When the runtime is not built, a local run warns and publishes only the legacy
// sources; REQUIRE_RUNTIME=1 (CI) turns the missing runtime into a hard failure.
import fs from "node:fs";
import path from "node:path";
import url, { pathToFileURL } from "node:url";
import { examples, legacySources, examplesStatusFile } from "../src/data/examples.mjs";
import { assertPublishable, readAllowlist } from "./rewrite-links.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const repoRoot = path.resolve(siteRoot, "..");
const publicRoot = path.join(siteRoot, "public", "examples");
const runtimeIndex = path.join(repoRoot, "extension", "runtime", "dist", "index.js");
const runtimeWasm = path.join(repoRoot, "extension", "runtime", "wasm", "rpt-runtime_bg.wasm");
const requireRuntime = ["1", "true"].includes(
  String(process.env.REQUIRE_RUNTIME ?? "").toLowerCase()
);
const allowlist = readAllowlist(repoRoot);

function fail(message) {
  console.error(`build-examples: ${message}`);
  process.exit(1);
}

/** The sample corpus is publishable only through the repository allowlist. */
function assertPublic(source, context) {
  try {
    assertPublishable(source, allowlist, context);
  } catch (error) {
    fail(error.message);
  }
}

function normalizeText(value) {
  return value.replace(/\r\n?/g, "\n");
}

function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`, "utf8");
}

function resetExamples() {
  fs.rmSync(publicRoot, { recursive: true, force: true });
  fs.mkdirSync(publicRoot, { recursive: true });
}

/** Copy every legacy import fixture next to the examples (downloads only). */
function copyLegacySources() {
  const copied = [];
  for (const legacy of legacySources) {
    assertPublic(legacy.source, `legacy source ${legacy.id}`);
    const source = path.join(repoRoot, legacy.source);
    if (!fs.existsSync(source)) {
      fail(`legacy source does not exist: ${legacy.source}`);
    }
    const destination = path.join(publicRoot, "sources", legacy.download);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.copyFileSync(source, destination);
    copied.push(legacy.source);
  }
  return copied;
}

function writeStatus({ rendered, formatVersions, renderedExamples, legacy }) {
  writeJson(examplesStatusFile, {
    schemaVersion: 1,
    rendered,
    formatVersions,
    examples: renderedExamples,
    legacySources: legacy,
  });
}

/**
 * The runtime emits a complete document with its CSS in a <style> block. The
 * only addition is the viewport meta so the preview is readable on a phone;
 * every resource stays inline and no request is made.
 */
function prepareHtml(html) {
  let output = normalizeText(html);
  if (/<meta\s+name="viewport"/i.test(output)) return output;
  const viewport = '<meta name="viewport" content="width=device-width, initial-scale=1">';
  if (/<meta charset="utf-8">/i.test(output)) {
    output = output.replace(/(<meta charset="utf-8">)/i, `$1\n  ${viewport}`);
  } else {
    output = output.replace(/<head>/i, `<head>\n  ${viewport}`);
  }
  return output;
}

/** No preview may load a script, stylesheet, image or font from the network. */
function assertNoNetwork(html, id) {
  const forbidden = [
    { pattern: /<script\b[^>]*\bsrc\s*=/i, what: "a script src" },
    { pattern: /<link\b[^>]*\bhref\s*=/i, what: "a link href" },
    { pattern: /<img\b[^>]*\bsrc\s*=\s*["']?https?:/i, what: "a remote image" },
    { pattern: /<img\b[^>]*\bsrcset\s*=\s*["'][^"']*https?:/i, what: "a remote srcset" },
    { pattern: /<source\b[^>]*\bsrc(?:set)?\s*=/i, what: "a media source" },
    { pattern: /<iframe\b/i, what: "an iframe" },
    { pattern: /@import\b/i, what: "a CSS @import" },
    { pattern: /url\(\s*["']?https?:/i, what: "a remote CSS url()" },
  ];
  for (const { pattern, what } of forbidden) {
    if (pattern.test(html)) fail(`${id}: generated HTML contains ${what}`);
  }
}

function pdfPageCount(bytes) {
  const text = Buffer.from(bytes).toString("latin1");
  const counts = [...text.matchAll(/\/Type\s*\/Pages\b[\s\S]{0,200}?\/Count\s+(\d+)/g)].map(
    (match) => Number(match[1])
  );
  if (counts.length > 0) return Math.max(...counts);
  return (text.match(/\/Type\s*\/Page\b/g) ?? []).length;
}

function assertPdf(bytes, id) {
  const text = Buffer.from(bytes).toString("latin1");
  if (!text.startsWith("%PDF-")) fail(`${id}: PDF does not start with %PDF-`);
  if (!text.trimEnd().endsWith("%%EOF")) fail(`${id}: PDF does not end with %%EOF`);
  const pages = pdfPageCount(bytes);
  if (pages < 1) fail(`${id}: PDF reports no pages`);
  return pages;
}

function diagnosticsEqual(left, right) {
  return JSON.stringify(left) === JSON.stringify(right);
}

function renderExample(runtime, example) {
  assertPublic(example.source, `example ${example.id}`);
  if (example.data) assertPublic(example.data, `example ${example.id} data`);
  const source = path.join(repoRoot, example.source);
  if (!fs.existsSync(source)) fail(`${example.id}: source does not exist: ${example.source}`);
  const templateText = normalizeText(fs.readFileSync(source, "utf8"));

  let template;
  try {
    template = JSON.parse(templateText);
  } catch (error) {
    fail(`${example.id}: ${example.source} is not valid JSON (${error.message})`);
  }

  const formatVersion = String(template.schemaVersion);
  if (!runtime.supportedFormatVersions.includes(formatVersion)) {
    fail(
      `${example.id}: schemaVersion ${formatVersion} is not supported by the runtime ` +
        `(${runtime.supportedFormatVersions.join(", ")})`
    );
  }

  let data;
  let dataSource;
  if (example.data) {
    const dataFile = path.join(repoRoot, example.data);
    if (!fs.existsSync(dataFile)) fail(`${example.id}: data file does not exist: ${example.data}`);
    try {
      data = JSON.parse(normalizeText(fs.readFileSync(dataFile, "utf8")));
    } catch (error) {
      fail(`${example.id}: ${example.data} is not valid JSON (${error.message})`);
    }
    dataSource = example.data;
  } else {
    data = runtime.sampleData(template);
    dataSource = "runtime.sampleData";
  }

  const htmlResult = runtime.renderToHtml(template, data);
  if (!htmlResult.ok || htmlResult.errors.length > 0) {
    fail(`${example.id}: HTML render failed: ${JSON.stringify(htmlResult.errors)}`);
  }
  const pdfResult = runtime.renderToPdf(template, data);
  if (!pdfResult.ok || pdfResult.bytes.length === 0 || pdfResult.errors.length > 0) {
    fail(`${example.id}: PDF render failed: ${JSON.stringify(pdfResult.errors)}`);
  }
  if (!diagnosticsEqual(htmlResult.warnings, pdfResult.warnings)) {
    fail(`${example.id}: HTML and PDF warning sets differ`);
  }

  const html = prepareHtml(htmlResult.html);
  assertNoNetwork(html, example.id);
  const pdfBytes = Buffer.from(pdfResult.bytes);
  const pages = assertPdf(pdfBytes, example.id);

  const templateBuffer = Buffer.from(templateText, "utf8");
  const dataBuffer = Buffer.from(`${JSON.stringify(data, null, 2)}\n`, "utf8");
  const htmlBuffer = Buffer.from(html, "utf8");

  const meta = {
    schemaVersion: 1,
    id: example.id,
    title: example.title,
    summary: example.summary,
    source: example.source,
    dataSource,
    formatVersion,
    layout: template.layout ?? "flow",
    ok: true,
    pdfOk: true,
    pages,
    warnings: htmlResult.warnings,
    errors: htmlResult.errors,
    bytes: {
      html: htmlBuffer.length,
      pdf: pdfBytes.length,
      template: templateBuffer.length,
      data: dataBuffer.length,
    },
  };
  const metaBuffer = Buffer.from(`${JSON.stringify(meta, null, 2)}\n`, "utf8");

  const outputRoot = path.join(publicRoot, example.id);
  fs.mkdirSync(outputRoot, { recursive: true });
  fs.writeFileSync(path.join(outputRoot, "index.html"), htmlBuffer);
  fs.writeFileSync(path.join(outputRoot, `${example.id}.pdf`), pdfBytes);
  fs.writeFileSync(path.join(outputRoot, "template.rpts"), templateBuffer);
  fs.writeFileSync(path.join(outputRoot, "data.json"), dataBuffer);
  fs.writeFileSync(path.join(outputRoot, "meta.json"), metaBuffer);

  return {
    status: {
      id: example.id,
      title: example.title,
      summary: example.summary,
      source: example.source,
      dataSource,
      formatVersion,
      layout: meta.layout,
      pages,
      warnings: htmlResult.warnings.length,
      errors: htmlResult.errors.length,
      bytes: meta.bytes,
    },
    summary: `${example.id}: ${pages} page(s), ${(htmlBuffer.length / 1024).toFixed(1)} KiB HTML, ` +
      `${(pdfBytes.length / 1024).toFixed(1)} KiB PDF`,
  };
}

resetExamples();

if (!fs.existsSync(runtimeIndex) || !fs.existsSync(runtimeWasm)) {
  const missing = [
    !fs.existsSync(runtimeIndex) ? path.relative(repoRoot, runtimeIndex) : null,
    !fs.existsSync(runtimeWasm) ? path.relative(repoRoot, runtimeWasm) : null,
  ].filter(Boolean);
  if (requireRuntime) {
    fail(
      `the web runtime is missing (${missing.join(", ")}). ` +
        "Run `cd extension && npm run bootstrap && npm run build:wasm:web` before the site build."
    );
  }
  console.warn(
    `build-examples: the web runtime is missing (${missing.join(", ")}); ` +
      "skipping generated examples. Run `cd extension && npm run bootstrap && npm run build:wasm:web`."
  );
  const legacy = copyLegacySources();
  writeStatus({ rendered: false, formatVersions: [], renderedExamples: [], legacy });
  console.log(
    `build-examples: 0 example(s) rendered; ${legacy.length} legacy source(s) published -> ` +
      "public/examples/sources/"
  );
  process.exit(0);
}

let createRuntime;
try {
  ({ createRuntime } = await import(pathToFileURL(runtimeIndex).href));
} catch (error) {
  fail(`cannot load ${path.relative(repoRoot, runtimeIndex)}: ${error.message}`);
}
if (typeof createRuntime !== "function") {
  fail(`${path.relative(repoRoot, runtimeIndex)} does not export createRuntime`);
}

let runtime;
try {
  runtime = await createRuntime({ wasm: fs.readFileSync(runtimeWasm) });
} catch (error) {
  fail(`cannot initialise the runtime from ${path.relative(repoRoot, runtimeWasm)}: ${error.message}`);
}

const rendered = [];
for (const example of examples) {
  const result = renderExample(runtime, example);
  rendered.push(result);
}

const legacy = copyLegacySources();
writeStatus({
  rendered: true,
  formatVersions: runtime.supportedFormatVersions,
  renderedExamples: rendered.map((entry) => entry.status),
  legacy,
});

console.log(
  `build-examples: ${rendered.length} example(s) + ${legacy.length} legacy source(s) -> ` +
    "public/examples/ (deterministic, no timestamps)"
);
for (const entry of rendered) console.log(`  ${entry.summary}`);
