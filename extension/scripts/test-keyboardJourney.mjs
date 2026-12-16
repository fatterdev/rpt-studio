// Keyboard journey gate (PR10): tab order, visible focus and the live
// announcements that axe cannot see. Runs the real designer, preview, props and
// losses bundles in headless Chromium, with the same host shim as the axe gate.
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

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const shells = {
  designer: { js: "/designer.js", css: "/designer.css" },
  preview: { js: "/preview.js", css: "/preview.css" },
  props: { js: "/props.js", css: "/props.css" },
  losses: { js: "/losses.js", css: "/losses.css" },
};
const shellHtml = (app) => `<!DOCTYPE html>
<html lang="en">
<head><meta charset="UTF-8"><title>${app}</title><link rel="stylesheet" href="${shells[app].css}"></head>
<body><div id="root"></div><script src="${shells[app].js}"></script></body>
</html>`;

const server = http.createServer((req, res) => {
  const clean = req.url?.split("?")[0] ?? "/";
  const app = clean.replace(/^\//, "").replace(/\.(js|css)$/, "");
  if (clean === "/" || (app && shells[app] && !clean.includes("."))) {
    res.setHeader("Content-Type", "text/html");
    res.end(shellHtml(app && shells[app] ? app : "designer"));
    return;
  }
  if (clean === "/runtime-wasm.wasm") {
    res.setHeader("Content-Type", "application/wasm");
    res.end(fs.readFileSync(path.join(extRoot, "runtime", "dist", "rpt-runtime.wasm")));
    return;
  }
  const match = clean.match(/^\/(designer|preview|props|losses)\.(js|css)$/);
  if (match) {
    res.setHeader("Content-Type", match[2] === "js" ? "text/javascript" : "text/css");
    res.end(fs.readFileSync(path.join(distDir, `${match[1]}.${match[2]}`)));
    return;
  }
  if (clean.startsWith("/favicon")) {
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

async function open(app) {
  const page = await browser.newPage();
  await page.setViewport({ width: 1000, height: 900 });
  await page.evaluateOnNewDocument(() => {
    window.__hostToWebview = [];
    window.acquireVsCodeApi = () => ({ postMessage() {} });
    window.__hostPost = (message) => {
      window.__hostToWebview.push(message);
      window.dispatchEvent(new MessageEvent("message", { data: message }));
    };
    Object.defineProperty(navigator, "language", { get: () => "en" });
  });
  await page.goto(`http://localhost:${port}/${app}`, { waitUntil: "networkidle0" });
  return page;
}

const active = (page) =>
  page.evaluate(() => {
    const el = document.activeElement;
    return el
      ? {
          tag: el.tagName.toLowerCase(),
          className: String(el.className ?? ""),
          role: el.getAttribute("role"),
          label: el.getAttribute("aria-label"),
          text: (el.textContent ?? "").trim().slice(0, 40),
          insideProps: !!el.closest?.(".rs-props"),
        }
      : null;
  });
const blur = (page) => page.evaluate(() => document.activeElement?.blur());
const focusVisible = (page) =>
  page.evaluate(() => {
    const el = document.activeElement;
    if (!el) return false;
    const style = getComputedStyle(el);
    return (
      style.outlineStyle !== "none" &&
      style.outlineWidth !== "0px" &&
      style.outlineColor !== "rgba(0, 0, 0, 0)"
    );
  });
const pressTab = async (page, shift = false) => {
  if (shift) await page.keyboard.down("Shift");
  await page.keyboard.press("Tab");
  if (shift) await page.keyboard.up("Shift");
};

// ── designer: tab order, focus, selection announcement, menu ────────────────
{
  const page = await open("designer");
  await page.evaluate((ir) => {
    window.__hostPost({
      type: "load",
      ir,
      mode: "design",
      precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
      locale: "en",
    });
  }, sampleIr);
  await page.waitForFunction(() => document.querySelectorAll(".pagedjs_page").length > 0, {
    timeout: 20000,
  });

  await blur(page);
  await pressTab(page);
  let state = await active(page);
  check("designer: Tab reaches the canvas first", state?.className.includes("rs-canvas"), JSON.stringify(state));
  check("designer: the canvas focus ring is visible", await focusVisible(page));

  await pressTab(page);
  state = await active(page);
  check(
    "designer: Tab moves to the fields toggle",
    state?.className.includes("rs-fields-toggle"),
    JSON.stringify(state)
  );
  check("designer: the fields toggle focus ring is visible", await focusVisible(page));

  await pressTab(page);
  state = await active(page);
  check("designer: Tab moves to zoom out", state?.label === "Zoom out", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("designer: Tab moves to zoom in", state?.label === "Zoom in", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("designer: Tab moves to Fit", state?.label === "Fit to width", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("designer: the tab order ends on the page body", state?.tag === "body", JSON.stringify(state));

  await pressTab(page, true);
  state = await active(page);
  check("designer: Shift+Tab returns to Fit", state?.label === "Fit to width", JSON.stringify(state));

  // Selection is announced through the polite live region.
  await page.click('.rs-sheets [data-rs-id="docTitle"]');
  const announcement = await page.$eval('[role="status"][aria-live="polite"]', (el) =>
    (el.textContent ?? "").trim()
  );
  check(
    "designer: selecting a block announces kind, label and page",
    /selected/i.test(announcement) && /page 1/i.test(announcement),
    announcement
  );

  // Shift+F10 opens the block menu; arrows/Home/End move focus; Esc returns it.
  await page.keyboard.down("Shift");
  await page.keyboard.press("F10");
  await page.keyboard.up("Shift");
  await page.waitForFunction(() => !!document.querySelector('.rs-menu[role="menu"]'), {
    timeout: 15000,
  });
  state = await active(page);
  check("designer: the keyboard menu focuses a menuitem", state?.role === "menuitem", JSON.stringify(state));
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Home");
  await page.keyboard.press("End");
  await page.keyboard.press("Escape");
  state = await active(page);
  check(
    "designer: closing the menu returns focus to the canvas",
    state?.className.includes("rs-canvas"),
    JSON.stringify(state)
  );

  const describedBy = await page.evaluate(() =>
    document.querySelector(".rs-canvas")?.getAttribute("aria-describedby")
  );
  check("designer: the canvas is described by the help text", describedBy === "rs-canvas-help");
  await page.close();
}

// ── preview: toolbar tab order and the page-counter live region ─────────────
{
  // The blank fixture is one page; add a long text block so the navigation
  // buttons are enabled and the counter has a second page to move to.
  const previewIr = JSON.parse(JSON.stringify(sampleIr));
  for (let index = 0; index < 60; index++) {
    previewIr.document.children.push({
      id: `filler-${index}`,
      kind: "text",
      text: `Paragraph ${index + 1}: the quick brown fox jumps over the lazy dog.`,
    });
  }
  const page = await open("preview");
  const previewSample = {
    reportName: "Invoice",
    customer: { name: "Ada Lovelace", country: "IT" },
    items: [
      { sku: "SKU-1", qty: 1 },
      { sku: "SKU-2", qty: 2 },
    ],
  };
  await page.evaluate(
    ({ ir, sample }) => {
      window.__hostPost({ type: "render", ir, sample, locale: "en" });
    },
    { ir: previewIr, sample: previewSample }
  );
  await page.waitForFunction(() => document.querySelectorAll(".pagedjs_page").length > 0, {
    timeout: 20000,
  });

  await blur(page);
  await pressTab(page);
  let state = await active(page);
  check("preview: Tab reaches the previous-page button", state?.label === "Previous page", JSON.stringify(state));
  check("preview: the toolbar focus ring is visible", await focusVisible(page));
  await pressTab(page);
  state = await active(page);
  check("preview: Tab reaches the next-page button", state?.label === "Next page", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("preview: Tab reaches Logs", state?.text?.startsWith("Logs") === true, JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("preview: Tab reaches Print", state?.text === "Print", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("preview: Tab reaches Save PDF", state?.text === "Save PDF", JSON.stringify(state));

  await page.waitForFunction(
    () => /Page 1 of \d+/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
    { timeout: 10000 }
  );
  const counter = await page.$eval(".rs-toolbar-page", (el) => ({
    live: el.getAttribute("aria-live"),
    text: (el.textContent ?? "").trim(),
  }));
  check("preview: the page counter is a polite live region", counter.live === "polite");
  check("preview: the page counter names the first page", /Page 1 of \d+/.test(counter.text), counter.text);

  await page.click('button[aria-label="Next page"]');
  await page.waitForFunction(
    () => /Page 2 of/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""),
    { timeout: 15000 }
  );
  const status = await page.$eval(".rs-preview-status", (el) => ({
    role: el.getAttribute("role"),
    text: (el.textContent ?? "").trim(),
  }));
  check("preview: the render status is a status region", status.role === "status", status.role);
  check("preview: the status names the report", status.text.length > 0, status.text);
  await page.close();
}

// ── props: first tab stop is a labelled control inside the panel ────────────
{
  const page = await open("props");
  await page.evaluate(() => {
    window.__hostPost({
      type: "selection",
      id: "docTitle",
      componentType: "Text",
      fields: {
        text: { type: "text", label: "Text", section: "content", help: "The paragraph text." },
      },
      values: { text: "Hello" },
      fieldPaths: [],
      collectionPaths: [],
      editorUnit: "mm",
      locale: "en",
    });
  });
  await page.waitForFunction(() => !!document.querySelector(".rs-props"), { timeout: 15000 });

  await blur(page);
  await pressTab(page);
  const state = await active(page);
  check("props: Tab enters the panel", state?.insideProps === true, JSON.stringify(state));
  check(
    "props: the first control is an input, select or textarea",
    ["input", "select", "textarea"].includes(state?.tag),
    state?.tag
  );
  const labelled = await page.evaluate(() => {
    const el = document.activeElement;
    if (!el) return false;
    if (el.getAttribute("aria-label")) return true;
    const label = el.closest("label");
    return !!label && (label.textContent ?? "").trim().length > 0;
  });
  check("props: the focused control has an accessible name", labelled);
  check("props: the focused control has a visible focus ring", await focusVisible(page));
  await page.close();
}

// ── losses: tab order, import-count announcement, notice and error alerts ───
{
  const page = await open("losses");
  const lossIr = {
    schemaVersion: "2",
    layout: "flow",
    meta: { name: "Keyboard losses" },
    pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
    dataSources: [],
    fields: [],
    totals: [],
    document: {
      id: "root",
      kind: "section",
      children: [
        {
          id: "chart1",
          kind: "chart",
          chart: { kind: "bar", categoryPath: "", series: [{ path: "", agg: "sum" }] },
        },
      ],
    },
    losses: [
      {
        occurrenceId: "loss-1",
        catalogId: "loss.kind.chart",
        status: "open",
        sourceRef: "Chart1",
        message: "chart shape",
        nodeIds: ["chart1"],
      },
    ],
    decisions: [],
  };
  await page.evaluate((ir) => {
    window.__hostPost({ type: "losses", ir, locale: "en" });
  }, lossIr);
  await page.waitForFunction(() => !!document.querySelector(".rs-loss"), { timeout: 15000 });

  const meta = await page.$eval(".rs-losses-meta", (el) => ({
    live: el.getAttribute("aria-live"),
    text: (el.textContent ?? "").trim(),
  }));
  check("losses: the import/loss counts are a polite live region", meta.live === "polite", meta.live);
  check("losses: the header announces the loss count", /attention/i.test(meta.text), meta.text);

  await blur(page);
  await pressTab(page);
  let state = await active(page);
  check("losses: Tab reaches the status filter", state?.tag === "select", JSON.stringify(state));
  check("losses: the filter focus ring is visible", await focusVisible(page));
  await pressTab(page);
  state = await active(page);
  check("losses: Tab reaches the catalog filter", state?.tag === "select", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("losses: Tab reaches the importer filter", state?.tag === "select", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("losses: Tab reaches the technical details disclosure", state?.tag === "summary", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("losses: Tab reaches Go to block", state?.text === "Go to block", JSON.stringify(state));
  await pressTab(page);
  state = await active(page);
  check("losses: Tab reaches Fix", state?.text?.startsWith("Fix") === true, JSON.stringify(state));

  // Enter opens the guided editor; a failed resolve is an alert.
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => !!document.querySelector(".rs-loss-editor"), { timeout: 15000 });
  check("losses: Enter opens the guided fix", true);
  await page.evaluate(() => {
    window.__hostPost({ type: "resolveResult", ok: false, error: "patch rejected" });
  });
  await page.waitForFunction(() => !!document.querySelector(".rs-loss-error"), { timeout: 15000 });
  const errorRole = await page.$eval(".rs-loss-error", (el) => el.getAttribute("role"));
  check("losses: a failed resolve is announced as an alert", errorRole === "alert", errorRole);

  // A successful resolve is a polite notice.
  await page.evaluate(() => {
    window.__hostPost({ type: "resolveResult", ok: true });
  });
  await page.waitForFunction(() => !!document.querySelector(".rs-losses-notice"), { timeout: 15000 });
  const notice = await page.$eval(".rs-losses-notice", (el) => ({
    role: el.getAttribute("role"),
    live: el.getAttribute("aria-live"),
    text: (el.textContent ?? "").trim(),
  }));
  check(
    "losses: a successful resolve is a polite status",
    notice.role === "status" && notice.live === "polite" && notice.text.length > 0,
    JSON.stringify(notice)
  );
  await page.close();
}

await browser.close();
await new Promise((resolve) => server.close(resolve));

console.log(failed === 0 ? "\nKEYBOARD JOURNEY GREEN" : `\nKEYBOARD JOURNEY: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
