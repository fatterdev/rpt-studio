// PR9 performance gate: measure, compare against the recorded baseline, fail
// with measured-vs-budget values.
//
//   npm run test:perf              local ratchet (docs/PERFORMANCE.md)
//   npm run test:perf -- --update  record a new baseline (justified changes only)
//   npm run test:perf -- --ci      portable CI mode (generous ceilings + invariants)
//
// What is measured (see docs/PERFORMANCE.md §Method):
//   hostColdStartMs      host bundle require + activate() in a fresh Node child
//                        with the `vscode` activation stub (the extension's own
//                        cold start; editor process startup is out of scope);
//   canvasFirstRenderMs  real production designer bundle in Chromium (Puppeteer)
//                        + Paged.js: `load` post → first sheet rendered and the
//                        chunker idle (the neutral samples/blank reportset);
//   canvasRechunkP95Ms   `ir` post → updated sheet rendered and the chunker idle
//                        (includes the canvas's 150 ms debounce), 15 runs;
//   reportsetOpenMs      loadReportsetCore on the generated large container
//                        reportset (manifest + migrate + sample-data.json);
//   reportsetSaveMs      saveReportsetCore (canonical writer + sample data +
//                        loss ledger, atomic writes) on the same reportset;
//   htmlRenderMs         render_to_html on the large fixture + 10k-row data;
//   pdfRenderMs          render_to_pdf on the same input;
//   runtimePeakRssMb     peak RSS of the dedicated core child after all of the
//                        above (the documented peak-RSS proxy for the runtime).
//
// Determinism: fixed seeds, no network (a local HTTP server serves the real
// bundles), warm-ups excluded, 3 measurement batches and the best-of-three p95
// as the gate statistic (scheduler noise only inflates a batch). The large
// fixture is generated at runtime — nothing proprietary, nothing large in git.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import esbuild from "esbuild";
import puppeteer from "puppeteer";
import { buildLargeFixture } from "../benchmarks/fixtures.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const require = createRequire(import.meta.url);

const argv = process.argv.slice(2);
const argValue = (name) => {
  const index = argv.indexOf(name);
  return index >= 0 && argv[index + 1] ? argv[index + 1] : undefined;
};
const baselineArg = argValue("--baseline");
const baselinePath = baselineArg
  ? path.resolve(baselineArg)
  : path.join(extRoot, "benchmarks", "baseline.json");
const flags = new Set(argv.filter((entry) => entry.startsWith("--")));
const ci = flags.has("--ci");
const update = flags.has("--update");
const keep = flags.has("--keep");

if (ci && update) {
  console.error("--ci and --update are mutually exclusive: CI never rewrites the baseline");
  process.exit(2);
}

// ── measurement plan (the baseline records the same numbers) ────────────────
const PLAN = ci
  ? {
      batches: 2,
      coldStartRuns: 5,
      coldStartWarmups: 1,
      firstRenderRuns: 2,
      firstRenderWarmups: 1,
      rechunkRuns: 8,
      rechunkWarmups: 2,
      coreIterations: 2,
    }
  : {
      batches: 3,
      coldStartRuns: 7,
      coldStartWarmups: 1,
      firstRenderRuns: 4,
      firstRenderWarmups: 1,
      rechunkRuns: 15,
      rechunkWarmups: 3,
      coreIterations: 3,
    };

// Per-metric noise floor (ms) added to the recorded gate statistic. Timings
// below ~100 ms carry scheduler/GC jitter that a bare ×1.15 would turn into a
// flaky gate; the floor keeps the ratchet meaningful (a real regression is
// tens of ms) without failing on noise. Recorded in the baseline, not hidden.
const NOISE_FLOOR_MS = {
  hostColdStartMs: 10,
  canvasFirstRenderMs: 20,
  canvasRechunkP95Ms: 20,
  reportsetOpenMs: 5,
  reportsetSaveMs: 5,
  htmlRenderMs: 5,
  pdfRenderMs: 5,
};

const TIMING_METRICS = [
  "hostColdStartMs",
  "canvasFirstRenderMs",
  "canvasRechunkP95Ms",
  "reportsetOpenMs",
  "reportsetSaveMs",
  "htmlRenderMs",
  "pdfRenderMs",
];
const MEMORY_METRIC = "runtimePeakRssMb";

