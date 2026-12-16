// Renders the brand SVGs in assets/ to the PNG/JPG deliverables used by GitHub
// (repo social preview, profile card image) and the VS Code Marketplace icon.
import puppeteer from "puppeteer";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const assetsDir = path.join(repoRoot, "assets");
const require = createRequire(import.meta.url);
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

const jobs = [
  { src: "banner.svg", out: "banner.png", width: 1600, height: 420, type: "png" },
  { src: "social-preview.svg", out: "social-preview.png", width: 1280, height: 640, scale: 2, type: "png" },
  { src: "social-preview.svg", out: "rpt-studio-og.jpg", width: 1280, height: 640, type: "jpeg", quality: 92 },
  { src: "mark.svg", out: path.join(extRoot, "assets", "icon.png"), width: 256, height: 256, type: "png", omitBackground: true },
];

const browser = await puppeteer.launch({ headless: true, args: ["--no-sandbox", "--disable-dev-shm-usage"] });
const page = await browser.newPage();

for (const job of jobs) {
  const outPath = path.isAbsolute(job.out) ? job.out : path.join(assetsDir, job.out);
  await page.setViewport({ width: job.width, height: job.height, deviceScaleFactor: job.scale ?? 1 });
  const svg = fs.readFileSync(path.join(assetsDir, job.src), "utf8");
  const html = `<!doctype html><html><head><style>html,body{margin:0;padding:0;background:transparent}svg{display:block;width:${job.width}px;height:${job.height}px}</style></head><body>${svg}</body></html>`;
  await page.setContent(html, { waitUntil: "load" });
  await page.screenshot({
    path: outPath,
    type: job.type,
    ...(job.type === "jpeg" ? { quality: job.quality ?? 90 } : {}),
    ...(job.omitBackground ? { omitBackground: true } : {}),
  });
  const size = fs.statSync(outPath).size;
  console.log(
    `${path.relative(repoRoot, outPath)} — ${job.width * (job.scale ?? 1)}×${job.height * (job.scale ?? 1)} ${job.type.toUpperCase()} — ${(size / 1024).toFixed(1)} KB`
  );
}

