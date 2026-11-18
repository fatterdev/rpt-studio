// Accessibility gate (D017 / WP31): axe-core (WCAG A/AA) on the four real
// webview bundles, plus source-level checks for the behaviours axe cannot see
// (live-region announcements, keyboard context menu, reduced motion, forced
// colors). Zero critical violations is the bar.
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
const axePath = require.resolve("axe-core/axe.min.js");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// ── source-level contract ────────────────────────────────────────────────────
const read = (file) => fs.readFileSync(path.join(extRoot, file), "utf8");
const canvas = read("webview/src/designer/canvas.tsx");
const interactions = read("webview/src/designer/interactions.ts");
const preview = read("webview/src/preview/main.ts");
const props = read("webview/src/props/main.tsx");
const losses = read("webview/src/losses/main.tsx");
const tokens = read("webview/src/shared/tokens.css");

check("designer: canvas is a labelled application region", canvas.includes('role="application"') && canvas.includes("aria-label={t(\"canvas\")}"));
check("designer: canvas is keyboard focusable", canvas.includes("tabIndex={0}"));
check("designer: instructions are described by id", canvas.includes('aria-describedby="rs-canvas-help"'));
check("designer: a polite live region announces selection", canvas.includes('role="status"') && canvas.includes('aria-live="polite"'));
check("designer: selection announcement carries kind, label and page", canvas.includes('t("selectionAnnouncement"'));
check("designer: click moves focus to the canvas", canvas.includes("canvas.focus({ preventScroll: true })"));
check("designer: ContextMenu / Shift+F10 opens the block menu", canvas.includes('event.key === "ContextMenu"') && canvas.includes('event.key === "F10"'));
check("designer: menu handles arrows, Home and End", interactions.includes('case "ArrowDown"') && interactions.includes('case "Home"') && interactions.includes('case "End"'));
check("designer: menu returns focus when it closes", interactions.includes("menuReturnFocus") && interactions.includes("target.focus({ preventScroll: true })"));
check("designer: menu has an accessible name", interactions.includes('setAttribute("aria-label", t("menuLabel"))'));
check("preview: toolbar is a labelled toolbar", preview.includes('setAttribute("role", "toolbar")') && preview.includes('t("toolbar")'));
check("preview: page counter is a live region", preview.includes('setAttribute("aria-live", "polite")'));
check("preview: nav buttons have labels", preview.includes('t("previousPage")') && preview.includes('t("nextPage")'));
check("props: every control is wrapped by its label", props.includes("<label className=\"rs-props-field\"") && props.includes("field.label ?? name"));
check("props: the help affordance has a name", props.includes("aria-label={field.help}"));
check("losses: actions are real buttons", losses.includes("<button") && losses.includes("onClick={() => beginResolve(entry)}"));
check("tokens: reduced motion is a hard preference", tokens.includes("prefers-reduced-motion: reduce"));
check("tokens: forced colors swap the accents", tokens.includes("forced-colors: active") && tokens.includes("Highlight"));
for (const css of [
  "webview/src/designer/styles.css",
  "webview/src/preview/styles.css",
  "webview/src/props/styles.css",
  "webview/src/losses/styles.css",
]) {
  check(`${css}: focus is visible`, read(css).includes(":focus-visible"));
}

// ── real bundles + axe ──────────────────────────────────────────────────────
const shells = {
  designer: {
    js: "/designer.js",
    css: "/designer.css",
    body: '<div id="root"></div>',
  },
  preview: {
    js: "/preview.js",
    css: "/preview.css",
    body: '<div id="root"></div>',
  },
  props: {
    js: "/props.js",
    css: "/props.css",
    body: '<div id="root"></div>',
  },
  losses: {
    js: "/losses.js",
    css: "/losses.css",
    body: '<div id="root"></div>',
  },
};
const shellHtml = (app) => `<!DOCTYPE html>
<html lang="en">
<head><meta charset="UTF-8"><title>${app}</title><link rel="stylesheet" href="${shells[app].css}"></head>
<body>${shells[app].body}<script src="${shells[app].js}"></script></body>
</html>`;