const CI_CEILINGS = {
  hostColdStartMs: 5000,
  canvasFirstRenderMs: 15000,
  canvasRechunkP95Ms: 3000,
  reportsetOpenMs: 5000,
  reportsetSaveMs: 5000,
  htmlRenderMs: 10000,
  pdfRenderMs: 10000,
  runtimePeakRssMb: 2048,
};
const CI_TIMING_MULTIPLIER = 8;
const CI_MEMORY_MULTIPLIER = 3;

// ── small helpers ───────────────────────────────────────────────────────────
const round = (value, digits = 2) => Number(value.toFixed(digits));

function percentile(sorted, p) {
  if (sorted.length === 1) return sorted[0];
  const pos = (sorted.length - 1) * p;
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo);
}

function stats(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const sum = sorted.reduce((acc, value) => acc + value, 0);
  return {
    n: sorted.length,
    min: round(sorted[0]),
    p50: round(percentile(sorted, 0.5)),
    p95: round(percentile(sorted, 0.95)),
    mean: round(sum / sorted.length),
    max: round(sorted[sorted.length - 1]),
  };
}

function requireFile(relative, hint) {
  const absolute = path.join(extRoot, relative);
  if (!fs.existsSync(absolute)) {
    console.error(`missing ${relative}: ${hint}`);
    process.exit(2);
  }
  return absolute;
}

function assertProductionBundles() {
  const devMarkers = ["dist/extension.js.map", "webview/dist/designer.js.map"];
  const dev = devMarkers.filter((relative) => fs.existsSync(path.join(extRoot, relative)));
  if (dev.length > 0) {
    console.error(
      "the perf baseline measures the SHIPPED production bundles, but development bundles are present:\n" +
        dev.map((relative) => `  - ${relative}`).join("\n") +
        "\nrun `npm run package` (or `npm run package:assets` for the host/webview bundles) first."
    );
    process.exit(2);
  }
}

function toolchain() {
  const version = (command, args = ["--version"]) => {
    try {
      return execFileSync(command, args, { encoding: "utf8" }).trim().split("\n")[0];
    } catch {
      return "unavailable";
    }
  };
  return {
    node: process.version,
    rustc: version("rustc"),
    cargo: version("cargo"),
    wasmPack: version("wasm-pack", ["--version"]),
    esbuild: esbuild.version,
  };
}

function hardware() {
  const cpus = os.cpus();
  return {
    cpu: (cpus[0]?.model ?? "unknown").trim(),
    logicalCores: cpus.length,
    ramGb: round(os.totalmem() / 1024 ** 3, 1),
    platform: os.platform(),
    release: os.release(),
    version: typeof os.version === "function" ? os.version() : undefined,
  };
}

function headCommit() {
  try {
    return execFileSync("git", ["rev-parse", "--short", "HEAD"], {
      cwd: repoRoot,
      encoding: "utf8",
    }).trim();
  } catch {
    return undefined;
  }
}

function parsePerfJson(stdout, label) {
  const line = stdout
    .split(/\r?\n/)
    .filter((entry) => entry.startsWith("PERF_JSON "))
    .at(-1);
  if (!line) {
    throw new Error(`${label}: no PERF_JSON line in the child output:\n${stdout}`);
  }
  return JSON.parse(line.slice("PERF_JSON ".length));
}

// ── fixture preparation (deterministic, runtime-only) ───────────────────────
function buildCoreBundle() {
  const outfile = path.join(os.tmpdir(), `rpt-perf-core-${process.pid}.cjs`);
  esbuild.buildSync({
    stdin: {
      contents:
        'export * from "./reportsetCore"; export * as coreWasm from "./coreWasm"; ' +
        'export { nodeReportsetFs } from "./reportsetNodeFs";',
      resolveDir: path.join(extRoot, "src"),
      sourcefile: "perf-core-entry.ts",
      loader: "ts",
    },
    bundle: true,
    format: "cjs",
    platform: "node",
    target: "node18",
    outfile,
    logLevel: "silent",
  });
  return outfile;
}

