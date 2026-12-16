// Print-surface E2E (D017 / WP31): the real preview bundle renders the sample
// data into Paged.js pages, the toolbar navigates, Print calls the dialog and
// Save PDF posts the host request; the Italian bundle drives the same chrome.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";
import puppeteer from "puppeteer";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const distDir = path.join(extRoot, "webview", "dist");
const require = createRequire(import.meta.url);
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));
const sampleIr = JSON.parse(
  runtimeWasm.migrate_report(
    fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
  )
).ir;

// A long flow document: the page counter and the next/previous buttons need
// more than one real Paged.js sheet.
const longIr = structuredClone(sampleIr);
for (let i = 0; i < 60; i++) {
  longIr.document.children.push({
    id: `para-${i}`,
    kind: "text",
    text: `Paragraph ${i + 1}: the quick brown fox jumps over the lazy dog.`,
  });
}

const sample = {
  reportName: "Invoice",
  customer: { name: "Ada Lovelace", country: "IT" },
  items: [
    { sku: "SKU-1", qty: 1 },
    { sku: "SKU-2", qty: 2 },
  ],
};

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const html = `<!DOCTYPE html>
<html lang="en"><head><meta charset="UTF-8"><title>preview</title>
<link rel="stylesheet" href="/preview.css"></head>
<body><div id="root"></div><script src="/preview.js"></script></body></html>`;

const server = http.createServer((req, res) => {
  if (req.url === "/") {
    res.setHeader("Content-Type", "text/html");
    res.end(html);
    return;
  }
  if (req.url === "/preview.js") {
    res.setHeader("Content-Type", "text/javascript");
    res.end(fs.readFileSync(path.join(distDir, "preview.js")));
    return;
  }
  if (req.url === "/preview.css") {
    res.setHeader("Content-Type", "text/css");
    res.end(fs.readFileSync(path.join(distDir, "preview.css")));
    return;
  }
  if (req.url === "/runtime-wasm.wasm") {
    // One web wasm copy ships: runtime/dist (the webview no longer emits one).
    res.setHeader("Content-Type", "application/wasm");
    res.end(fs.readFileSync(path.join(extRoot, "runtime", "dist", "rpt-runtime.wasm")));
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

const browser = await puppeteer.launch({
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const page = await browser.newPage();
await page.setViewport({ width: 1000, height: 900 });
await page.evaluateOnNewDocument(() => {
  window.__toHost = [];
  window.__printed = 0;
  window.acquireVsCodeApi = () => ({
    postMessage: (message) => window.__toHost.push(message),
  });
  window.__hostPost = (message) =>
    window.dispatchEvent(new MessageEvent("message", { data: message }));
  window.print = () => {
    window.__printed++;
  };
});
await page.goto(`http://localhost:${port}/`, { waitUntil: "networkidle0" });

const post = (message) => page.evaluate((m) => window.__hostPost(m), message);
const waitForPages = (min) =>
  page.waitForFunction(
    (n) => document.querySelectorAll(".rs-pages .pagedjs_page").length >= n,
    { timeout: 20000 },
    min
  );

await post({
  type: "render",
  ir: longIr,
  sample,
  locale: "en",
  wasmUri: `http://localhost:${port}/runtime-wasm.wasm`,
});
await waitForPages(2);
await page.waitForFunction(
  () => /^Page 1 of \d+$/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
  { timeout: 20000 }
);
const pageText = await page.evaluate(() =>
  [...document.querySelectorAll(".rs-pages .pagedjs_page")].map((p) => p.textContent).join("\n")
);
check("preview: renders the sample data, not placeholders", pageText.includes("Ada Lovelace") && pageText.includes("SKU-1"));
check("preview: the repeat renders both sample rows", pageText.includes("SKU-2"));
check(
  "preview: the status names the sample data",
  await page.evaluate(() => /with sample data/.test(document.querySelector(".rs-preview-status")?.textContent ?? ""))
);
check(
  "preview: toolbar exposes navigation, Logs, Print and Save PDF",
  await page.evaluate(() => {
    const buttons = [...document.querySelectorAll(".rs-print-toolbar button")];
    return (
      buttons.length === 5 &&
      buttons.some((b) => b.textContent?.startsWith("Logs")) &&
      buttons.some((b) => b.textContent === "Print") &&
      buttons.some((b) => b.textContent === "Save PDF") &&
      !!document.querySelector(".rs-print-toolbar[role='toolbar']")
    );
  })
);
const pages = await page.evaluate(() => document.querySelectorAll(".rs-pages .pagedjs_page").length);
check(
  "preview: the counter starts on page 1",
  await page.evaluate(() => /^Page 1 of \d+$/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? "")),
  `${pages} page(s)`
);

// Next scrolls to the second sheet and updates the counter.
await page.evaluate(() => document.querySelectorAll(".rs-toolbar-nav")[1]?.click());
await page.waitForFunction(() => window.scrollY > 0, { timeout: 15000 });
await page.waitForFunction(
  () => /^Page 2 of \d+$/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
  { timeout: 15000 }
);
check("preview: next page updates the counter", true);
const scrollAfterNext = await page.evaluate(() => window.scrollY);
check("preview: next page scrolls the sheets", scrollAfterNext > 0, `${scrollAfterNext}px`);
await page.evaluate(() => document.querySelectorAll(".rs-toolbar-nav")[0]?.click());
await page.waitForFunction(
  () => /^Page 1 of \d+$/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
  { timeout: 15000 }
);
check("preview: previous page returns to the first sheet", true);

// Print calls the dialog.
await page.evaluate(() => {
  [...document.querySelectorAll(".rs-print-toolbar button")]
    .find((b) => b.textContent === "Print")
    ?.click();
});
check("preview: Print calls window.print", (await page.evaluate(() => window.__printed)) === 1);

// Save PDF posts to the host; the host answer lands in the status line.
await page.evaluate(() => {
  [...document.querySelectorAll(".rs-print-toolbar button")]
    .find((b) => b.textContent === "Save PDF")
    ?.click();
});
await page.waitForFunction(() => window.__toHost.some((m) => m.type === "savePdf"), { timeout: 15000 });
check("preview: Save PDF posts the host request", true);
check(
  "preview: the button is disabled while the host writes",
  await page.evaluate(() => document.querySelector(".rs-toolbar-pdf")?.disabled === true)
);
await post({ type: "pdfResult", ok: true, path: "export/invoice.pdf" });
await page.waitForFunction(
  () => /Saved export\/invoice\.pdf/.test(document.querySelector(".rs-preview-status")?.textContent ?? ""),
  { timeout: 15000 }
);
check("preview: the host result is shown and the button recovers", await page.evaluate(() => document.querySelector(".rs-toolbar-pdf")?.disabled === false));

// The Italian bundle drives the same chrome.
await post({
  type: "render",
  ir: longIr,
  sample,
  locale: "it-IT",
  wasmUri: `http://localhost:${port}/runtime-wasm.wasm`,
});
await page.waitForFunction(
  () => /Pagina 1 di \d+/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
  { timeout: 20000 }
);
check(
  "preview: Italian toolbar and counter",
  await page.evaluate(() => {
    const labels = [...document.querySelectorAll(".rs-print-toolbar button")].map((b) => b.textContent);
    return labels.includes("Stampa") && labels.includes("Salva PDF");
  })
);
check(
  "preview: the document language follows the bundle",
  await page.evaluate(() => document.documentElement.lang === "it-IT")
);

await browser.close();
await new Promise((resolve) => server.close(resolve));
console.log(failed === 0 ? "\nPREVIEW PRINT SURFACE GREEN" : `\nPREVIEW PRINT SURFACE: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