const server = http.createServer((req, res) => {
  const app = req.url?.split("?")[0]?.replace(/^\//, "").replace(/\.(js|css)$/, "");
  if (req.url === "/" || (app && shells[app] && !req.url.includes("."))) {
    res.setHeader("Content-Type", "text/html");
    res.end(shellHtml(app && shells[app] ? app : "designer"));
    return;
  }
  if (req.url === "/runtime-wasm.wasm") {
    res.setHeader("Content-Type", "application/wasm");
    res.end(fs.readFileSync(path.join(distDir, "runtime-wasm.wasm")));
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

const browser = await puppeteer.launch({
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});

async function open(app, locale = "en") {
  const page = await browser.newPage();
  await page.setViewport({ width: 1000, height: 900 });
  await page.evaluateOnNewDocument((lang) => {
    window.__hostToWebview = [];
    window.acquireVsCodeApi = () => ({ postMessage() {} });
    window.__hostPost = (message) => {
      window.__hostToWebview.push(message);
      window.dispatchEvent(new MessageEvent("message", { data: message }));
    };
    Object.defineProperty(navigator, "language", { get: () => lang });
  }, locale);
  await page.goto(`http://localhost:${port}/${app}`, { waitUntil: "networkidle0" });
  return page;
}

async function runAxe(page, label) {
  await page.addScriptTag({ path: axePath });
  const result = await page.evaluate(async () => {
    const report = await window.axe.run(document, {
      runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] },
    });
    return report.violations.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(" ")),
    }));
  });
  const critical = result.filter((violation) => violation.impact === "critical");
  const serious = result.filter((violation) => violation.impact === "serious");
  check(`${label}: zero critical axe violations`, critical.length === 0, JSON.stringify(critical));
  if (serious.length > 0) {
    console.log(
      `  note: ${serious.length} serious axe finding(s) on ${label}: ${JSON.stringify(serious)}`
    );
  }
  return result;
}

const designer = await open("designer");
await designer.evaluate((ir) => {
  window.__hostPost({
    type: "load",
    ir,
    mode: "design",
    precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
    locale: "en",
  });
}, sampleIr);
await designer.waitForFunction(() => document.querySelectorAll(".pagedjs_page").length > 0, { timeout: 20000 });
const designerResult = await runAxe(designer, "designer (initial)");
check(
  "designer: axe sees a labelled application region",
  designerResult.every((violation) => violation.id !== "aria-allowed-role")
);
await designer.click('.rs-sheets [data-rs-id="docTitle"]');
await designer.keyboard.down("Shift");
await designer.keyboard.press("F10");
await designer.keyboard.up("Shift");
await designer.waitForFunction(() => !!document.querySelector('.rs-menu[role="menu"]'), { timeout: 5000 });
check(
  "designer: keyboard menu focuses its first item",
  await designer.evaluate(() => document.activeElement?.getAttribute("role") === "menuitem")
);
await runAxe(designer, "designer (menu open)");
await designer.close();

const previewPage = await open("preview");
await previewPage.evaluate((ir) => {
  window.__hostPost({ type: "render", ir, sample: {}, locale: "en" });
}, sampleIr);
await previewPage.waitForFunction(() => document.querySelectorAll(".pagedjs_page").length > 0, { timeout: 20000 });
const previewResult = await runAxe(previewPage, "preview");
check(
  "preview: toolbar buttons are reachable",
  await previewPage.evaluate(() => document.querySelectorAll(".rs-print-toolbar button").length >= 4)
);
check(
  "preview: the page counter names the first page",
  await previewPage.evaluate(() => /Page 1 of \d+/.test(document.querySelector(".rs-toolbar-page")?.textContent ?? ""))
);
await previewPage.close();

const propsPage = await open("props");
await propsPage.evaluate(() => {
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
await propsPage.waitForFunction(() => !!document.querySelector(".rs-props"), { timeout: 5000 });
await runAxe(propsPage, "props");
await propsPage.close();

const lossesPage = await open("losses");
await lossesPage.evaluate((ir) => {
  window.__hostPost({
    type: "losses",
    ir: {
      ...ir,
      losses: [
        {
          occurrenceId: "loss-1",
          catalogId: "loss.kind.chart",
          status: "open",
          sourceRef: "Chart1",
          message: "chart shape",
          nodeIds: [],
        },
      ],
    },
    locale: "en",
  });
}, sampleIr);
await lossesPage.waitForFunction(() => !!document.querySelector(".rs-loss"), { timeout: 5000 });
await runAxe(lossesPage, "losses");
await lossesPage.close();

await browser.close();
await new Promise((resolve) => server.close(resolve));

console.log(failed === 0 ? "\nWEBVIEW A11Y GREEN" : `\nWEBVIEW A11Y: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