function prepareFixture(coreBundle) {
  const core = require(coreBundle);
  core.coreWasm.initCoreWasm(extRoot);
  const { ir, sampleData, shape } = buildLargeFixture();
  const manifest = core.coreWasm.writeReport(JSON.stringify(ir));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-perf-fixture-"));
  const root = path.join(dir, "perf.rpts");
  fs.mkdirSync(root, { recursive: true });
  fs.writeFileSync(path.join(root, "perf.rpts"), manifest);
  fs.writeFileSync(
    path.join(root, "sample-data.json"),
    `${JSON.stringify(sampleData, null, 2)}\n`
  );
  return {
    dir,
    coreBundle,
    manifestBytes: Buffer.byteLength(manifest),
    sampleDataBytes: fs.statSync(path.join(root, "sample-data.json")).size,
    shape,
  };
}

// ── phase 1: host cold start ────────────────────────────────────────────────
function measureColdStartBatch() {
  const script = path.join(extRoot, "benchmarks", "activationChild.cjs");
  const samples = [];
  for (let i = 0; i < PLAN.coldStartRuns + PLAN.coldStartWarmups; i += 1) {
    const result = spawnSync(process.execPath, [script, extRoot], {
      encoding: "utf8",
      timeout: 120000,
      env: { ...process.env, NODE_OPTIONS: "" },
    });
    if (result.status !== 0) {
      throw new Error(
        `activation child failed (status ${result.status}):\n${result.stderr || result.stdout}`
      );
    }
    const parsed = JSON.parse(result.stdout.trim().split(/\r?\n/).filter(Boolean).at(-1));
    if (i >= PLAN.coldStartWarmups) {
      samples.push(parsed.totalMs);
    }
  }
  return { samples };
}

// ── phase 2: canvas (real production bundle + Chromium + Paged.js) ──────────
function canvasHtml() {
  return `<!DOCTYPE html>
<html lang="en">
<head><meta charset="UTF-8"><link rel="stylesheet" href="/designer.css"></head>
<body><div id="root"></div><script src="/designer.js"></script></body>
</html>`;
}

async function startServer() {
  const distDir = path.join(extRoot, "webview", "dist");
  const files = {
    "/designer.js": ["text/javascript", path.join(distDir, "designer.js")],
    "/designer.css": ["text/css", path.join(distDir, "designer.css")],
  };
  const server = http.createServer((request, response) => {
    if (request.url === "/") {
      response.setHeader("Content-Type", "text/html");
      response.end(canvasHtml());
      return;
    }
    const entry = files[request.url];
    if (entry) {
      response.setHeader("Content-Type", entry[0]);
      response.end(fs.readFileSync(entry[1]));
      return;
    }
    if (request.url?.startsWith("/favicon")) {
      response.writeHead(204).end();
      return;
    }
    response.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { server, port: server.address().port };
}

async function openCanvasPage(browser, port) {
  const page = await browser.newPage();
  await page.setViewport({ width: 1000, height: 1400 });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text());
  });
  await page.evaluateOnNewDocument(() => {
    window.__perfToHost = [];
    window.acquireVsCodeApi = () => ({
      postMessage: (message) => window.__perfToHost.push(message),
    });
    window.__perfPost = (message) => {
      window.dispatchEvent(new MessageEvent("message", { data: message }));
    };
  });
  await page.goto(`http://127.0.0.1:${port}/`, { waitUntil: "load" });
  await page.bringToFront();
  await page.waitForFunction(
    () => window.__perfToHost.some((message) => message.type === "ready"),
    { timeout: 30000 }
  );
  await page.evaluate(() => document.fonts.ready);
  return { page, errors };
}

