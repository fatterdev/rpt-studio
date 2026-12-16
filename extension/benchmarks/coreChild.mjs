// Large-reportset child for the PR9 performance harness.
//
// One fresh process per batch: loads the real `reportsetCore` bundle (esbuild,
// built by the parent from the current sources) over the Node filesystem
// adapter, then measures the operations the production pillars name:
//
//   open  — `loadReportsetCore` on the generated container reportset
//           (manifest read + v2 migrate/validate + sample-data.json parse);
//   save  — `saveReportsetCore` (canonical writer + sample data + loss ledger,
//           all through the atomic temp+rename path);
//   html  — `render_to_html` on the same fixture and data;
//   pdf   — `render_to_pdf` on the same fixture and data;
//   peak  — `process.resourceUsage().maxRSS` after all of the above (the
//           documented peak-RSS proxy for the runtime: the child only loads the
//           wasm engine, the core bundle and the fixture).
//
// Output: one `PERF_JSON {...}` line on stdout.
//
// Usage: node coreChild.mjs <coreBundle.cjs> <extensionRoot> <fixtureDir> <iterations>
import { createRequire } from "node:module";
import { createHash } from "node:crypto";
import path from "node:path";

const [coreBundle, extensionRoot, fixtureDir, iterationsArg] = process.argv.slice(2);
if (!coreBundle || !extensionRoot || !fixtureDir) {
  console.error("usage: node coreChild.mjs <coreBundle.cjs> <extensionRoot> <fixtureDir> <iterations>");
  process.exit(2);
}
const iterations = Math.max(1, Number(iterationsArg ?? 3));

const require = createRequire(import.meta.url);
const core = require(path.resolve(coreBundle));
core.coreWasm.initCoreWasm(path.resolve(extensionRoot));
const fs = core.nodeReportsetFs();

const id = "perf";
const ref = {
  id,
  form: "container",
  rootPath: `${fixtureDir.replace(/\\/g, "/")}/${id}.rpts`,
  manifestPath: `${fixtureDir.replace(/\\/g, "/")}/${id}.rpts/${id}.rpts`,
};

const sha256 = (value) => createHash("sha256").update(value).digest("hex");
const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};

// Warm-up: module-level lazy state (wasm, JSON parsing shapes, the OS file
// cache) is excluded from the measured samples.
{
  const loaded = await core.loadReportsetCore(fs, ref);
  await core.saveReportsetCore(fs, ref, loaded.ir, loaded.assets, loaded.sampleData);
}

const openMs = [];
const saveMs = [];
let loaded;
for (let i = 0; i < iterations; i += 1) {
  const start = performance.now();
  loaded = await core.loadReportsetCore(fs, ref);
  openMs.push(performance.now() - start);
  const saveStart = performance.now();
  await core.saveReportsetCore(fs, ref, loaded.ir, loaded.assets, loaded.sampleData);
  saveMs.push(performance.now() - saveStart);
}

const irJson = JSON.stringify(loaded.ir);
const dataJson = JSON.stringify(loaded.sampleData);

// Two renders each: the second is the warm measurement, and comparing the two
// proves the documented determinism (same input → same bytes).
const renderStart = performance.now();
const html1 = core.coreWasm.renderToHtml(irJson, dataJson, "{}");
const htmlMs1 = performance.now() - renderStart;
const htmlStart = performance.now();
const html2 = core.coreWasm.renderToHtml(irJson, dataJson, "{}");
const htmlMs2 = performance.now() - htmlStart;
if (!html1.ok || !html2.ok) {
  throw new Error(`render_to_html failed: ${JSON.stringify(html2.errors)}`);
}

const pdfStart = performance.now();
const pdf1 = core.coreWasm.renderToPdf(irJson, dataJson, "{}");
const pdfMs1 = performance.now() - pdfStart;
const pdfStart2 = performance.now();
const pdf2 = core.coreWasm.renderToPdf(irJson, dataJson, "{}");
const pdfMs2 = performance.now() - pdfStart2;
if (!pdf1.ok || !pdf2.ok) {
  throw new Error(`render_to_pdf failed: ${JSON.stringify(pdf2.errors)}`);
}

const htmlBytes = Buffer.from(html2.html, "utf8");
const pdfBytes = Buffer.from(pdf2.bytes);
const pdfLatin1 = pdfBytes.toString("latin1");
const pdfPages = (pdfLatin1.match(/\/Type \/Page\b/g) ?? []).length;

const maxRssKb = process.resourceUsage().maxRSS;
const maxRssMb = (process.platform === "darwin" ? maxRssKb / 1024 : maxRssKb) / 1024;

process.stdout.write(
  `PERF_JSON ${JSON.stringify({
    openMs,
    saveMs,
    htmlMs: htmlMs2,
    htmlMs1,
    pdfMs: pdfMs2,
    pdfMs1,
    htmlBytes: htmlBytes.length,
    pdfBytes: pdfBytes.length,
    pdfPages,
    htmlSha256: sha256(htmlBytes),
    pdfSha256: sha256(pdfBytes),
    htmlDeterministic: html1.html === html2.html,
    pdfDeterministic: Buffer.compare(Buffer.from(pdf1.bytes), pdf2.bytes) === 0,
    maxRssMb: Number(maxRssMb.toFixed(1)),
    medianOpenMs: Number(median(openMs).toFixed(2)),
    medianSaveMs: Number(median(saveMs).toFixed(2)),
  })}\n`
);
process.exit(0);