// ── marketplace screenshots (WP31) ──────────────────────────────────────────
// `node scripts/capture-assets.mjs --screenshots` renders the real webview
// bundles with a neutral sample, so the README shows the product, not a mock.
if (process.argv.includes("--screenshots")) {
  const distDir = path.join(extRoot, "webview", "dist");
  const shotsDir = path.join(assetsDir, "screenshots");
  fs.mkdirSync(shotsDir, { recursive: true });
  // The neutral blank fixture is the product shot: clean page, real
  // page sheets, sample data in the fields.
  const sampleIr = JSON.parse(
    runtimeWasm.migrate_report(
      fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
    )
  ).ir;
  const sample = JSON.parse(runtimeWasm.sample_data(JSON.stringify(sampleIr)));
  sample.customer = { name: "Ada Lovelace", country: "Italy" };
  sample.items = [
    { sku: "SKU-100", qty: 2 },
    { sku: "SKU-200", qty: 1 },
    { sku: "SKU-300", qty: 4 },
  ];

  const apps = {
    designer: { js: "designer.js", css: "designer.css" },
    preview: { js: "preview.js", css: "preview.css" },
    props: { js: "props.js", css: "props.css" },
    losses: { js: "losses.js", css: "losses.css" },
  };
  const shell = (app) => `<!DOCTYPE html>
<html lang="en"><head><meta charset="UTF-8"><title>${app}</title>
<link rel="stylesheet" href="/${apps[app].css}"></head>
<body><div id="root"></div><script src="/${apps[app].js}"></script></body></html>`;

  const server = http.createServer((req, res) => {
    const app = req.url?.replace(/^\//, "");
    if (app && apps[app]) {
      res.setHeader("Content-Type", "text/html");
      res.end(shell(app));
      return;
    }
    if (req.url === "/runtime-wasm.wasm") {
      // One web wasm copy ships: runtime/dist (the webview no longer emits one).
      res.setHeader("Content-Type", "application/wasm");
      res.end(fs.readFileSync(path.join(extRoot, "runtime", "dist", "rpt-runtime.wasm")));
      return;
    }
    const match = req.url?.match(/^\/(designer|preview|props|losses)\.(js|css)$/);
    if (match) {
      res.setHeader("Content-Type", match[2] === "js" ? "text/javascript" : "text/css");
      res.end(fs.readFileSync(path.join(distDir, `${match[1]}.${match[2]}`)));
      return;
    }
    if (req.url?.startsWith("/favicon")) {
      res.writeHead(204).end();
      return;
    }
    res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, resolve));
  const port = server.address().port;

  const shoot = async (app, width, height, setup) => {
    const p = await browser.newPage();
    await p.setViewport({ width, height, deviceScaleFactor: 1 });
    await p.evaluateOnNewDocument(() => {
      window.acquireVsCodeApi = () => ({ postMessage() {} });
      window.__hostPost = (message) =>
        window.dispatchEvent(new MessageEvent("message", { data: message }));
    });
    await p.goto(`http://localhost:${port}/${app}`, { waitUntil: "networkidle0" });
    await setup(p);
    await new Promise((resolve) => setTimeout(resolve, 500));
    const outPath = path.join(shotsDir, `${app}.png`);
    await p.screenshot({ path: outPath, type: "png" });
    console.log(
      `${path.relative(repoRoot, outPath)} — ${width}×${height} PNG — ${(fs.statSync(outPath).size / 1024).toFixed(1)} KB`
    );
    await p.close();
  };

  const load = (p, message) => p.evaluate((m) => window.__hostPost(m), message);
  const waitSheets = (p) =>
    p.waitForFunction(
      () => document.querySelectorAll(".rs-page, .pagedjs_page").length > 0,
      { timeout: 20000 }
    );

  await shoot("designer", 1280, 1200, async (p) => {
    await load(p, {
      type: "load",
      ir: sampleIr,
      mode: "data",
      sample,
      locale: "en",
      precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
      wasmUri: `http://localhost:${port}/runtime-wasm.wasm`,
    });
    await waitSheets(p);
    await p.evaluate(() => {
      document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.dispatchEvent(
        new MouseEvent("click", { bubbles: true })
      );
    });
  });

  await shoot("preview", 1280, 1200, async (p) => {
    await load(p, {
      type: "render",
      ir: sampleIr,
      sample,
      locale: "en",
      wasmUri: `http://localhost:${port}/runtime-wasm.wasm`,
    });
    await waitSheets(p);
  });

  await shoot("props", 380, 800, async (p) => {
    await load(p, {
      type: "selection",
      id: "docTitle",
      componentType: "Text",
      fields: {
        label: { type: "text", label: "Name in outline", section: "content", help: "A short name for the outline." },
        text: { type: "text", label: "Text", section: "content", help: "The paragraph text." },
        breakBefore: {
          type: "select",
          label: "Page break before",
          section: "pagination",
          help: "Start a new page before this block.",
          options: [
            { label: "Automatic", value: "auto" },
            { label: "New page", value: "page" },
          ],
        },
      },
      values: { label: "Invoice title", text: "Invoice", breakBefore: "auto" },
      fieldPaths: ["customer.name", "customer.country", "item.sku"],
      collectionPaths: ["items"],
      editorUnit: "mm",
      locale: "en",
    });
  });

  await shoot("losses", 420, 800, async (p) => {
    await load(p, {
      type: "losses",
      ir: {
        ...sampleIr,
        losses: [
          {
            occurrenceId: "shot-1",
            catalogId: "loss.kind.chart",
            status: "open",
            sourceRef: "RevenueChart",
            message: "chart shape outside the closed bar/line/pie set",
            nodeIds: [],
          },
          {
            occurrenceId: "shot-2",
            catalogId: "loss.data.connections",
            status: "outOfScope",
            sourceRef: "SalesConnection",
            payload: "hostData",
            nodeIds: [],
          },
        ],
      },
      locale: "en",
    });
  });

  await new Promise((resolve) => server.close(resolve));
}

await browser.close();