// The canvas exposes its chunker state only through the page chip ("chunking."
// while a chunk runs). Paged.js appends the first sheet before the chip state
// has necessarily painted, so "pages >= 1 and not chunking" can observe the
// gap between the first sheet and the React paint — and posting the next edit
// there would run two Previewers over one source element (Paged.js is not
// re-entrant). The helper below therefore distinguishes the two cases:
//  - the chip was seen chunking: wait until it clears (the exact end);
//  - the chunk finished before the chip painted: wait for the predicate plus a
//    short DOM-quiet window (the sheet container is stable, no chunk running).
//
// Runs inside the page (Puppeteer serializes the source): no Node closures.
async function chunkWaitInPage({ message, predicateSource, want, id, label }) {
  const chip = () => document.querySelector(".rs-page-chip")?.textContent ?? "";
  const chunking = () => /chunking/i.test(chip());
  const pages = () => document.querySelectorAll(".pagedjs_page").length;
  const shown = () =>
    document
      .querySelector(`.rs-sheets [data-rs-id="${id}"]`)
      ?.textContent?.includes(want) === true;
  const predicate = predicateSource === "first" ? () => pages() >= 1 : shown;
  const sheets = document.querySelector(".rs-sheets") ?? document.body;
  let lastMutation = performance.now();
  const observer = new MutationObserver(() => {
    lastMutation = performance.now();
  });
  observer.observe(sheets, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
  });
  let sawChunking = chunking();
  const start = performance.now();
  window.__perfPost(message);
  await new Promise((resolve, reject) => {
    const deadline = performance.now() + 60000;
    const tick = () => {
      const now = performance.now();
      if (chunking()) {
        sawChunking = true;
      }
      const quiet = now - lastMutation > 34; // two frames with no sheet mutation
      const done = sawChunking ? !chunking() && predicate() : predicate() && quiet;
      if (done) {
        observer.disconnect();
        resolve();
        return;
      }
      if (now > deadline) {
        observer.disconnect();
        reject(new Error(`${label} timed out`));
        return;
      }
      requestAnimationFrame(tick);
    };
    tick();
  });
  return { ms: performance.now() - start, pages: pages() };
}

/** Post `load` and time the first sheet + idle chunker (in-page clock). */
async function measureFirstRender(page, loadMessage) {
  return page.evaluate(chunkWaitInPage, {
    message: loadMessage,
    predicateSource: "first",
    want: "",
    id: "",
    label: "first canvas render",
  });
}

/** Post `ir` and time the re-chunk that shows `expected` on `markerId`. */
async function measureRechunk(page, ir, expected, markerId) {
  return page.evaluate(chunkWaitInPage, {
    message: { type: "ir", ir },
    predicateSource: "rechunk",
    want: expected,
    id: markerId,
    label: `re-chunk for ${markerId}`,
  });
}

async function measureCanvasBatch(browser, port, sampleIr, loadMessage) {
  const firstRender = [];
  const rechunk = [];
  const pageErrors = [];

  for (let i = 0; i < PLAN.firstRenderRuns + PLAN.firstRenderWarmups; i += 1) {
    const { page, errors } = await openCanvasPage(browser, port);
    try {
      const outcome = await measureFirstRender(page, loadMessage);
      if (i >= PLAN.firstRenderWarmups) {
        firstRender.push(outcome.ms);
      }
    } finally {
      pageErrors.push(...errors);
      await page.close();
    }
  }

  const { page, errors } = await openCanvasPage(browser, port);
  try {
    await measureFirstRender(page, loadMessage);
    const marker = sampleIr.document.children[0]?.id;
    for (let i = 0; i < PLAN.rechunkRuns + PLAN.rechunkWarmups; i += 1) {
      const expected = `Re-chunk ${i}`;
      const ir = structuredClone(sampleIr);
      ir.document.children[0].text = expected;
      const outcome = await measureRechunk(page, ir, expected, marker);
      if (i >= PLAN.rechunkWarmups) {
        rechunk.push(outcome.ms);
      }
    }
    const lastChunkError = await page.evaluate(() => window.__lastChunkError);
    if (lastChunkError) {
      throw new Error(`canvas chunk failure: ${lastChunkError}`);
    }
  } finally {
    pageErrors.push(...errors);
    await page.close();
  }

  return { firstRender, rechunk, pageErrors };
}

// ── phase 3: large reportset open/save + HTML/PDF + peak RSS ────────────────
function measureCoreBatch(fixture) {
  const script = path.join(extRoot, "benchmarks", "coreChild.mjs");
  const result = spawnSync(
    process.execPath,
    [script, fixture.coreBundle, extRoot, fixture.dir, String(PLAN.coreIterations)],
    { encoding: "utf8", timeout: 180000 }
  );
  if (result.status !== 0) {
    throw new Error(
      `core child failed (status ${result.status}):\n${result.stderr || result.stdout}`
    );
  }
  return parsePerfJson(result.stdout, "core child");
}

// ── aggregation ─────────────────────────────────────────────────────────────
function summarise(batches, key) {
  const samples = batches.flatMap((batch) => batch[key]);
  return { samples, stats: stats(samples), gateP95: Math.min(...batches.map((b) => stats(b[key]).p95)) };
}

function memorySummary(batches) {
  const peaks = batches.map((batch) => batch.maxRssMb);
  return { samples: peaks, peak: Math.max(...peaks) };
}

function budgetFor(metric, recordedGate) {
  return Math.ceil(recordedGate * 1.15 + (NOISE_FLOOR_MS[metric] ?? 0));
}

function memoryBudgetFor(recordedPeak) {
  return Math.ceil(recordedPeak * 1.1);
}

function printTable(rows) {
  const width = Math.max("metric".length, ...rows.map((row) => row.metric.length));
  console.log(
    `${"metric".padEnd(width)} ${"measured".padStart(12)} ${"budget".padStart(12)}  status`
  );
  for (const row of rows) {
    const measured = `${row.measured} ${row.unit}`;
    const budget = `${row.budget} ${row.unit}`;
    console.log(
      `${row.metric.padEnd(width)} ${measured.padStart(12)} ${budget.padStart(12)}  ${
        row.ok ? "ok" : "OVER BUDGET"
      }`
    );
  }
}

// ── main ────────────────────────────────────────────────────────────────────
async function main() {
  requireFile("dist/extension.js", "run `npm run package` first");
  requireFile("vendor/rpt-runtime/rpt-runtime.js", "run `npm run build:wasm` first");
  requireFile("webview/dist/designer.js", "run `npm run package` first");
  requireFile("webview/dist/designer.css", "run `npm run package` first");
  assertProductionBundles();

  const existing = fs.existsSync(baselinePath)
    ? JSON.parse(fs.readFileSync(baselinePath, "utf8"))
    : undefined;
  if (!update && !existing) {
    console.error(
      `missing ${path.relative(extRoot, baselinePath)}; record it with \`npm run test:perf -- --update\` ` +
        "(the file is committed — CI reads it)"
    );
    process.exit(2);
  }

  console.log(
    `performance gate — ${ci ? "CI mode (portable ceilings + invariants)" : update ? "baseline update" : "local ratchet"}`
  );
  console.log(
    `plan: ${PLAN.batches} batch(es), cold start ${PLAN.coldStartRuns}, first render ${PLAN.firstRenderRuns}, ` +
      `re-chunk ${PLAN.rechunkRuns}, core ${PLAN.coreIterations} iteration(s)`
  );

  const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));
  const sampleIr = JSON.parse(
    runtimeWasm.migrate_report(
      fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
    )
  ).ir;

  const coreBundle = buildCoreBundle();
  const fixture = prepareFixture(coreBundle);
  console.log(
    `fixture: ${fixture.shape.rows} rows / ${fixture.shape.staticBlocks} static blocks — ` +
      `manifest ${fixture.manifestBytes} bytes, sample data ${fixture.sampleDataBytes} bytes`
  );

  const coldStartBatches = [];
  for (let batch = 0; batch < PLAN.batches; batch += 1) {
    coldStartBatches.push(measureColdStartBatch());
  }

  const { server, port } = await startServer();
  const browser = await puppeteer.launch({
    headless: true,
    args: [
      "--no-sandbox",
      "--disable-dev-shm-usage",
      // A headless page can be treated as backgrounded after another page was
      // opened/closed; throttled rAF/timers would turn the metrics into noise.
      "--disable-background-timer-throttling",
      "--disable-backgrounding-occluded-windows",
      "--disable-renderer-backgrounding",
      // Software rasterization: GPU raster scheduling made the canvas timings
      // bimodal (37 ms vs 1.4 s first paints). Determinism wins here; the
      // canvas cost is DOM/Paged.js work, not the raster backend.
      "--disable-gpu",
    ],
  });
  const chromeVersion = await browser.version();
  const loadMessage = {
    type: "load",
    locale: "en",
    ir: sampleIr,
    mode: "design",
    sample: undefined,
    precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
    // No `wasmUri`: the expression-engine bootstrap is asynchronous and does not
    // gate the first sheet; passing it would trigger a second chunk that can
    // overlap the first (Paged.js is not re-entrant). The engine path is covered
    // by the browser E2E suite; this harness measures the canvas chunk path.
  };
  const canvasBatches = [];
  try {
    for (let batch = 0; batch < PLAN.batches; batch += 1) {
      canvasBatches.push(await measureCanvasBatch(browser, port, sampleIr, loadMessage));
    }
  } finally {
    await browser.close();
    await new Promise((resolve) => server.close(resolve));
  }
  const canvasErrors = canvasBatches.flatMap((batch) => batch.pageErrors);
  if (canvasErrors.length > 0) {
    console.warn(`canvas console/page errors (${canvasErrors.length}):`);
    for (const entry of canvasErrors.slice(0, 5)) console.warn(`  - ${entry}`);
  }

  const coreBatches = [];
  for (let batch = 0; batch < PLAN.batches; batch += 1) {
    coreBatches.push(measureCoreBatch(fixture));
  }

  // Determinism + fixture-shape invariants (a runtime guarantee, not a timing).
  const lastCore = coreBatches.at(-1);
  const invariants = [];
  const invariant = (name, ok, detail) => {
    invariants.push({ name, ok, detail });
  };
  invariant(
    "render_to_html is deterministic",
    coreBatches.every((batch) => batch.htmlDeterministic),
    coreBatches.map((batch) => batch.htmlSha256.slice(0, 12)).join(", ")
  );
  invariant(
    "render_to_pdf is deterministic",
    coreBatches.every((batch) => batch.pdfDeterministic),
    coreBatches.map((batch) => batch.pdfSha256.slice(0, 12)).join(", ")
  );
  invariant(
    "large fixture renders a non-empty HTML document",
    lastCore.htmlBytes > 0,
    `${lastCore.htmlBytes} bytes`
  );
  invariant(
    "large fixture renders the recorded page count",
    !existing || lastCore.pdfPages === existing.fixtures?.large?.pdfPages,
    `${lastCore.pdfPages} pages${
      existing?.fixtures?.large?.pdfPages !== undefined
        ? ` (recorded ${existing.fixtures.large.pdfPages})`
        : ""
    }`
  );

  // Aggregated measurements.
  const coldStart = summarise(coldStartBatches, "samples");
  const firstRender = summarise(canvasBatches, "firstRender");
  const rechunk = summarise(canvasBatches, "rechunk");
  const open = summarise(
    coreBatches.map((batch) => ({ samples: batch.openMs })),
    "samples"
  );
  const save = summarise(
    coreBatches.map((batch) => ({ samples: batch.saveMs })),
    "samples"
  );
  const html = summarise(
    coreBatches.map((batch) => ({ samples: [batch.htmlMs] })),
    "samples"
  );
  const pdf = summarise(
    coreBatches.map((batch) => ({ samples: [batch.pdfMs] })),
    "samples"
  );
  const memory = memorySummary(coreBatches);

  const measured = {
    hostColdStartMs: coldStart,
    canvasFirstRenderMs: firstRender,
    canvasRechunkP95Ms: rechunk,
    reportsetOpenMs: open,
    reportsetSaveMs: save,
    htmlRenderMs: html,
    pdfRenderMs: pdf,
    runtimePeakRssMb: memory,
  };

  const fixtureRecord = {
    generator: "extension/benchmarks/fixtures.mjs",
    seed: fixture.shape.seed,
    staticBlocks: fixture.shape.staticBlocks,
    orders: fixture.shape.orders,
    linesPerOrder: fixture.shape.linesPerOrder,
    rows: fixture.shape.rows,
    manifestBytes: fixture.manifestBytes,
    sampleDataBytes: fixture.sampleDataBytes,
    htmlBytes: lastCore.htmlBytes,
    pdfBytes: lastCore.pdfBytes,
    pdfPages: lastCore.pdfPages,
    htmlSha256: lastCore.htmlSha256,
    pdfSha256: lastCore.pdfSha256,
  };

  if (update) {
    const recordedAt = new Date().toISOString();
    const metrics = {};
    for (const metric of TIMING_METRICS) {
      metrics[metric] = {
        unit: "ms",
        noiseFloorMs: NOISE_FLOOR_MS[metric] ?? 0,
        recorded: {
          ...measured[metric].stats,
          gateP95: round(measured[metric].gateP95),
        },
        budget: { p95: budgetFor(metric, measured[metric].gateP95) },
      };
    }
    metrics[MEMORY_METRIC] = {
      unit: "MB",
      recorded: { peak: round(memory.peak, 1), samples: memory.samples.map((v) => round(v, 1)) },
      budget: { max: memoryBudgetFor(memory.peak) },
    };

    const baseline = {
      $comment:
        "PR9 performance baseline. Regenerate with `npm run test:perf -- --update` after a justified " +
        "change and commit the refreshed file in the same change; the CI job runs `--ci` (portable " +
        "ceilings + invariants) because this machine is not the runner. Method: docs/PERFORMANCE.md.",
      schema: 1,
      recordedAt,
      commit: headCommit(),
      toolchain: { ...toolchain(), chrome: chromeVersion },
      hardware: hardware(),
      fixtures: {
        large: fixtureRecord,
        canvas: "samples/blank/report.rpts migrated to v2 by the core wasm",
      },
      method: {
        estimator:
          "min of the batch p95 values (best-of-three); a real regression raises every batch, " +
          "scheduler noise only inflates one",
        batches: PLAN.batches,
        samples: {
          hostColdStartMs: PLAN.coldStartRuns,
          canvasFirstRenderMs: PLAN.firstRenderRuns,
          canvasRechunkP95Ms: PLAN.rechunkRuns,
          coreIterations: PLAN.coreIterations,
        },
        warmups: {
          hostColdStartMs: PLAN.coldStartWarmups,
          canvasFirstRenderMs: PLAN.firstRenderWarmups,
          canvasRechunkP95Ms: PLAN.rechunkWarmups,
        },
        rechunkDebounceMs: 150,
        notes: [
          "hostColdStartMs = Node require(dist/extension.js) + activate() with the activation stub; " +
            "editor process startup is the editor's cost and out of scope",
          "canvas metrics run the production webview bundle in headless Chromium via Puppeteer, " +
            "served over localhost (no network)",
          "runtimePeakRssMb = process.resourceUsage().maxRSS of the dedicated core child " +
            "(KB on Windows/Linux, bytes on macOS; normalized to MB)",
        ],
      },
      policy: {
        timings:
          "measured gate p95 <= budget.p95 = round(recorded gate p95 x 1.15) + noiseFloorMs",
        memory: "measured peak <= budget.max = ceil(recorded peak x 1.10)",
      },
      metrics,
      ci: {
        runner: "ubuntu-latest (GitHub Actions)",
        plan: {
          batches: 2,
          hostColdStartMs: 5,
          canvasFirstRenderMs: 2,
          canvasRechunkP95Ms: 8,
          coreIterations: 2,
        },
        timingMultiplier: CI_TIMING_MULTIPLIER,
        memoryMultiplier: CI_MEMORY_MULTIPLIER,
        absoluteCeilings: CI_CEILINGS,
        enforces: [
          "every timing/peak <= max(absolute ceiling, recorded gate x multiplier)",
          "render_to_html and render_to_pdf are byte-deterministic within the run",
          "the large fixture renders the recorded PDF page count",
          "the large fixture still produces a non-empty HTML document",
        ],
        notEnforced: [
          "the local 1.15 ratchet (the runner is not this machine)",
          "exact HTML/PDF byte hashes (no cross-platform byte-identity test exists)",
        ],
      },
    };
    fs.writeFileSync(baselinePath, `${JSON.stringify(baseline, null, 2)}\n`);
    console.log(`\nwrote ${path.relative(extRoot, baselinePath)}`);
    console.log(`recorded ${metrics.hostColdStartMs.recorded.gateP95} ms cold start (gate p95), ` +
      `${metrics.canvasRechunkP95Ms.recorded.gateP95} ms re-chunk p95, ` +
      `${metrics.runtimePeakRssMb.recorded.peak} MB peak RSS`);
    if (!keep) fs.rmSync(fixture.dir, { recursive: true, force: true });
    fs.rmSync(coreBundle, { force: true });
    return;
  }

  // ── gate ─────────────────────────────────────────────────────────────────
  const rows = [];
  let failed = 0;
  for (const metric of TIMING_METRICS) {
    const entry = existing.metrics?.[metric];
    if (!entry || typeof entry.budget?.p95 !== "number") {
      console.error(`baseline has no budget for ${metric}; run with --update`);
      process.exit(2);
    }
    const measuredP95 = round(measured[metric].gateP95);
    const ciBudget = Math.max(
      CI_CEILINGS[metric] ?? 0,
      Math.ceil((entry.recorded?.gateP95 ?? measured[metric].gateP95) * CI_TIMING_MULTIPLIER)
    );
    const effectiveBudget = ci ? ciBudget : entry.budget.p95;
    const ok = measuredP95 <= effectiveBudget;
    if (!ok) failed += 1;
    rows.push({ metric: `${metric} (p95)`, measured: measuredP95, budget: effectiveBudget, unit: "ms", ok });
  }
  {
    const entry = existing.metrics?.[MEMORY_METRIC];
    if (!entry || typeof entry.budget?.max !== "number") {
      console.error(`baseline has no budget for ${MEMORY_METRIC}; run with --update`);
      process.exit(2);
    }
    const peak = round(memory.peak, 1);
    const budget = ci
      ? Math.max(
          CI_CEILINGS[MEMORY_METRIC],
          Math.ceil((entry.recorded?.peak ?? memory.peak) * CI_MEMORY_MULTIPLIER)
        )
      : entry.budget.max;
    const ok = peak <= budget;
    if (!ok) failed += 1;
    rows.push({ metric: `${MEMORY_METRIC} (peak)`, measured: peak, budget, unit: "MB", ok });
  }

  console.log("");
  printTable(rows);
  console.log("");
  console.log("samples (pooled):");
  for (const metric of TIMING_METRICS) {
    const s = measured[metric].stats;
    console.log(
      `  ${metric.padEnd(22)} n=${String(s.n).padStart(2)}  p50 ${String(s.p50).padStart(8)}  ` +
        `p95 ${String(s.p95).padStart(8)}  mean ${String(s.mean).padStart(8)}  ` +
        `min ${String(s.min).padStart(8)}  max ${String(s.max).padStart(8)} ms  ` +
        `gate ${round(measured[metric].gateP95)} ms`
    );
  }
  console.log(
    `  ${MEMORY_METRIC.padEnd(22)} peak ${round(memory.peak, 1)} MB  batches ${memory.samples
      .map((value) => round(value, 1))
      .join(", ")} MB`
  );
  console.log("");
  console.log("fixture:");
  console.log(
    `  ${fixtureRecord.rows} rows, ${fixtureRecord.pdfPages} PDF pages, ` +
      `HTML ${fixtureRecord.htmlBytes} bytes, PDF ${fixtureRecord.pdfBytes} bytes, ` +
      `manifest ${fixtureRecord.manifestBytes} bytes`
  );
  for (const item of invariants) {
    console.log(`  ${item.ok ? "ok  " : "FAIL"}  ${item.name} (${item.detail})`);
  }

  const invariantFailures = invariants.filter((item) => !item.ok).length;
  const totalFailures = failed + invariantFailures;
  if (!keep) fs.rmSync(fixture.dir, { recursive: true, force: true });
  fs.rmSync(coreBundle, { force: true });
  if (totalFailures > 0) {
    console.error(
      `\nPERFORMANCE GATE FAILED: ${failed} metric(s) over budget, ${invariantFailures} invariant(s) failed`
    );
    process.exit(1);
  }
  console.log(
    `\nperformance gate passed (${ci ? "CI mode: portable ceilings + invariants" : "local ratchet"})`
  );
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
