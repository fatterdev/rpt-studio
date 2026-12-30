// Browser-level E2E (real Chromium): loads the REAL dist bundles
// (webview/dist/designer.js built by webview/build.mjs) in headless Chrome,
// shims acquireVsCodeApi like the VS Code webview does, and drives the full
// host ⇄ canvas protocol. This is the closest automated reproduction of the
// designer webview — real layout, real Paged.js chunking (overflow pagination
// included, which the happy-dom harness cannot exercise).
import puppeteer from "puppeteer";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const distDir = path.join(extRoot, "webview", "dist");
const require = createRequire(import.meta.url);
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

// The browser canvas only ever receives v2 (the host migrates on open).
const sampleIr = JSON.parse(
  runtimeWasm.migrate_report(
    fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
  )
).ir;

// ── assertion helpers ────────────────────────────────────────────────────────
let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const pageErrors = [];
const consoleErrors = [];

// ── serve the real bundles ───────────────────────────────────────────────────
const html = `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <link rel="stylesheet" href="/designer.css">
</head>
<body>
  <div id="root"></div>
  <script src="/designer.js"></script>
</body>
</html>`;

const server = http.createServer((req, res) => {
  const serve = (file, type) => {
    res.setHeader("Content-Type", type);
    res.end(fs.readFileSync(file));
  };
  if (req.url === "/") {
    res.setHeader("Content-Type", "text/html");
    res.end(html);
    return;
  }
  if (req.url === "/designer.js") return serve(path.join(distDir, "designer.js"), "text/javascript");
  if (req.url === "/designer.css") return serve(path.join(distDir, "designer.css"), "text/css");
  if (req.url?.startsWith("/favicon")) {
    res.writeHead(204).end();
    return;
  }
  res.writeHead(404).end();
});
await new Promise((r) => server.listen(0, r));
const port = server.address().port;

const browser = await puppeteer.launch({
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const page = await browser.newPage();
await page.setViewport({ width: 1000, height: 1400 });
page.on("pageerror", (err) => pageErrors.push(String(err)));
page.on("console", (msg) => {
  if (msg.type() === "error") consoleErrors.push(msg.text());
});

await page.evaluateOnNewDocument(() => {
  window.__canvasToHost = [];
  window.__hostToCanvas = [];
  window.acquireVsCodeApi = () => ({
    postMessage: (message) => {
      window.__canvasToHost.push(message);
    },
  });
  window.__hostPost = (message) => {
    window.__hostToCanvas.push(message);
    window.dispatchEvent(new MessageEvent("message", { data: message }));
  };
});

await page.goto(`http://localhost:${port}/`, { waitUntil: "networkidle0" });

const canvasSent = (type) =>
  page.evaluate((t) => window.__canvasToHost.filter((m) => m.type === t), type);
const hostPost = (message) => page.evaluate((m) => window.__hostPost(m), message);
const sheets = () => page.evaluate(() => document.querySelectorAll(".pagedjs_page").length);
const sheetText = () => page.evaluate(() => [...document.querySelectorAll(".pagedjs_page")].map((p) => p.textContent).join("\n"));
const sheetIds = () =>
  page.evaluate(() => [...document.querySelectorAll(".pagedjs_page [data-rs-id]")].map((n) => n.getAttribute("data-rs-id")));
const waitForSheets = (min = 1) =>
  page.waitForFunction(
    (minN) => document.querySelectorAll(".pagedjs_page").length >= minN,
    { timeout: 15000 },
    min
  );

// ── inline text helpers (WP26a) ─────────────────────────────────────────────
const blockRect = (id) =>
  page.evaluate((blockId) => {
    const rect = document
      .querySelector(`.rs-sheets [data-rs-id="${blockId}"]`)
      ?.getBoundingClientRect();
    return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
  }, id);

// Real double-click into the block's line (left-aligned text; the badge sits
// above the block, so the line centre never hits it).
const dblclickBlock = async (id) => {
  const rect = await blockRect(id);
  if (!rect) throw new Error(`block ${id} not found on the sheet`);
  await page.mouse.click(
    rect.x + Math.min(20, rect.width / 2),
    rect.y + rect.height / 2,
    { count: 2 }
  );
};

// The block's own text without the selection badge (which lives inside it).
const visibleText = (id) =>
  page.evaluate((blockId) => {
    const el = document.querySelector(`.rs-sheets [data-rs-id="${blockId}"]`);
    if (!el) return null;
    const clone = el.cloneNode(true);
    clone.querySelectorAll(".rs-block-badge").forEach((badge) => badge.remove());
    return clone.textContent;
  }, id);

// The inline-edited DOM already shows the typed text, so waiting for that text
// alone does not prove a re-chunk. Mark the current instance and require the
// marker to disappear (a re-chunk rebuilds the sheet DOM from the host IR).
const markStale = (id) =>
  page.evaluate((blockId) => {
    document
      .querySelector(`.rs-sheets [data-rs-id="${blockId}"]`)
      ?.setAttribute("data-rs-stale", "true");
  }, id);

const waitForRechunk = (id, text) =>
  page.waitForFunction(
    ({ blockId, expected }) => {
      const el = document.querySelector(`.rs-sheets [data-rs-id="${blockId}"]`);
      return (
        !!el &&
        !el.hasAttribute("data-rs-stale") &&
        (!expected || el.textContent.includes(expected))
      );
    },
    { timeout: 10000 },
    { blockId: id, expected: text }
  );

// ── T1: open → real sheets ───────────────────────────────────────────────────
const ready = await canvasSent("ready");
check("boot: canvas sent ready", ready.length >= 1);

await hostPost({ type: "load", locale: "en", ir: sampleIr, mode: "design", sample: undefined });
await waitForSheets(1);
check("open: real page sheets render", (await sheets()) >= 1, `${await sheets()} sheet(s)`);
check("open: blocks on the sheet", (await sheetIds()).includes("docTitle") && (await sheetIds()).includes("itemsBlock"));
check("open: design placeholders visible", (await sheetText()).includes("{{ customer.name }}"));

// ── T2: click select ─────────────────────────────────────────────────────────
await page.click('.rs-sheets [data-rs-id="docTitle"]');
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
check("click: selection painted on the sheet", true);
const selEcho = await canvasSent("selectionChanged");
check("click: selection echoed to host", selEcho.at(-1)?.id === "docTitle");

// ── T2a: accessibility contract (D017 / WP31) ────────────────────────────────
check(
  "a11y: canvas is a labelled application region",
  await page.evaluate(() => {
    const canvas = document.querySelector(".rs-canvas");
    return (
      canvas?.getAttribute("role") === "application" &&
      canvas?.getAttribute("tabindex") === "0" &&
      !!canvas?.getAttribute("aria-label") &&
      !!document.getElementById(canvas?.getAttribute("aria-describedby") ?? "")
    );
  })
);
check(
  "a11y: clicking the page moves focus to the canvas",
  await page.evaluate(() => document.activeElement?.classList.contains("rs-canvas") === true)
);
check(
  "a11y: the live region announces kind, label and page",
  await page.evaluate(() => {
    const status = document.querySelector('.rs-canvas [role="status"]');
    return (
      status?.getAttribute("aria-live") === "polite" &&
      /Selected: Text “Invoice”, page 1 of \d+/.test(status?.textContent ?? "")
    );
  }),
  await page.evaluate(() => document.querySelector('.rs-canvas [role="status"]')?.textContent ?? "")
);
// Keyboard context menu: Shift+F10 opens the menu on the selection, arrows move
// focus, Escape closes and returns focus to the canvas.
await page.keyboard.down("Shift");
await page.keyboard.press("F10");
await page.keyboard.up("Shift");
await page.waitForFunction(() => !!document.querySelector('.rs-menu[role="menu"]'), { timeout: 5000 });
check(
  "a11y: Shift+F10 opens the block menu with the first item focused",
  await page.evaluate(
    () =>
      document.querySelector(".rs-menu")?.getAttribute("aria-label") === "Block actions" &&
      document.activeElement?.getAttribute("role") === "menuitem"
  )
);
const firstMenuLabel = await page.evaluate(() => document.activeElement?.textContent ?? "");
await page.keyboard.press("ArrowDown");
check(
  "a11y: ArrowDown moves focus inside the menu",
  await page.evaluate((before) => (document.activeElement?.textContent ?? "") !== before, firstMenuLabel)
);
await page.keyboard.press("Escape");
await page.waitForFunction(() => document.querySelectorAll(".rs-menu").length === 0, { timeout: 5000 });
check(
  "a11y: Escape closes the menu and restores canvas focus",
  await page.evaluate(() => document.activeElement?.classList.contains("rs-canvas") === true)
);
check(
  "a11y: the selection survives closing the menu",
  await page.evaluate(() =>
    document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true
  )
);

// ── T2b: Enter posts the Props-focus command (WP24) ─────────────────────────
await page.keyboard.press("Enter");
await page.waitForFunction(
  () =>
    window.__canvasToHost.some(
      (m) => m.type === "command" && m.command === "rpt-studio.focusProps"
    ),
  { timeout: 5000 }
);
check("keyboard: Enter posts rpt-studio.focusProps", true);

// ── T2b2: validation markers on the page (WP30) ─────────────────────────────
await hostPost({
  type: "problems",
  problems: [{ nodeId: "docTitle", severity: "error", message: "Test validation" }],
});
await page.waitForFunction(
  () =>
    document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-issue-error") === true,
  { timeout: 5000 }
);
check("problems: inline error marker painted on the block", true);
check(
  "problems: marker title carries the finding",
  await page.evaluate(
    () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.getAttribute("title") === "Test validation"
  )
);
check(
  "problems: marker never pollutes the block text",
  (await visibleText("docTitle"))?.trim() === "Invoice"
);
await hostPost({ type: "problems", problems: [] });
await page.waitForFunction(
  () =>
    document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-issue-error") === false,
  { timeout: 5000 }
);
check("problems: markers clear with the findings", true);

// ── T2c: insertion bar on a flow block (WP25) ───────────────────────────────
// Hovering the top edge of a flow block shows the gap line with `+`; the intent
// carries the slot (the sample root parent is "root" → null).
const docTitleRect = await page.evaluate(() => {
  const rect = document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check("insertion bar: flow fixture rect available", !!docTitleRect);
await page.mouse.move(docTitleRect.x + docTitleRect.width / 2, docTitleRect.y + 2);
await page.waitForFunction(() => !!document.querySelector(".rs-insert-plus"), { timeout: 5000 });
check("insertion bar: appears on hover over a flow block", true);
await page.click(".rs-insert-plus");
await page.waitForFunction(
  () => window.__canvasToHost.some((m) => m.type === "insertHere"),
  { timeout: 5000 }
);
const flowInsert = (await canvasSent("insertHere")).at(-1);
check(
  "insertion bar: flow hover posts the gap slot (root, index 0)",
  flowInsert?.parentId === null && flowInsert?.index === 0,
  JSON.stringify(flowInsert ?? null)
);
check("insertion bar: hides after the gesture", await page.evaluate(() => !document.querySelector(".rs-insert-plus")));

// ── T2c-bis: the block middle is drag space (WP26e) ─────────────────────────
// The edge band owns the `+`; hovering the centre must not show it (a short
// block at low zoom would otherwise lose its pointerdown to the button).
await page.mouse.move(
  docTitleRect.x + docTitleRect.width / 2,
  docTitleRect.y + docTitleRect.height / 2
);
await new Promise((resolve) => setTimeout(resolve, 60));
check("insertion bar: the block middle is drag space (no +)", await page.evaluate(() =>
  !document.querySelector(".rs-insert-plus")
));

// ── T2d: inline text editing on the page (WP26a) ────────────────────────────
// Double-click a plain Text block → contenteditable on the sheet; blur commits
// exactly one setProps text op (one undo step), Escape restores and posts none.
const editsBeforeInline = (await canvasSent("edit")).length;
// Hovering shows the gap affordance; starting the editor hides it (onStart).
const titleHoverRect = await blockRect("docTitle");
await page.mouse.move(titleHoverRect.x + titleHoverRect.width / 2, titleHoverRect.y + 2);
await page.waitForFunction(() => !!document.querySelector(".rs-insert-plus"), { timeout: 5000 });
await dblclickBlock("docTitle");
await page.waitForFunction(
  () => {
    const el = document.querySelector('.rs-sheets [data-rs-id="docTitle"]');
    return el?.getAttribute("contenteditable") === "true" && el.classList.contains("rs-editing");
  },
  { timeout: 5000 }
);
check("inline text: double-click enters editing (contenteditable + rs-editing)", true);
check("inline text: the insertion bar hides when editing starts", await page.evaluate(() => !document.querySelector(".rs-insert-plus")));
check("inline text: the selection badge is hidden while editing", await page.evaluate(() => {
  const badge = document.querySelector('.rs-sheets [data-rs-id="docTitle"] .rs-block-badge');
  return !badge || getComputedStyle(badge).display === "none";
}));

await page.keyboard.down("Control");
await page.keyboard.press("a");
await page.keyboard.up("Control");
await page.keyboard.type("Quarterly invoice");
check(
  "inline text: typing posts no op (no re-chunk per keystroke)",
  (await canvasSent("edit")).length === editsBeforeInline
);

// Blur on the sheet margin: the whole gesture is one op.
const flowSheet = await page.evaluate(() => {
  const rect = document.querySelector(".pagedjs_page")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y } : null;
});
check("inline text: flow sheet rect available", !!flowSheet);
await page.mouse.click(flowSheet.x + 4, flowSheet.y + 4);
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeInline
);
const inlineOps = (await canvasSent("edit")).slice(editsBeforeInline).map((message) => message.op);
check(
  "inline text: blur commits exactly one setProps text op",
  inlineOps.length === 1 &&
    inlineOps[0].op === "setProps" &&
    inlineOps[0].id === "docTitle" &&
    inlineOps[0].values?.text === "Quarterly invoice",
  JSON.stringify(inlineOps)
);
check("inline text: editing exits on blur", await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="docTitle"]');
  return el?.getAttribute("contenteditable") !== "true" && !el?.classList.contains("rs-editing");
}));

// The host applies the op; the re-chunk shows the new title (T3 pattern).
const irInline = structuredClone(sampleIr);
irInline.document.children[0].text = "Quarterly invoice";
await markStale("docTitle");
await hostPost({ type: "ir", ir: irInline });
await waitForRechunk("docTitle", "Quarterly invoice");
check("inline text: host IR re-chunk shows the new title", true);

// Escape path: no op, the rendered text comes back, the block stays selected.
const editsBeforeEsc = (await canvasSent("edit")).length;
await dblclickBlock("docTitle");
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.getAttribute("contenteditable") === "true",
  { timeout: 5000 }
);
await page.keyboard.down("Control");
await page.keyboard.press("a");
await page.keyboard.up("Control");
await page.keyboard.type("Discarded title");
await page.keyboard.press("Escape");
check("inline text: Escape posts no op", (await canvasSent("edit")).length === editsBeforeEsc);
check(
  "inline text: Escape restores the original text",
  (await visibleText("docTitle")) === "Quarterly invoice"
);
check("inline text: Escape exits editing and keeps the block selected", await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="docTitle"]');
  return el?.getAttribute("contenteditable") !== "true" && el?.classList.contains("rs-selected") === true;
}));

// The badge is chrome: a double-click on it never opens the editor.
const badgeRect = await page.evaluate(() => {
  const rect = document
    .querySelector('.rs-sheets [data-rs-id="docTitle"] .rs-block-badge')
    ?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check("inline text: badge rect available", !!badgeRect);
check("inline text: the badge is the dblclick target", await page.evaluate(({ x, y }) =>
  document.elementFromPoint(x, y)?.classList.contains("rs-block-badge") === true,
  { x: badgeRect.x + badgeRect.width / 2, y: badgeRect.y + badgeRect.height / 2 }
));
const editsBeforeBadge = (await canvasSent("edit")).length;
await page.mouse.click(
  badgeRect.x + badgeRect.width / 2,
  badgeRect.y + badgeRect.height / 2,
  { count: 2 }
);
await new Promise((resolve) => setTimeout(resolve, 200));
check("inline text: badge dblclick does not enter editing", await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="docTitle"]');
  return el?.getAttribute("contenteditable") !== "true" && !el?.classList.contains("rs-editing");
}));
check(
  "inline text: badge dblclick posts no op",
  (await canvasSent("edit")).length === editsBeforeBadge
);

// Enter is a line break, not a commit; the commit is still one op on blur.
const editsBeforeMultiline = (await canvasSent("edit")).length;
await dblclickBlock("docTitle");
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.getAttribute("contenteditable") === "true",
  { timeout: 5000 }
);
await page.keyboard.down("Control");
await page.keyboard.press("a");
await page.keyboard.up("Control");
await page.keyboard.type("Line one");
await page.keyboard.press("Enter");
await page.keyboard.type("Line two");
check(
  "inline text: Enter adds a line without committing",
  (await canvasSent("edit")).length === editsBeforeMultiline
);
// Tab moves focus out: the blur commits the same single op.
await page.keyboard.press("Tab");
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeMultiline
);
const multilineOp = (await canvasSent("edit")).at(-1)?.op;
check(
  "inline text: Tab commits one normalized multi-line op",
  multilineOp?.op === "setProps" &&
    multilineOp?.id === "docTitle" &&
    multilineOp?.values?.text === "Line one\nLine two",
  JSON.stringify(multilineOp?.values ?? null)
);
// T3 below pins the selection-survives-re-chunk behaviour: keep docTitle selected.
await hostPost({ type: "selectBlock", id: "docTitle" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);

// ── T3: Props edit → real re-chunk ───────────────────────────────────────────
const irEdited = structuredClone(sampleIr);
irEdited.document.children[0].text = "Invoice 2026";
await hostPost({ type: "ir", ir: irEdited });
await page.waitForFunction(() => [...document.querySelectorAll(".pagedjs_page")].some((p) => p.textContent.includes("Invoice 2026")), { timeout: 10000 });
check("edit: re-chunk shows new text on the sheet", true);
check("edit: selection survives re-chunk", await page.evaluate(() => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true));

// ── T4: overflow pagination (real layout — the happy-dom blind spot) ────────
const longIr = structuredClone(irEdited);
longIr.document.children = [];
for (let i = 0; i < 80; i++) {
  longIr.document.children.push({
    id: `blk${i}`,
    kind: "text",
    text: `Paragraph ${i} — `.repeat(12),
  });
}
await hostPost({ type: "ir", ir: longIr });
await page.waitForFunction(() => [...document.querySelectorAll(".pagedjs_page")].some((p) => p.querySelector('[data-rs-id="blk79"]')), { timeout: 30000 });
const overflowSheets = await sheets();
check("overflow: long document paginates into multiple sheets", overflowSheets >= 3, `${overflowSheets} sheets for 80 paragraphs`);
check("overflow: content continues across sheets", (await sheetIds()).includes("blk79"));

// ── T5: forced break via styleHints ──────────────────────────────────────────
const breakIr = structuredClone(longIr);
const itemsBlock = structuredClone(sampleIr).document.children.find((n) => n.id === "itemsBlock");
itemsBlock.styleHints = { breakBefore: "page" };
breakIr.document.children.push(itemsBlock);
await hostPost({ type: "ir", ir: breakIr });
await page.waitForFunction(
  () => {
    const pages = [...document.querySelectorAll(".pagedjs_page")];
    const repeatPage = pages.findIndex((p) => p.querySelector('[data-rs-id="itemsBlock"]'));
    const lastTextPage = pages.findIndex((p) => p.querySelector('[data-rs-id="blk79"]'));
    return lastTextPage >= 0 && repeatPage > lastTextPage;
  },
  { timeout: 30000 }
);
check("break: forced breakBefore: page starts a new sheet", true, `${await sheets()} sheets`);

// ── T6: insert via host ops → chunk + auto-select ────────────────────────────
// (host logic covered by the ops harness; here we verify the canvas reacts to
// the resulting ir/selectBlock messages)
const insertIr = structuredClone(breakIr);
insertIr.document.children.splice(1, 0, { id: "n1", kind: "text", text: "Inserted block" });
await hostPost({ type: "ir", ir: insertIr });
await hostPost({ type: "selectBlock", id: "n1" });
await page.waitForFunction(
  () =>
    [...document.querySelectorAll(".pagedjs_page")].some((p) => p.textContent.includes("Inserted block")) &&
    document.querySelector('.rs-sheets [data-rs-id="n1"]')?.classList.contains("rs-selected") === true,
  { timeout: 10000 }
);
check("insert: new block chunked and selected", true);

// ── T6b: the user's report — click elsewhere, the block must NOT vanish ──────
// (multi-sheet doc: insert landed on an early sheet; deselect by clicking the
// last page's margin, then verify n1 is still chunked and its IR is intact)
await page.click(".pagedjs_page:last-of-type");
await page.waitForFunction(() => document.querySelector(".rs-selected") === null, { timeout: 5000 });
await new Promise((r) => setTimeout(r, 600)); // let any stray re-chunk land
check("click elsewhere: inserted block stays on the sheet", await page.evaluate(
  () => [...document.querySelectorAll(".pagedjs_page")].some((p) => p.querySelector('[data-rs-id="n1"]'))
));

// ── T6c: precision layer on sheets — grid + margin guides ────────────────────
await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: true, showRulers: true, showSmartGuides: true },
});
await page.waitForFunction(() => document.querySelectorAll(".rs-sheet-grid").length >= 2, { timeout: 5000 });
check("precision: grid overlay on every sheet", await page.evaluate(() => {
  const pages = document.querySelectorAll(".pagedjs_page").length;
  return document.querySelectorAll(".rs-sheet-grid").length === pages;
}));
check("precision: margin guides visible", await page.evaluate(() => document.querySelectorAll(".rs-sheet-margins").length === document.querySelectorAll(".pagedjs_page").length));
check("precision: overlays ignore clicks", await page.evaluate(() => getComputedStyle(document.querySelector(".rs-sheet-grid")).pointerEvents === "none"));

// ── T6d: scroll-follow — selecting an off-screen block brings it into view ───
await hostPost({ type: "selectBlock", id: "n1" });
await page.waitForFunction(() => document.querySelector('.rs-sheets [data-rs-id="n1"]')?.classList.contains("rs-selected") === true, { timeout: 5000 });
check("select: off-screen block scrolled into view", await page.evaluate(() => {
  const rect = document.querySelector('.rs-sheets [data-rs-id="n1"]')?.getBoundingClientRect();
  return !!rect && rect.top >= 0 && rect.bottom <= window.innerHeight;
}));

// ── T6e: positioned document — precision layer over .rs-page (F5 §1c) ────────
// A new/blank reportset is positioned: grid, margin guides, rulers, cursor
// readout and smart guides must render over `.rs-page` sheets too, not only
// over the Paged.js flow sheets (T6c).
const positionedIr = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "positioned-precision" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 }, grid: { columns: 12 } },
  dataSources: [],
  fields: [],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    frame: { x: 0, y: 0, width: 170, height: 257 },
    children: [
      {
        id: "posHead",
        kind: "section",
        role: "pageHeader",
        frame: { x: 0, y: 0, width: 170, height: 12 },
        children: [{ id: "posTitle", kind: "text", text: "Positioned title", frame: { x: 0, y: 0, width: 100, height: 8 } }],
      },
      { id: "posBox", kind: "text", text: "Margin-aligned box", frame: { x: 10, y: 40, width: 150, height: 10 } },
      {
        id: "posBody",
        kind: "section",
        frame: { x: 20, y: 80, width: 100, height: 20 },
        children: [{ id: "posNote", kind: "text", text: "Nested in the body section", frame: { x: 0, y: 0, width: 80, height: 6 } }],
      },
    ],
  },
};
await hostPost({
  type: "load",
  locale: "en",
  ir: positionedIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: true, showRulers: true, showSmartGuides: true },
});
// The real host flow (`DesignerPanel.postLoad`): one `load` message carries the
// IR and the precision config together — and the first load arrives before the
// sheets container exists, so the config must survive that gap.
await page.waitForFunction(
  () => document.querySelectorAll(".rs-page .rs-sheet-grid").length >= 1 && document.querySelectorAll(".rs-ruler--x").length >= 1,
  { timeout: 10000 }
);

check("positioned: grid overlay on every .rs-page sheet", await page.evaluate(() => {
  const pages = document.querySelectorAll(".rs-page").length;
  return pages > 0 && document.querySelectorAll(".rs-page .rs-sheet-grid").length === pages;
}));
check("positioned: margin guides inset by pageSetup margins", await page.evaluate(() => {
  const guide = document.querySelector(".rs-page .rs-sheet-margins");
  if (!guide) return false;
  const style = getComputedStyle(guide);
  const want = (20 * 96) / 25.4; // 20 mm at 96 dpi
  return Math.abs(parseFloat(style.left) - want) < 1 && Math.abs(parseFloat(style.top) - want) < 1;
}));
check("positioned: rulers around every sheet with unit ticks", await page.evaluate(() => {
  const pages = document.querySelectorAll(".rs-page").length;
  const labels = [...document.querySelectorAll(".rs-ruler--x .rs-ruler-label")].map((n) => n.textContent);
  return (
    document.querySelectorAll(".rs-ruler--x").length === pages &&
    document.querySelectorAll(".rs-ruler--y").length === pages &&
    labels.includes("10.0") &&
    labels.includes("100.0")
  );
}));
check("positioned: size chip shows the page format", await page.evaluate(() =>
  document.querySelector(".rs-ruler--x .rs-ruler-size")?.textContent === "210.0 × 297.0 mm"
));
check("positioned: the layer ignores clicks", await page.evaluate(() =>
  getComputedStyle(document.querySelector(".rs-precision-layer")).pointerEvents === "none"
));

// §1c nesting pin: containers close with their own tag (the runtime renders
// positioned sections as divs), so a body block after a pageHeader section —
// and a sibling section — stay direct children of their page. The old
// `<section>` open + `</div>` close nested both inside the header and
// misplaced every following sibling.
check("positioned: body blocks are direct children of their page (no container nesting)", await page.evaluate(() => {
  const box = document.querySelector('[data-rs-id="posBox"]');
  const body = document.querySelector('[data-rs-id="posBody"]');
  return (
    box?.parentElement?.classList.contains("rs-page") === true &&
    body?.parentElement?.classList.contains("rs-page") === true
  );
}));
check("positioned: rendered geometry = margins + frame (stacked body)", await page.evaluate(() => {
  const pageRect = document.querySelector(".rs-page").getBoundingClientRect();
  const boxRect = document.querySelector('[data-rs-id="posBox"]').getBoundingClientRect();
  const mm = 96 / 25.4;
  // posBox frame (10, 40); body top = header extent 12; page margin 20.
  const wantLeft = (20 + 10) * mm;
  const wantTop = (20 + 12 + 40) * mm;
  return (
    Math.abs(boxRect.left - pageRect.left - wantLeft) < 1.5 &&
    Math.abs(boxRect.top - pageRect.top - wantTop) < 1.5
  );
}));
check("positioned: nested children stay inside their section", await page.evaluate(() => {
  const note = document.querySelector('[data-rs-id="posNote"]');
  return note?.closest('[data-rs-id="posBody"]') !== null;
}));
// WP26d geometry pin: a child frame is relative to the parent content box
// (docs/FORMAT.md §Positioned layout), so posNote (frame 0,0) sits at the
// posBody origin — not offset a second time by the parent's page position.
check("positioned: nested child geometry is parent-relative (0,0)", await page.evaluate(() => {
  const body = document.querySelector('[data-rs-id="posBody"]');
  const note = document.querySelector('[data-rs-id="posNote"]');
  if (!body || !note) return false;
  const parent = body.getBoundingClientRect();
  const child = note.getBoundingClientRect();
  return Math.abs(child.left - parent.left) < 1.5 && Math.abs(child.top - parent.top) < 1.5;
}));

// Cursor readout follows the pointer over the sheet, in page coordinates.
const pageCenter = await page.evaluate(() => {
  const rect = document.querySelector(".rs-page").getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
});
await page.mouse.move(pageCenter.x, pageCenter.y);
await page.waitForFunction(() => {
  const chip = document.querySelector(".rs-cursor-chip");
  return !!chip && chip.style.display !== "none" && /\d+\.\d, \d+\.\d mm/.test(chip.textContent ?? "");
}, { timeout: 5000 });
check("positioned: cursor readout shows page coordinates in the unit", true);

// Smart guides: click a block → edge lines + distance chips to the margins.
await page.click('.rs-page [data-rs-id="posBox"]');
await page.waitForFunction(
  () => document.querySelectorAll(".rs-precision-layer .rs-guide").length >= 4,
  { timeout: 5000 }
);
check("positioned: edge guides for the selected block", await page.evaluate(() =>
  document.querySelectorAll(".rs-precision-layer .rs-guide").length >= 4
));
check("positioned: distance chips against the page margins", await page.evaluate(() =>
  document.querySelectorAll(".rs-precision-layer .rs-dist").length >= 3
));
check("positioned: click still selects the block", await page.evaluate(() =>
  document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.classList.contains("rs-selected") === true
));

// ── T6e-ter: inline text on a positioned block (WP26a) ─────────────────────
const posEditsBefore = (await canvasSent("edit")).length;
await dblclickBlock("posBox");
await page.waitForFunction(
  () => {
    const el = document.querySelector('.rs-sheets [data-rs-id="posBox"]');
    return el?.getAttribute("contenteditable") === "true" && el.classList.contains("rs-editing");
  },
  { timeout: 5000 }
);
check("inline text: positioned text enters editing", true);
await page.keyboard.down("Control");
await page.keyboard.press("a");
await page.keyboard.up("Control");
await page.keyboard.type("Positioned title edited");
const positionedPage = await page.evaluate(() => {
  const rect = document.querySelector(".rs-page")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y } : null;
});
check("inline text: positioned sheet rect available", !!positionedPage);
await page.mouse.click(positionedPage.x + 4, positionedPage.y + 4);
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  posEditsBefore
);
const posInlineOp = (await canvasSent("edit")).at(-1)?.op;
check(
  "inline text: positioned blur commits one setProps text op",
  posInlineOp?.op === "setProps" &&
    posInlineOp?.id === "posBox" &&
    posInlineOp?.values?.text === "Positioned title edited",
  JSON.stringify(posInlineOp ?? null)
);
const positionedEdited = structuredClone(positionedIr);
positionedEdited.document.children.find((node) => node.id === "posBox").text = "Positioned title edited";
await markStale("posBox");
await hostPost({ type: "ir", ir: positionedEdited });
await waitForRechunk("posBox", "Positioned title edited");
check("inline text: positioned re-chunk shows the new text", true);
// T6e-bis pins "the gesture keeps the selection": keep posBox selected.
await hostPost({ type: "selectBlock", id: "posBox" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);

// ── T6e-bis: insertion bar on a positioned block (WP25) ─────────────────────
// Positioned blocks hover on their bottom edge and post the anchor id; the
// host derives the slot and the gap frame (never a stacked {0,0}).
const posBoxRect = await page.evaluate(() => {
  const rect = document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check("insertion bar: positioned fixture rect available", !!posBoxRect);
await page.mouse.move(posBoxRect.x + posBoxRect.width / 2, posBoxRect.y + posBoxRect.height - 2);
await page.waitForFunction(() => !!document.querySelector(".rs-insert-plus"), { timeout: 5000 });
check("insertion bar: appears on hover over a positioned block", true);
await page.click(".rs-insert-plus");
await page.waitForFunction(
  () => window.__canvasToHost.some((m) => m.type === "insertHere" && m.anchorId === "posBox"),
  { timeout: 5000 }
);
const posInsert = (await canvasSent("insertHere")).at(-1);
check(
  "insertion bar: positioned hover posts the anchor",
  posInsert?.anchorId === "posBox",
  JSON.stringify(posInsert ?? null)
);
check("insertion bar: positioned gesture keeps the selection", await page.evaluate(() =>
  document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.classList.contains("rs-selected") === true
));

// ── T6g: Escape cancels a drag without any host op ──────────────────────────
const escStart = await page.evaluate(() => {
  const rect = document.querySelector('[data-rs-id="posBox"]').getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
});
const editsAtCancel = (await canvasSent("edit")).length;
await page.mouse.move(escStart.x, escStart.y);
await page.mouse.down();
await page.mouse.move(escStart.x + 60, escStart.y + 10, { steps: 4 });
await page.keyboard.press("Escape");
await page.mouse.up();
check("drag: Escape cancels without an op", (await canvasSent("edit")).length === editsAtCancel);
check("drag: Escape restores the original position", await page.evaluate(() =>
  document.querySelector('[data-rs-id="posBox"]')?.style.left === "30mm"
));

// ── T6f: positioned drag — live preview, snapping, one host op ──────────────
// Positioned blocks move through `setProps` frame edits: the drag previews
// live (no re-chunk), snaps (alignment first — posBox's left edge meets the
// sibling section edge — then the 5 mm grid on Y) and commits exactly one op,
// so a single undo steps back the whole gesture.
const dragStart = await page.evaluate(() => {
  const rect = document.querySelector('[data-rs-id="posBox"]').getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
});
const editsBefore = (await canvasSent("edit")).length;
await page.mouse.move(dragStart.x, dragStart.y);
await page.mouse.down();
await page.mouse.move(dragStart.x + 40, dragStart.y + 25, { steps: 6 });
check("drag: live preview moves the block without re-chunking", await page.evaluate(() =>
  document.querySelector('[data-rs-id="posBox"]')?.style.left.endsWith("px") === true
));
check("drag: alignment guide drawn while dragging", await page.evaluate(() =>
  document.querySelectorAll(".rs-guide--drag").length >= 1
));
await page.mouse.up();
const afterDrag = await canvasSent("edit");
check("drag: commit is exactly one op (one undo step)", afterDrag.length === editsBefore + 1, `${afterDrag.length - editsBefore} op(s)`);
const dragOp = afterDrag.at(-1)?.op;
check(
  "drag: setProps frame.x/frame.y snapped (20 / 48 mm)",
  dragOp?.op === "setProps" &&
    dragOp?.id === "posBox" &&
    Math.abs(dragOp?.values?.["frame.x"] - 20) < 0.02 &&
    Math.abs(dragOp?.values?.["frame.y"] - 48) < 0.02,
  JSON.stringify(dragOp?.values ?? null)
);
check("drag: guides cleared after the drop", await page.evaluate(() =>
  document.querySelectorAll(".rs-guide--drag").length === 0
));

// ── T6i: resize handles on a positioned block (WP26b) ──────────────────────
// Restore the fixture geometry: the drag above previewed a frame the test host
// never applied (the real host answers every setProps with a re-chunk).
await markStale("posBox");
await hostPost({ type: "ir", ir: positionedEdited });
await waitForRechunk("posBox", "Positioned title edited");
await hostPost({ type: "selectBlock", id: "posBox" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const handleInfo = await page.evaluate(() => {
  const handles = [...document.querySelectorAll('.rs-sheets [data-rs-id="posBox"] .rs-resize-handle')];
  const block = document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.getBoundingClientRect();
  return {
    count: handles.length,
    dirs: handles.map((h) => h.getAttribute("data-rs-resize")),
    visible: handles.every((h) => getComputedStyle(h).display !== "none"),
    size: handles.map((h) => {
      const rect = h.getBoundingClientRect();
      return [rect.width, rect.height];
    }),
    cursors: handles.map((h) => [h.getAttribute("data-rs-resize"), getComputedStyle(h).cursor]),
    inside:
      !!block &&
      handles.every((h) => {
        const rect = h.getBoundingClientRect();
        return (
          rect.left >= block.left - 0.5 &&
          rect.top >= block.top - 0.5 &&
          rect.right <= block.right + 0.5 &&
          rect.bottom <= block.bottom + 0.5
        );
      }),
  };
});
check("resize: selected positioned block shows 8 handles", handleInfo.count === 8, `${handleInfo.count} handle(s)`);
check(
  "resize: the 8 directions are present",
  ["nw", "n", "ne", "e", "se", "s", "sw", "w"].every((dir) => handleInfo.dirs.includes(dir)),
  handleInfo.dirs.join(",")
);
check(
  "resize: handles are visible and 8x8 px",
  handleInfo.visible && handleInfo.size.every(([w, h]) => w === 8 && h === 8),
  JSON.stringify(handleInfo.size[0] ?? null)
);
check("resize: handles live inside the block edges", handleInfo.inside);
const cursorOf = Object.fromEntries(handleInfo.cursors);
check(
  "resize: every direction carries its resize cursor",
  cursorOf.nw === "nwse-resize" &&
    cursorOf.n === "ns-resize" &&
    cursorOf.ne === "nesw-resize" &&
    cursorOf.e === "ew-resize" &&
    cursorOf.se === "nwse-resize" &&
    cursorOf.s === "ns-resize" &&
    cursorOf.sw === "nesw-resize" &&
    cursorOf.w === "ew-resize",
  JSON.stringify(cursorOf)
);

const handleCenter = (id, direction) =>
  page.evaluate(({ blockId, dir }) => {
    const rect = document
      .querySelector(`.rs-sheets [data-rs-id="${blockId}"] .rs-resize-${dir}`)
      ?.getBoundingClientRect();
    return rect ? { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 } : null;
  }, { blockId: id, dir: direction });

// Smart guides: the resize reuses the move targets. posBox's e edge sits at
// 180 mm; a 34 px drag lands at 188.99 mm — inside the 6 px tolerance of the
// 190 mm page-content/sibling edge — and snaps to 160 mm (no snapping would
// commit 158.99 mm, under the 160 mm clamp).
await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
const smartHandle = await handleCenter("posBox", "e");
check("resize: e handle rect available", !!smartHandle);
const editsBeforeSmart = (await canvasSent("edit")).length;
await page.mouse.move(smartHandle.x, smartHandle.y);
await page.mouse.down();
await page.mouse.move(smartHandle.x + 34, smartHandle.y, { steps: 4 });
check("resize: smart-guide line drawn while the edge snaps", await page.evaluate(() =>
  document.querySelectorAll(".rs-guide--drag").length >= 1
));
await page.mouse.up();
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeSmart
);
const smartOp = (await canvasSent("edit")).slice(editsBeforeSmart).map((m) => m.op)[0];
check(
  "resize: smart guides snap the moving edge (160 mm)",
  Math.abs(smartOp?.values?.["frame.width"] - 160) < 0.01,
  String(smartOp?.values?.["frame.width"])
);

// The host applies the op and re-chunks: the handles must be re-added (the
// chunk replaces the sheet DOM wholesale).
const resizedIr = structuredClone(positionedEdited);
Object.assign(resizedIr.document.children.find((node) => node.id === "posBox").frame, {
  width: smartOp.values["frame.width"],
});
await markStale("posBox");
await hostPost({ type: "ir", ir: resizedIr });
await waitForRechunk("posBox", "Positioned title edited");
check(
  "resize: handles are re-added after the host applies the IR and re-chunks",
  (await page.evaluate(
    () => document.querySelectorAll('.rs-sheets [data-rs-id="posBox"] .rs-resize-handle').length
  )) === 8
);

// Inline editing hides the grips; Escape rebuilds the block's children (no
// re-chunk), so the grips must come back without the host applying anything.
await dblclickBlock("posBox");
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.getAttribute("contenteditable") === "true",
  { timeout: 5000 }
);
check(
  "resize: handles are hidden while the block is being edited",
  await page.evaluate(() => {
    const handles = [...document.querySelectorAll('.rs-sheets [data-rs-id="posBox"] .rs-resize-handle')];
    return handles.length === 0 || handles.every((h) => getComputedStyle(h).display === "none");
  })
);
await page.keyboard.press("Escape");
await page.waitForFunction(
  () => document.querySelectorAll('.rs-sheets [data-rs-id="posBox"] .rs-resize-handle').length === 8,
  { timeout: 5000 }
);
check("resize: Escape from inline editing restores the 8 handles", true);

// Raw delta: both snapping modes off. posBox cannot show the full +10.58 mm
// (its 170 mm parent content box clamps at x 10 + width 160); the nested
// posNote (80 mm in a 100 mm parent) has the room, so the pointer delta lands
// unclamped there.
await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: false },
});
await hostPost({ type: "selectBlock", id: "posNote" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posNote"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const noteHandle = await handleCenter("posNote", "e");
check("resize: nested e handle rect available", !!noteHandle);
const editsBeforeRaw = (await canvasSent("edit")).length;
await markStale("posNote");
await page.mouse.move(noteHandle.x, noteHandle.y);
await page.mouse.down();
await page.mouse.move(noteHandle.x + 40, noteHandle.y, { steps: 6 });
const liveResize = await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="posNote"]');
  return { width: el?.style.width ?? "", stale: el?.hasAttribute("data-rs-stale") === true };
});
check(
  "resize: live preview grows the width in mm before pointerup",
  liveResize.width.endsWith("mm") && parseFloat(liveResize.width) > 80.5,
  liveResize.width
);
check("resize: the live preview does not re-chunk", liveResize.stale);
await page.mouse.up();
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeRaw
);
const rawOps = (await canvasSent("edit")).slice(editsBeforeRaw).map((m) => m.op);
check("resize: the release commits exactly one op", rawOps.length === 1, `${rawOps.length} op(s)`);
const rawOp = rawOps[0];
const rawValues = rawOp?.values ?? {};
check(
  "resize: one setProps with all four frame values",
  rawOp?.op === "setProps" &&
    rawOp?.id === "posNote" &&
    ["frame.x", "frame.y", "frame.width", "frame.height"].every(
      (key) => typeof rawValues[key] === "number"
    ),
  JSON.stringify(rawValues)
);
check(
  "resize: width grew by ~10.58 mm",
  Math.abs(rawValues["frame.width"] - (80 + 40 * (25.4 / 96))) < 0.1,
  String(rawValues["frame.width"])
);
check(
  "resize: x and y unchanged",
  Math.abs(rawValues["frame.x"]) < 0.001 && Math.abs(rawValues["frame.y"]) < 0.001,
  `${rawValues["frame.x"]} / ${rawValues["frame.y"]}`
);

// Apply the nested op (the real host answers with a re-chunk) so the grid test
// starts from IR/DOM-consistent geometry.
const noteIr = structuredClone(positionedEdited);
noteIr.document.children
  .find((node) => node.id === "posBody")
  .children.find((node) => node.id === "posNote").frame.width = rawValues["frame.width"];
await markStale("posNote");
await hostPost({ type: "ir", ir: noteIr });
await waitForRechunk("posNote", "Nested in the body section");

// Escape mid-resize: the preview is restored, no op reaches the host.
await hostPost({ type: "selectBlock", id: "posBox" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const escHandle = await handleCenter("posBox", "e");
const widthBeforeEsc = await page.evaluate(
  () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.style.width ?? ""
);
const editsBeforeResizeEsc = (await canvasSent("edit")).length;
await page.mouse.move(escHandle.x, escHandle.y);
await page.mouse.down();
await page.mouse.move(escHandle.x + 30, escHandle.y, { steps: 4 });
await page.keyboard.press("Escape");
await page.mouse.up();
check("resize: Escape posts no op", (await canvasSent("edit")).length === editsBeforeResizeEsc);
check(
  "resize: Escape restores the original width",
  (await page.evaluate(
    () => document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.style.width ?? ""
  )) === widthBeforeEsc,
  widthBeforeEsc
);

// Grid path: a ~2.9 mm drag of the nested posNote e edge (page edge 130.58 →
// 133.49 mm) snaps the page-global edge to the 5 mm step (135 mm → width
// 95 mm); the 100 mm parent leaves the clamp out of the way.
await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: true, showRulers: true, showSmartGuides: false },
});
await hostPost({ type: "selectBlock", id: "posNote" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posNote"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const gridHandle = await handleCenter("posNote", "e");
const editsBeforeGrid = (await canvasSent("edit")).length;
await page.mouse.move(gridHandle.x, gridHandle.y);
await page.mouse.down();
await page.mouse.move(gridHandle.x + 11, gridHandle.y, { steps: 4 });
await page.mouse.up();
const gridOp = (await canvasSent("edit")).slice(editsBeforeGrid).map((m) => m.op)[0];
const gridWidth = gridOp?.values?.["frame.width"];
check(
  "resize: grid snapping commits a 5 mm multiple (95 mm)",
  typeof gridWidth === "number" && Math.abs(gridWidth - 95) < 0.01 && Math.abs(gridWidth % 5) < 0.01,
  String(gridWidth)
);
check(
  "resize: grid snapping keeps x and y",
  Math.abs(gridOp?.values?.["frame.x"]) < 0.001 && Math.abs(gridOp?.values?.["frame.y"]) < 0.001,
  `${gridOp?.values?.["frame.x"]} / ${gridOp?.values?.["frame.y"]}`
);

// Parent content box clamp: posBody (x 20, width 100 in the 170 mm root) cannot
// grow past 150 mm, however far the pointer goes.
await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: false },
});
await hostPost({ type: "selectBlock", id: "posBody" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBody"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const bodyHandle = await handleCenter("posBody", "e");
const editsBeforeClamp = (await canvasSent("edit")).length;
await page.mouse.move(bodyHandle.x, bodyHandle.y);
await page.mouse.down();
await page.mouse.move(bodyHandle.x + 200, bodyHandle.y, { steps: 6 });
await page.mouse.up();
const clampOp = (await canvasSent("edit")).slice(editsBeforeClamp).map((m) => m.op)[0];
check(
  "resize: the parent content box clamps the frame (150 mm)",
  Math.abs(clampOp?.values?.["frame.width"] - 150) < 0.01,
  String(clampOp?.values?.["frame.width"])
);

// ── T6h: block context menu (positioned: z-order + duplicate/delete) ────────
await page.click('.rs-page [data-rs-id="posBody"]', { button: "right" });
await page.waitForFunction(() => document.querySelectorAll(".rs-menu-item").length >= 4, { timeout: 5000 });
const posMenu = await page.evaluate(() => [...document.querySelectorAll(".rs-menu-item")].map((b) => b.textContent));
check(
  "menu: positioned block offers z-order + edit actions",
  posMenu.join(",") === "Bring forward,Send backward,Duplicate,Delete",
  posMenu.join(",")
);
await page.evaluate(() =>
  [...document.querySelectorAll(".rs-menu-item")].find((el) => el.textContent === "Duplicate")?.click()
);
const dupOp = (await canvasSent("edit")).at(-1)?.op;
check("menu: duplicate posts the duplicate op", dupOp?.op === "duplicate" && dupOp?.id === "posBody");
check("menu: closes after the action", await page.evaluate(() =>
  document.querySelectorAll(".rs-menu").length === 0
));

// ── T6j: flow blocks never get resize handles (WP26b) ──────────────────────
await hostPost({
  type: "load",
  locale: "en",
  ir: sampleIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: true, showRulers: true, showSmartGuides: true },
});
await waitForSheets(1);
await page.click('.pagedjs_page [data-rs-id="docTitle"]');
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
check("resize: flow blocks have no handles", await page.evaluate(() =>
  document.querySelectorAll(".rs-resize-handle").length === 0
));

// ── T6k: flow drag — drop line, one move op, no live reflow (WP26c1) ────────
// A flow block drags to a gap: the fixed drop line marks the target edge while
// the sheet DOM stays untouched; the release posts exactly one move op and the
// host re-chunk applies the order (one gesture = one undo step).
const flowDragTitle = await blockRect("docTitle");
const flowDragCountry = await blockRect("customerCountry");
const flowDragSheets = await sheets();
const editsBeforeFlowDrag = (await canvasSent("edit")).length;
const flowDragStartX = flowDragTitle.x + flowDragTitle.width / 2;
const flowDragStartY = flowDragTitle.y + flowDragTitle.height / 2;
const flowDropX = flowDragCountry.x + flowDragCountry.width / 2;
const flowDropY = flowDragCountry.y + flowDragCountry.height * 0.75;
await page.mouse.move(flowDragStartX, flowDragStartY);
await page.mouse.down();
await page.mouse.move(flowDragStartX, flowDragStartY + 12, { steps: 3 }); // 3 px threshold
await page.mouse.move(flowDropX, flowDropY, { steps: 5 });
await page.waitForFunction(() => !!document.querySelector(".rs-drop-line"), { timeout: 5000 });
check("flow drag: drop line appears over the target gap", true);
const flowLine = await page.evaluate(() => {
  const rect = document.querySelector(".rs-drop-line")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check(
  "flow drag: the line sits on the hovered block's bottom edge",
  !!flowLine &&
    Math.abs(flowLine.y + flowLine.height / 2 - (flowDragCountry.y + flowDragCountry.height)) <= 2,
  JSON.stringify(flowLine)
);
check(
  "flow drag: the line spans the block width",
  !!flowLine && Math.abs(flowLine.width - flowDragCountry.width) <= 1,
  JSON.stringify(flowLine)
);
const flowTitleDuring = await blockRect("docTitle");
check(
  "flow drag: no live block movement before the drop",
  !!flowTitleDuring &&
    Math.abs(flowTitleDuring.x - flowDragTitle.x) < 0.5 &&
    Math.abs(flowTitleDuring.y - flowDragTitle.y) < 0.5 &&
    Math.abs(flowTitleDuring.width - flowDragTitle.width) < 0.5 &&
    Math.abs(flowTitleDuring.height - flowDragTitle.height) < 0.5,
  JSON.stringify(flowTitleDuring)
);
check(
  "flow drag: no re-chunk during the drag",
  (await sheets()) === flowDragSheets,
  `${await sheets()} vs ${flowDragSheets}`
);
check(
  "flow drag: the insertion bar stays hidden during the drag",
  await page.evaluate(() => !document.querySelector(".rs-insert-plus"))
);
// Only the line follows the pointer: hovering the repeat middle moves it to the
// last child's bottom edge, then back to the sibling gap.
const flowItems = await blockRect("itemsBlock");
await page.mouse.move(flowItems.x + flowItems.width / 2, flowItems.y + flowItems.height / 2, { steps: 4 });
const flowLineInside = await page.evaluate(() => {
  const rect = document.querySelector(".rs-drop-line")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check(
  "flow drag: only the line moves between targets",
  !!flowLine && !!flowLineInside && Math.abs(flowLineInside.y - flowLine.y) > 2,
  `${flowLine?.y} → ${flowLineInside?.y}`
);
await page.mouse.move(flowDropX, flowDropY, { steps: 4 });
await page.mouse.up();
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeFlowDrag
);
const flowDragOps = (await canvasSent("edit")).slice(editsBeforeFlowDrag).map((m) => m.op);
check("flow drag: the drop commits exactly one op", flowDragOps.length === 1, `${flowDragOps.length} op(s)`);
const flowDragOp = flowDragOps[0];
check(
  "flow drag: the move targets the gap below customerCountry (root, index 3)",
  flowDragOp?.op === "move" &&
    flowDragOp?.id === "docTitle" &&
    flowDragOp?.parentId === null &&
    flowDragOp?.index === 3,
  JSON.stringify(flowDragOp ?? null)
);
check(
  "flow drag: the drop line is removed after the drop",
  await page.evaluate(() => !document.querySelector(".rs-drop-line"))
);

// The host applies the op (pre-removal gap index 3 → the title lands after
// customerCountry) and re-chunks: the sheet order follows.
const movedFlowIr = structuredClone(sampleIr);
const movedFlowTitle = movedFlowIr.document.children.splice(0, 1)[0];
movedFlowIr.document.children.splice(2, 0, movedFlowTitle);
await markStale("docTitle");
await hostPost({ type: "ir", ir: movedFlowIr });
await waitForRechunk("docTitle", "Invoice");
const flowRootOrder = await page.evaluate(() =>
  [...document.querySelectorAll('.rs-sheets [data-rs-parent="root"]')]
    .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)
    .map((el) => el.getAttribute("data-rs-id"))
);
check(
  "flow drag: host re-chunk shows the new order",
  flowRootOrder.join(",") === "customerName,customerCountry,docTitle,itemsBlock",
  flowRootOrder.join(",")
);
// Restore the fixture for the cancel/no-op/container paths.
await markStale("docTitle");
await hostPost({ type: "ir", ir: sampleIr });
await waitForRechunk("docTitle", "Invoice");

// ── T6l: flow drag — Escape cancels with no op ──────────────────────────────
const flowEscTitle = await blockRect("docTitle");
const flowEscCountry = await blockRect("customerCountry");
const editsBeforeFlowEsc = (await canvasSent("edit")).length;
await page.mouse.move(flowEscTitle.x + flowEscTitle.width / 2, flowEscTitle.y + flowEscTitle.height / 2);
await page.mouse.down();
await page.mouse.move(
  flowEscCountry.x + flowEscCountry.width / 2,
  flowEscCountry.y + flowEscCountry.height * 0.75,
  { steps: 5 }
);
await page.waitForFunction(() => !!document.querySelector(".rs-drop-line"), { timeout: 5000 });
await page.keyboard.press("Escape");
check(
  "flow drag: Escape hides the drop line",
  await page.evaluate(() => !document.querySelector(".rs-drop-line"))
);
await page.mouse.up();
check(
  "flow drag: Escape posts no op",
  (await canvasSent("edit")).length === editsBeforeFlowEsc
);

// ── T6m: flow drag — dropping into the origin slot is a no-op ───────────────
// The gap before customerName resolves to docTitle's own slot after the host
// removes it: no line while hovering and no op on release.
const flowNoopTitle = await blockRect("docTitle");
const flowNoopName = await blockRect("customerName");
const editsBeforeFlowNoop = (await canvasSent("edit")).length;
await page.mouse.move(flowNoopTitle.x + flowNoopTitle.width / 2, flowNoopTitle.y + flowNoopTitle.height / 2);
await page.mouse.down();
await page.mouse.move(
  flowNoopName.x + flowNoopName.width / 2,
  flowNoopName.y + flowNoopName.height * 0.25,
  { steps: 5 }
);
check(
  "flow drag: dropping into the block's own slot shows no line",
  await page.evaluate(() => !document.querySelector(".rs-drop-line"))
);
await page.mouse.up();
check(
  "flow drag: the no-op release posts nothing",
  (await canvasSent("edit")).length === editsBeforeFlowNoop
);

// ── T6n: flow drag — container middle inserts inside at the end ─────────────
// The repeat's middle 50% targets the container itself (parentId = itemsBlock,
// index null); the line sits on the last child's bottom edge.
const flowBoxTitle = await blockRect("docTitle");
const flowBoxItems = await blockRect("itemsBlock");
const flowBoxQty = await blockRect("itemQty");
const editsBeforeFlowContainer = (await canvasSent("edit")).length;
await page.mouse.move(flowBoxTitle.x + flowBoxTitle.width / 2, flowBoxTitle.y + flowBoxTitle.height / 2);
await page.mouse.down();
await page.mouse.move(
  flowBoxItems.x + flowBoxItems.width / 2,
  flowBoxItems.y + flowBoxItems.height / 2,
  { steps: 6 }
);
await page.waitForFunction(() => !!document.querySelector(".rs-drop-line"), { timeout: 5000 });
check("flow drag: the container middle shows the inside drop line", true);
const flowContainerLine = await page.evaluate(() => {
  const rect = document.querySelector(".rs-drop-line")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check(
  "flow drag: the inside line sits on the last child's bottom edge",
  !!flowContainerLine &&
    Math.abs(flowContainerLine.y + flowContainerLine.height / 2 - (flowBoxQty.y + flowBoxQty.height)) <= 2,
  JSON.stringify(flowContainerLine)
);
await page.mouse.up();
const flowContainerOps = (await canvasSent("edit")).slice(editsBeforeFlowContainer).map((m) => m.op);
check(
  "flow drag: the container drop is exactly one move op",
  flowContainerOps.length === 1,
  `${flowContainerOps.length} op(s)`
);
check(
  "flow drag: the container drop targets inside-at-end",
  flowContainerOps[0]?.op === "move" &&
    flowContainerOps[0]?.id === "docTitle" &&
    flowContainerOps[0]?.parentId === "itemsBlock" &&
    flowContainerOps[0]?.index === null,
  JSON.stringify(flowContainerOps[0] ?? null)
);

// ── T7: Ctrl+S reaches the host ──────────────────────────────────────────────
await page.click(".rs-canvas");
await page.keyboard.down("Control");
await page.keyboard.press("s");
await page.keyboard.up("Control");
await page.waitForFunction(() => window.__canvasToHost.some((m) => m.type === "save"), { timeout: 5000 });
check("save: Ctrl+S posts save to the host", true);

// ── T8: Ctrl+Z reaches the host ──────────────────────────────────────────────
await page.keyboard.down("Control");
await page.keyboard.press("z");
await page.keyboard.up("Control");
await page.waitForFunction(() => window.__canvasToHost.some((m) => m.type === "history" && m.dir === "undo"), { timeout: 5000 });
check("undo: Ctrl+Z posts history undo to the host", true);

// ── T9: data view ────────────────────────────────────────────────────────────
const dataIr = structuredClone(sampleIr);
await hostPost({ type: "mode", mode: "data", sample: { customer: { name: "Acme S.p.A.", country: "IT" }, items: [{ sku: "SKU-1", qty: 3 }] } });
await hostPost({ type: "ir", ir: dataIr });
await page.waitForFunction(() => [...document.querySelectorAll(".pagedjs_page")].some((p) => p.textContent.includes("Acme S.p.A.")), { timeout: 10000 });
check("data view: evaluated values on real sheets", true);
check("data view: repeat iterated", (await sheetText()).includes("SKU-1"));

// WP27a: an edited sample-data.json reloads the data view without reloading
// the IR (the host watcher posts a fresh `mode` message).
await hostPost({
  type: "mode",
  mode: "data",
  sample: { customer: { name: "Globex S.r.l.", country: "IT" }, items: [{ sku: "SKU-9", qty: 7 }] },
});
await page.waitForFunction(
  () => [...document.querySelectorAll(".pagedjs_page")].some((p) => p.textContent.includes("Globex S.r.l.")),
  { timeout: 10000 }
);
check("data view: sample-data reload re-renders", true);
check("data view: the previous sample value is gone", !(await sheetText()).includes("Acme S.p.A."));
check("data view: reloaded repeat rows render", (await sheetText()).includes("SKU-9"));

// ── T9b: block context menu (flow: reorder + break/keep toggles) ────────────
await page.click('.pagedjs_page [data-rs-id="docTitle"]', { button: "right" });
await page.waitForFunction(() => document.querySelectorAll(".rs-menu-item").length >= 4, { timeout: 5000 });
const flowMenu = await page.evaluate(() => [...document.querySelectorAll(".rs-menu-item")].map((b) => b.textContent));
check(
  "menu: flow block offers reorder + break/keep toggles",
  flowMenu.includes("Move up") && flowMenu.includes("Move down") && flowMenu.join(",").includes("Break before"),
  flowMenu.join(",")
);
await page.keyboard.press("Escape");
await page.waitForFunction(() => document.querySelectorAll(".rs-menu").length === 0, { timeout: 5000 });
check("menu: Escape closes it without deselect side effects", true);

// ── T9c: rich runs stay out of inline editing (WP26a) ──────────────────────
// The Props panel remains the path for runs: a double-click on a run span must
// not turn the block into an editor, must post no op and must keep the runs.
const richIr = structuredClone(sampleIr);
richIr.document.children = [
  {
    id: "richTitle",
    kind: "text",
    runs: [
      { text: "Rich " },
      { text: "bold", style: { bold: true } },
      { text: "\n" },
      { text: "second line" },
    ],
  },
];
await hostPost({ type: "ir", ir: richIr });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="richTitle"] span') !== null,
  { timeout: 10000 }
);
const editsBeforeRich = (await canvasSent("edit")).length;
await page.click('.rs-sheets [data-rs-id="richTitle"] span', { count: 2 });
await new Promise((resolve) => setTimeout(resolve, 300));
check("inline text: rich-run spans do not enter editing", await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="richTitle"]');
  return el?.getAttribute("contenteditable") !== "true" && !el?.classList.contains("rs-editing");
}));
check(
  "inline text: rich-run dblclick posts no op",
  (await canvasSent("edit")).length === editsBeforeRich
);
check("inline text: rich runs stay intact", await page.evaluate(() => {
  const span = document.querySelector('.rs-sheets [data-rs-id="richTitle"] span');
  return span?.textContent === "bold" && span?.style.fontWeight === "700";
}));

// ── PR2: paragraphs and inline field runs in the designer ──────────────────
// A paragraph run renders a block wrapper carrying line spacing and indents;
// the data view resolves an inline field run with the same field rules the
// runtime applies (design mode shows the binding intent).
const richParaIr = structuredClone(sampleIr);
richParaIr.document.children = [
  {
    id: "richPara",
    kind: "text",
    runs: [
      {
        text: "Total: ",
        paragraph: {
          lineSpacing: { multiple: 1.5 },
          indent: { left: 4, firstLine: -2 },
        },
      },
      { fieldPath: "customer.name" },
      { text: "\n" },
      { text: "plain" },
    ],
  },
];
await hostPost({ type: "ir", ir: richParaIr });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="richPara"] .rs-paragraph') !== null,
  { timeout: 10000 }
);
const richParaDetail = await page.evaluate(() => {
  const para = document.querySelector('.rs-sheets [data-rs-id="richPara"] .rs-paragraph');
  return para
    ? {
        text: para.textContent,
        display: para.style.display,
        lineHeight: para.style.lineHeight,
        marginLeft: para.style.marginLeft,
        textIndent: para.style.textIndent,
      }
    : null;
});
check(
  "PR2: paragraph wrapper renders in the designer",
  richParaDetail !== null &&
    richParaDetail.text.includes("Total: ") &&
    richParaDetail.text.includes("Globex S.r.l.") &&
    !richParaDetail.text.includes("{{") &&
    richParaDetail.display === "block" &&
    richParaDetail.lineHeight === "1.5" &&
    richParaDetail.marginLeft === "4mm" &&
    richParaDetail.textIndent === "-2mm",
  JSON.stringify(richParaDetail)
);

// ── T11: zoom, fit-width, pan and the mm↔px audit (WP26c2, U4) ─────────────
// The sheets carry `transform: scale(z)`; every measured client px is divided
// by z before it meets unscaled `toPx`/`UNIT_PX` geometry, so a gesture of the
// same VISUAL length commits the same mm at any zoom. Zoom is presentation
// only: no zoom interaction posts an op.
const zoomLabel = () =>
  page.evaluate(() => document.querySelector(".rs-zoom-label")?.textContent?.trim() ?? null);
const zoomWrapRect = () =>
  page.evaluate(() => {
    const rect = document.querySelector(".rs-zoom")?.getBoundingClientRect();
    return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
  });
const sheetsBox = () =>
  page.evaluate(() => {
    const el = document.querySelector(".rs-sheets");
    const rect = el?.getBoundingClientRect();
    return rect && el
      ? {
          x: rect.x,
          y: rect.y,
          width: rect.width,
          height: rect.height,
          layoutWidth: el.offsetWidth,
          layoutHeight: el.offsetHeight,
        }
      : null;
  });
const waitForZoomLabel = (label) =>
  page.waitForFunction(
    (want) => document.querySelector(".rs-zoom-label")?.textContent?.trim() === want,
    { timeout: 5000 },
    label
  );
const clickZoom = (aria) => page.click(`.rs-zoom-chip [aria-label="${aria}"]`);

await hostPost({
  type: "load",
  locale: "en",
  ir: positionedIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: false },
});
await page.waitForFunction(
  () => document.querySelectorAll(".rs-page").length >= 1 && !!document.querySelector(".rs-zoom-chip"),
  { timeout: 10000 }
);
check(
  "zoom: the canvas opens at 100% on a wide viewport (no auto-fit)",
  (await zoomLabel()) === "100%",
  String(await zoomLabel())
);
const zoomBase = await sheetsBox();
const wrap100 = await zoomWrapRect();
check(
  "zoom: the wrapper reserves the ruler strip around the sheet",
  !!zoomBase && !!wrap100 && Math.abs(wrap100.width - (zoomBase.layoutWidth + 40)) <= 2,
  `${wrap100?.width} vs ${zoomBase?.layoutWidth}`
);
const editsBeforeZoomUi = (await canvasSent("edit")).length;
await clickZoom("Zoom in");
await waitForZoomLabel("110%");
check("zoom: the + button steps to 110%", true);
const wrap110 = await zoomWrapRect();
check(
  "zoom: the wrapper width scales with the zoom",
  !!wrap100 && !!wrap110 && Math.abs(wrap110.width - wrap100.width * 1.1) <= 2,
  `${wrap110?.width} vs ${wrap100?.width}`
);
await clickZoom("Zoom out");
await waitForZoomLabel("100%");
check("zoom: the − button returns to 100%", true);
check("zoom: the chip never posts an op", (await canvasSent("edit")).length === editsBeforeZoomUi);

// ── T11a: the mm↔px audit at zoom 0.5 ──────────────────────────────────────
for (let step = 0; step < 5; step++) {
  await clickZoom("Zoom out");
}
await waitForZoomLabel("50%");
const sheetsAt50 = await sheetsBox();
check(
  "zoom 0.5: the transform halves the sheet without touching the layout",
  !!sheetsAt50 &&
    !!zoomBase &&
    Math.abs(sheetsAt50.width - zoomBase.layoutWidth * 0.5) <= 1 &&
    sheetsAt50.layoutWidth === zoomBase.layoutWidth,
  `${sheetsAt50?.width} / layout ${sheetsAt50?.layoutWidth}`
);

const AUDIT_MM = 40 / ((96 / 25.4) * 0.5); // 21.1656 mm: a 40 px screen move at 0.5
await hostPost({ type: "selectBlock", id: "posNote" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posNote"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const noteRect = await blockRect("posNote");
const noteLeftBefore = await page.evaluate(() =>
  parseFloat(getComputedStyle(document.querySelector('.rs-sheets [data-rs-id="posNote"]')).left)
);
await markStale("posNote"); // the marker must survive the whole drag (no re-chunk)
const editsBeforeAuditDrag = (await canvasSent("edit")).length;
// Press at 25% of the width: the insertion-bar `+` sits at the block's bottom
// centre, which overlaps the centre of a 6 mm-tall block at 0.5 zoom (its
// pointerdown stops propagation, so the centre press would never start the
// drag). The drag handler accepts any press inside the block.
const notePressX = noteRect.x + noteRect.width * 0.25;
const notePressY = noteRect.y + noteRect.height / 2;
await page.mouse.move(notePressX, notePressY);
await page.mouse.down();
await page.mouse.move(notePressX + 40, notePressY, { steps: 6 });
const noteLive = await page.evaluate(() => {
  const el = document.querySelector('.rs-sheets [data-rs-id="posNote"]');
  return { left: parseFloat(el.style.left), stale: el.hasAttribute("data-rs-stale") };
});
check(
  "zoom audit: the drag preview stays in unscaled px (80 px for a 40 px screen move)",
  Math.abs(noteLive.left - (noteLeftBefore + 80)) <= 2,
  `${noteLive.left} vs ${noteLeftBefore}`
);
check("zoom audit: the drag preview does not re-chunk", noteLive.stale);
await page.mouse.up();
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeAuditDrag
);
const auditDragOp = (await canvasSent("edit")).at(-1)?.op;
check(
  "zoom audit: a +40 px drag at 0.5 commits 21.17 mm (not 10.58)",
  auditDragOp?.op === "setProps" &&
    auditDragOp?.id === "posNote" &&
    Math.abs((auditDragOp?.values?.["frame.x"] ?? 0) - AUDIT_MM) <= 0.2,
  JSON.stringify(auditDragOp?.values ?? null)
);
check(
  "zoom audit: the drag commits only the moved axis",
  !!auditDragOp?.values && !("frame.y" in auditDragOp.values),
  JSON.stringify(auditDragOp?.values ?? null)
);

// Reset the fixture geometry (the test host never applies the op above).
await markStale("posNote");
await hostPost({ type: "ir", ir: positionedIr });
await waitForRechunk("posNote", "Nested in the body section");

// Resize audit: posBody (100 mm in a 170 mm root) has room for +21.17 mm.
await hostPost({ type: "selectBlock", id: "posBody" });
await page.waitForFunction(
  () => document.querySelector('.rs-sheets [data-rs-id="posBody"]')?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const auditBodyHandle = await handleCenter("posBody", "e");
check("zoom audit: the e handle is present at 0.5", !!auditBodyHandle);
const editsBeforeAuditResize = (await canvasSent("edit")).length;
await page.mouse.move(auditBodyHandle.x, auditBodyHandle.y);
await page.mouse.down();
await page.mouse.move(auditBodyHandle.x + 40, auditBodyHandle.y, { steps: 6 });
const bodyLive = await page.evaluate(
  () => document.querySelector('.rs-sheets [data-rs-id="posBody"]')?.style.width ?? ""
);
check(
  "zoom audit: the resize preview stays in unscaled mm",
  bodyLive.endsWith("mm") && Math.abs(parseFloat(bodyLive) - (100 + AUDIT_MM)) <= 1,
  bodyLive
);
await page.mouse.up();
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeAuditResize
);
const auditResizeOp = (await canvasSent("edit")).at(-1)?.op;
check(
  "zoom audit: a +40 px e-resize at 0.5 grows the width by 21.17 mm",
  auditResizeOp?.op === "setProps" &&
    auditResizeOp?.id === "posBody" &&
    Math.abs((auditResizeOp?.values?.["frame.width"] ?? 0) - (100 + AUDIT_MM)) <= 0.2,
  JSON.stringify(auditResizeOp?.values ?? null)
);

// ── T11b: the precision layer at zoom 0.5 ──────────────────────────────────
const bodyResizedIr = structuredClone(positionedIr);
bodyResizedIr.document.children.find((node) => node.id === "posBody").frame.width =
  auditResizeOp?.values?.["frame.width"] ?? 100;
await markStale("posBody");
await hostPost({ type: "ir", ir: bodyResizedIr });
await waitForRechunk("posBody", "Nested in the body section");

const precisionAt50 = await page.evaluate(() => {
  const sheet = document.querySelector(".rs-page")?.getBoundingClientRect();
  const ruler = document.querySelector(".rs-ruler--x")?.getBoundingClientRect();
  const chip = document.querySelector(".rs-ruler--x .rs-ruler-size")?.textContent ?? null;
  return sheet && ruler
    ? {
        dx: ruler.left - sheet.left,
        dy: ruler.bottom - sheet.top,
        dw: ruler.width - sheet.width,
        chip,
      }
    : null;
});
check(
  "zoom 0.5: the ruler strip still frames the scaled sheet",
  !!precisionAt50 &&
    Math.abs(precisionAt50.dx) <= 2 &&
    Math.abs(precisionAt50.dy) <= 2 &&
    Math.abs(precisionAt50.dw) <= 2,
  JSON.stringify(precisionAt50)
);
check(
  "zoom 0.5: the page-size chip still shows the page format",
  precisionAt50?.chip === "210.0 × 297.0 mm",
  String(precisionAt50?.chip)
);

const zoomSheetCenter = await page.evaluate(() => {
  const rect = document.querySelector(".rs-page").getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
});
await page.mouse.move(zoomSheetCenter.x, zoomSheetCenter.y);
await page.waitForFunction(
  () => {
    const chip = document.querySelector(".rs-cursor-chip");
    return !!chip && chip.style.display !== "none" && /\d+\.\d, \d+\.\d mm/.test(chip.textContent ?? "");
  },
  { timeout: 5000 }
);
const cursorAt50 = await page.evaluate(
  () => document.querySelector(".rs-cursor-chip")?.textContent ?? ""
);
const [cursorX, cursorY] = cursorAt50.replace(" mm", "").split(",").map((value) => parseFloat(value));
check(
  "zoom 0.5: the cursor readout is in unscaled page mm (page centre ≈ 105 / 148.5)",
  Math.abs(cursorX - 105) <= 1.5 && Math.abs(cursorY - 148.5) <= 1.5,
  cursorAt50
);

await hostPost({
  type: "precision",
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
await hostPost({ type: "selectBlock", id: "posBox" });
await page.waitForFunction(
  () => document.querySelectorAll(".rs-precision-layer .rs-guide--v").length >= 1,
  { timeout: 5000 }
);
// A reveal may scroll a sheet internally; the layer re-places its guides on
// the scroll event. Let the reveal settle before measuring the alignment.
await new Promise((resolve) => setTimeout(resolve, 300));
const guideAt50 = await page.evaluate(() => {
  const block = document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.getBoundingClientRect();
  const vertical = document.querySelector(".rs-precision-layer .rs-guide--v")?.getBoundingClientRect();
  const horizontal = document.querySelector(".rs-precision-layer .rs-guide--h")?.getBoundingClientRect();
  return block && vertical && horizontal
    ? { dx: vertical.left - block.left, dy: horizontal.top - block.top }
    : null;
});
check(
  "zoom 0.5: the smart guide aligns with the block edge",
  !!guideAt50 && Math.abs(guideAt50.dx) <= 2 && Math.abs(guideAt50.dy) <= 2,
  JSON.stringify(guideAt50)
);

// Insertion bar: viewport-fixed, so its line must sit on the scaled block edge.
await new Promise((resolve) => setTimeout(resolve, 300));
const posBoxAt50 = await blockRect("posBox");
await page.mouse.move(posBoxAt50.x + posBoxAt50.width / 2, posBoxAt50.y + posBoxAt50.height - 2);
await page.waitForFunction(() => !!document.querySelector(".rs-insert-bar"), { timeout: 5000 });
const insertAt50 = await page.evaluate(() => {
  const block = document.querySelector('.rs-sheets [data-rs-id="posBox"]')?.getBoundingClientRect();
  const bar = document.querySelector(".rs-insert-bar")?.getBoundingClientRect();
  return block && bar
    ? { dx: bar.left - block.left, dy: bar.top - block.bottom, dw: bar.width - block.width }
    : null;
});
check(
  "zoom 0.5: the insertion line sits on the block's bottom edge",
  !!insertAt50 &&
    Math.abs(insertAt50.dx) <= 2 &&
    Math.abs(insertAt50.dy) <= 2 &&
    Math.abs(insertAt50.dw) <= 2,
  JSON.stringify(insertAt50)
);

// ── T11c: Ctrl+0 fits the width ────────────────────────────────────────────
await page.keyboard.down("Control");
await page.keyboard.press("0");
await page.keyboard.up("Control");
await page.waitForFunction(
  () => {
    const sheets = document.querySelector(".rs-sheets")?.getBoundingClientRect();
    const label = parseFloat(document.querySelector(".rs-zoom-label")?.textContent ?? "0");
    return !!sheets && label > 0 && Math.abs(sheets.width - (window.innerWidth - 48)) <= 2;
  },
  { timeout: 5000 }
);
const fitAt1000 = await page.evaluate(() => ({
  label: document.querySelector(".rs-zoom-label")?.textContent?.trim() ?? "",
  sheetWidth: document.querySelector(".rs-sheets")?.getBoundingClientRect().width ?? 0,
  inner: window.innerWidth,
}));
check(
  "zoom: Ctrl+0 fits the sheet into the viewport width",
  Math.abs(fitAt1000.sheetWidth - (fitAt1000.inner - 48)) <= 2,
  `${fitAt1000.sheetWidth} vs ${fitAt1000.inner - 48} (${fitAt1000.label})`
);

// ── T11d: pan (middle button / Space + left) ───────────────────────────────
await hostPost({
  type: "load",
  locale: "en",
  ir: longIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
await waitForSheets(2);
await page.evaluate(() => window.scrollTo(0, 0));
const editsBeforePan = (await canvasSent("edit")).length;

// Ctrl+wheel zooms around the pointer: the page point under the cursor stays
// under it (scroll adjustment + recentering). The long document has vertical
// scroll room, so the anchor is not clamped by the viewport.
const wheelAt = { x: 520, y: 420 };
const wheelBefore = await page.evaluate(({ x, y }) => {
  const sheets = document.querySelector(".rs-sheets").getBoundingClientRect();
  const z = parseFloat(document.querySelector(".rs-zoom-label").textContent.trim()) / 100;
  return { contentX: (x - sheets.left) / z, contentY: (y - sheets.top) / z, zoom: z };
}, wheelAt);
await page.evaluate(({ x, y }) => {
  document.querySelector(".rs-canvas").dispatchEvent(
    new WheelEvent("wheel", {
      deltaY: -100,
      ctrlKey: true,
      clientX: x,
      clientY: y,
      bubbles: true,
      cancelable: true,
    })
  );
}, wheelAt);
await page.waitForFunction(
  (before) =>
    parseFloat(document.querySelector(".rs-zoom-label")?.textContent ?? "0") > before + 1,
  { timeout: 5000 },
  wheelBefore.zoom * 100
);
const wheelDrift = await page.evaluate(({ x, y, contentX, contentY }) => {
  const sheets = document.querySelector(".rs-sheets").getBoundingClientRect();
  const z = parseFloat(document.querySelector(".rs-zoom-label").textContent.trim()) / 100;
  return { dx: sheets.left + contentX * z - x, dy: sheets.top + contentY * z - y };
}, { ...wheelAt, ...wheelBefore });
check("zoom: Ctrl+wheel steps the zoom in", true);
check(
  "zoom: Ctrl+wheel keeps the content point under the pointer",
  Math.abs(wheelDrift.dx) <= 3 && Math.abs(wheelDrift.dy) <= 3,
  JSON.stringify(wheelDrift)
);
await page.evaluate(({ x, y }) => {
  document.querySelector(".rs-canvas").dispatchEvent(
    new WheelEvent("wheel", {
      deltaY: 100,
      ctrlKey: true,
      clientX: x,
      clientY: y,
      bubbles: true,
      cancelable: true,
    })
  );
}, wheelAt);
await page.waitForFunction(
  (before) =>
    Math.abs(parseFloat(document.querySelector(".rs-zoom-label")?.textContent ?? "0") - before) <= 1,
  { timeout: 5000 },
  wheelBefore.zoom * 100
);
check("zoom: Ctrl+wheel steps the zoom out again", true);
check("zoom: Ctrl+wheel never posts an op", (await canvasSent("edit")).length === editsBeforePan);

await page.evaluate(() => window.scrollTo(0, 0));
const scrollStart = await page.evaluate(() => window.scrollY);
await page.mouse.move(500, 300);
await page.mouse.down({ button: "middle" });
await page.mouse.move(500, 420, { steps: 5 });
await page.mouse.up({ button: "middle" });
const scrollMiddle = await page.evaluate(() => window.scrollY);
check(
  "pan: middle-button drag scrolls the window",
  scrollMiddle > scrollStart + 60,
  `${scrollStart} → ${scrollMiddle}`
);
check("pan: the middle-button pan posts no op", (await canvasSent("edit")).length === editsBeforePan);
check(
  "pan: no block drag started",
  await page.evaluate(() => !document.body.classList.contains("rs-dragging"))
);

await page.evaluate(() => {
  const active = document.activeElement;
  if (active && typeof active.blur === "function") {
    active.blur();
  }
});
await page.keyboard.down("Space");
await page.mouse.move(500, 300);
await page.mouse.down();
await page.mouse.move(500, 420, { steps: 5 });
await page.mouse.up();
await page.keyboard.up("Space");
const scrollSpace = await page.evaluate(() => window.scrollY);
check(
  "pan: Space + left drag also scrolls the window",
  scrollSpace > scrollMiddle + 60,
  `${scrollMiddle} → ${scrollSpace}`
);
check("pan: Space + left posts no op", (await canvasSent("edit")).length === editsBeforePan);
check(
  "pan: Space + left never starts a block drag",
  await page.evaluate(() => !document.body.classList.contains("rs-dragging"))
);

// ── T14: Fields panel + model drag-to-bind (D019 / DM3) ─────────────────────
// The panel opens for a document with a model, lists the scoped tree, drags
// leaves/arrays onto the page and rebinds existing fields. Every gesture is
// one intent: the canvas posts `insertModelAt` (the host plans the repeat
// chain and commits one edit) or a plain `setProps` rebind.
const modelIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "Model E2E" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [
    {
      id: "orders",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "data",
          kind: "object",
          children: [
            {
              name: "customer",
              kind: "object",
              children: [{ name: "name", kind: "string", label: "Customer name" }],
            },
            {
              name: "lines",
              kind: "array",
              label: "Order lines",
              item: {
                name: "row",
                kind: "object",
                children: [
                  { name: "sku", kind: "string" },
                  { name: "qty", kind: "number" },
                ],
              },
            },
          ],
        },
      },
    },
  ],
  fields: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "modelTitle", kind: "text", text: "Orders" },
      { id: "existingField", kind: "field" },
    ],
  },
  totals: [],
  losses: [],
  decisions: [],
};

// The fixture loaded before T14 is model-less: the panel must stay closed.
check(
  "fields: a model-less document starts with the panel closed",
  await page.evaluate(() => !document.querySelector(".rs-fields"))
);

await hostPost({
  type: "load",
  locale: "en",
  ir: modelIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
await waitForSheets(1);
await page.waitForFunction(
  () => !!document.querySelector('.rs-sheets [data-rs-id="modelTitle"]'),
  { timeout: 10000 }
);
// The panel never auto-opens when a model arrives: it starts closed and opens
// only on the user toggle.
check(
  "fields: a model document keeps the panel closed until toggled",
  await page.evaluate(
    () =>
      !document.querySelector(".rs-fields") &&
      document.querySelector(".rs-fields-toggle")?.getAttribute("aria-expanded") === "false"
  )
);
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !!document.querySelector(".rs-fields"), { timeout: 10000 });
check("fields: the toggle opens the panel for a model document", true);
check(
  "fields: the toggle reports the open state",
  await page.evaluate(() =>
    document.querySelector(".rs-fields-toggle")?.getAttribute("aria-expanded") === "true"
  )
);
check(
  "fields: the tree carries the model nodes",
  await page.evaluate(() => {
    const tree = document.querySelector('.rs-fields [role="tree"]');
    return (
      tree?.getAttribute("aria-label") === "Data model fields" &&
      !!tree.querySelector('[data-rs-model-path="data.customer.name"]') &&
      !!tree.querySelector('[data-rs-model-path="data.lines"]')
    );
  })
);
check(
  "fields: array rows are marked as collections",
  await page.evaluate(
    () =>
      document
        .querySelector('[data-rs-model-path="data.lines"]')
        ?.getAttribute("data-rs-model-kind") === "array"
  )
);

// Search filters the visible rows.
await page.type(".rs-fields-search", "customer");
await page.waitForFunction(
  () =>
    !!document.querySelector('[data-rs-model-path="data.customer.name"]') &&
    !document.querySelector('[data-rs-model-path="data.lines"]'),
  { timeout: 5000 }
);
check("fields: the search filters the tree", true);
await page.evaluate(() => {
  const input = document.querySelector(".rs-fields-search");
  const setter = Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    "value"
  ).set;
  setter.call(input, "");
  input.dispatchEvent(new Event("input", { bubbles: true }));
});
await page.waitForFunction(
  () => !!document.querySelector('[data-rs-model-path="data.lines"]'),
  { timeout: 5000 }
);

// Typing in the panel never triggers a canvas shortcut (no selection move, no
// Delete, no pan).
await page.click('.rs-sheets [data-rs-id="modelTitle"]');
await page.waitForFunction(
  () =>
    document
      .querySelector('.rs-sheets [data-rs-id="modelTitle"]')
      ?.classList.contains("rs-selected") === true,
  { timeout: 5000 }
);
const editsBeforePanelTyping = (await canvasSent("edit")).length;
await page.focus(".rs-fields-search");
await page.keyboard.press("ArrowDown");
await page.keyboard.press("Delete");
await new Promise((resolve) => setTimeout(resolve, 120));
check(
  "fields: the panel keyboard never moves the selection or deletes a block",
  (await canvasSent("edit")).length === editsBeforePanelTyping &&
    (await page.evaluate(
      () =>
        document
          .querySelector('.rs-sheets [data-rs-id="modelTitle"]')
          ?.classList.contains("rs-selected") === true
    ))
);

// Keyboard insert: Enter on a focused leaf posts the model intent.
const modelIntentsBefore = (await canvasSent("insertModel")).length;
await page.focus('[data-rs-model-path="data.customer.name"]');
await page.keyboard.press("Enter");
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "insertModel").length === before + 1,
  { timeout: 5000 },
  modelIntentsBefore
);
const keyboardIntent = (await canvasSent("insertModel")).at(-1);
check(
  "fields: Enter inserts the focused leaf",
  keyboardIntent?.kind === "field" && keyboardIntent?.path === "data.customer.name",
  JSON.stringify(keyboardIntent ?? null)
);

// Drag a leaf onto the page: one insertModelAt intent with the gap slot.
const leafDragStart = await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.customer.name"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
  return { types: [...dt.types], payload: dt.getData("application/x-rpt-model") };
});
check(
  "fields: dragstart carries the model MIME payload",
  leafDragStart.types.includes("application/x-rpt-model") &&
    JSON.parse(leafDragStart.payload).path === "data.customer.name",
  JSON.stringify(leafDragStart)
);
const modelPageRect = await page.evaluate(() => {
  const rect = document.querySelector(".pagedjs_page")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check("fields: page rect available for the drop", !!modelPageRect);
const titleRect = await blockRect("modelTitle");
check("fields: the title rect is available for the drop", !!titleRect);
const dropPoint = {
  x: titleRect.x + titleRect.width / 2,
  y: titleRect.y + titleRect.height / 2,
};
const dropResult = await page.evaluate(({ x, y }) => {
  const dt = window.__modelDrag;
  const target = document.elementFromPoint(x, y);
  target.dispatchEvent(
    new DragEvent("dragover", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
  );
  const highlighted = !!document.querySelector(".rs-drop-target");
  target.dispatchEvent(
    new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
  );
  window.__modelDrag = null;
  return { highlighted };
}, dropPoint);
check("fields: the drop target is highlighted during dragover", dropResult.highlighted);
await page.waitForFunction(
  () => window.__canvasToHost.some((m) => m.type === "insertModelAt"),
  { timeout: 5000 }
);
const leafDrop = (await canvasSent("insertModelAt")).at(-1);
check(
  "fields: a leaf drop posts one intent at the hovered slot",
  leafDrop?.kind === "field" &&
    leafDrop?.path === "data.customer.name" &&
    leafDrop?.parentId === null &&
    typeof leafDrop?.index === "number" &&
    leafDrop?.frame === undefined,
  JSON.stringify(leafDrop ?? null)
);
check(
  "fields: the drop highlight is cleared",
  await page.evaluate(() => !document.querySelector(".rs-drop-target"))
);

// Rebind: dropping a leaf on an existing Field posts one setProps op.
const rebindStart = await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.customer.name"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
  return true;
});
check("fields: the rebind drag starts", rebindStart);
const fieldRect = await blockRect("existingField");
check("fields: the existing field rect is available", !!fieldRect);
// The flow Field is an inline span at the page's left edge, under the fixed
// panel: collapse the panel (the drag payload is already captured) so the
// drop point reaches the field.
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !document.querySelector(".rs-fields"), { timeout: 5000 });
const editsBeforeRebind = (await canvasSent("edit")).length;
await page.evaluate(
  ({ x, y }) => {
    const dt = window.__modelDrag;
    const target = document.elementFromPoint(x, y);
    target.dispatchEvent(
      new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
    );
    window.__modelDrag = null;
  },
  { x: fieldRect.x + fieldRect.width / 2, y: fieldRect.y + fieldRect.height / 2 }
);
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeRebind
);
const rebindOp = (await canvasSent("edit")).at(-1)?.op;
check(
  "fields: dropping on an existing Field rebinds it in one op",
  rebindOp?.op === "setProps" &&
    rebindOp?.id === "existingField" &&
    rebindOp?.values?.fieldPath === "data.customer.name",
  JSON.stringify(rebindOp ?? null)
);
// Reopen the panel for the repeat drags.
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !!document.querySelector(".rs-fields"), { timeout: 5000 });

// Array drop: the Repeat lands with its collection (the host plans the op).
const withRepeat = structuredClone(modelIr);
withRepeat.document.children.push({
  id: "modelLines",
  kind: "repeat",
  repeat: { collectionPath: "data.lines", alias: "line" },
  children: [],
});
await hostPost({ type: "ir", ir: withRepeat });
await page.waitForFunction(
  () => !!document.querySelector('.rs-sheets [data-rs-kind="repeat"]'),
  { timeout: 10000 }
);
const arrayDrag = await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.lines"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
  return JSON.parse(dt.getData("application/x-rpt-model"));
});
check(
  "fields: an array drags as a collection",
  arrayDrag.kind === "collection" && arrayDrag.path === "data.lines",
  JSON.stringify(arrayDrag)
);
const repeatRect = await blockRect("modelLines");
check("fields: the repeat rect is available", !!repeatRect);
// The array drop on the page posts the Repeat intent (the host owns the op).
await page.evaluate(
  ({ x, y }) => {
    const dt = window.__modelDrag;
    const target = document.elementFromPoint(x, y);
    target.dispatchEvent(
      new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
    );
    window.__modelDrag = null;
  },
  { x: titleRect.x + titleRect.width / 2, y: titleRect.y + titleRect.height / 2 }
);
await page.waitForFunction(
  () =>
    window.__canvasToHost.some(
      (m) => m.type === "insertModelAt" && m.kind === "collection" && m.path === "data.lines"
    ),
  { timeout: 5000 }
);
const arrayDrop = (await canvasSent("insertModelAt"))
  .filter((m) => m.kind === "collection")
  .at(-1);
check(
  "fields: an array drop posts the repeat intent (the host computes the alias)",
  arrayDrop?.kind === "collection" &&
    arrayDrop?.path === "data.lines" &&
    arrayDrop?.parentId === null,
  JSON.stringify(arrayDrop ?? null)
);

// Dropping the same collection on the Repeat it already backs rebinds it.
await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.lines"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
});
const editsBeforeRepeatRebind = (await canvasSent("edit")).length;
await page.evaluate(
  ({ x, y }) => {
    const dt = window.__modelDrag;
    const target = document.elementFromPoint(x, y);
    target.dispatchEvent(
      new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
    );
    window.__modelDrag = null;
  },
  { x: repeatRect.x + repeatRect.width / 2, y: repeatRect.y + repeatRect.height / 2 }
);
await page.waitForFunction(
  (before) => window.__canvasToHost.filter((m) => m.type === "edit").length === before + 1,
  { timeout: 5000 },
  editsBeforeRepeatRebind
);
const repeatRebind = (await canvasSent("edit")).at(-1)?.op;
check(
  "fields: dropping a collection on its own Repeat rebinds it in one op",
  repeatRebind?.op === "setProps" &&
    repeatRebind?.id === "modelLines" &&
    repeatRebind?.values?.collectionPath === "data.lines",
  JSON.stringify(repeatRebind ?? null)
);

// A leaf dropped inside the repeat targets it: the host derives `line.sku`.
const skuDrag = await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.lines.sku"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
  return true;
});
check("fields: the nested leaf drag starts", skuDrag);
await page.evaluate(
  ({ x, y }) => {
    const dt = window.__modelDrag;
    const target = document.elementFromPoint(x, y);
    target.dispatchEvent(
      new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
    );
    window.__modelDrag = null;
  },
  { x: repeatRect.x + repeatRect.width / 2, y: repeatRect.y + repeatRect.height / 2 }
);
await page.waitForFunction(
  () =>
    window.__canvasToHost.some(
      (m) => m.type === "insertModelAt" && m.path === "data.lines.sku"
    ),
  { timeout: 5000 }
);
const skuDrop = (await canvasSent("insertModelAt"))
  .filter((m) => m.path === "data.lines.sku")
  .at(-1);
check(
  "fields: a leaf dropped inside a repeat targets the repeat (host derives the alias)",
  skuDrop?.kind === "field" && skuDrop?.parentId === "modelLines" && skuDrop?.index === null,
  JSON.stringify(skuDrop ?? null)
);

// Positioned drop: the intent carries a frame inside the page content box.
const positionedModelIr = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "Model positioned" },
  pageSetup: {
    size: "A4",
    margins: { top: 20, right: 20, bottom: 20, left: 20 },
    grid: { columns: 12 },
  },
  dataSources: modelIr.dataSources,
  fields: [],
  totals: [],
  losses: [],
  decisions: [],
  document: {
    id: "root",
    kind: "section",
    frame: { x: 0, y: 0, width: 170, height: 257 },
    children: [
      {
        id: "posTitle",
        kind: "text",
        text: "Positioned",
        frame: { x: 0, y: 0, width: 80, height: 8 },
      },
    ],
  },
};
// Collapse the panel first so the positioned load proves it never auto-opens.
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !document.querySelector(".rs-fields"), { timeout: 5000 });
await hostPost({
  type: "load",
  locale: "en",
  ir: positionedModelIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
await page.waitForFunction(() => document.querySelectorAll(".rs-page").length >= 1, { timeout: 10000 });
check(
  "fields: a positioned model keeps the panel closed until toggled",
  await page.evaluate(
    () =>
      !document.querySelector(".rs-fields") &&
      document.querySelector(".rs-fields-toggle")?.getAttribute("aria-expanded") === "false"
  )
);
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !!document.querySelector(".rs-fields"), { timeout: 10000 });
const positionedModelPage = await page.evaluate(() => {
  const rect = document.querySelector(".rs-page")?.getBoundingClientRect();
  return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
});
check("fields: positioned page rect available", !!positionedModelPage);
await page.evaluate(() => {
  const row = document.querySelector('[data-rs-model-path="data.customer.name"]');
  const dt = new DataTransfer();
  row.dispatchEvent(
    new DragEvent("dragstart", { dataTransfer: dt, bubbles: true, cancelable: true })
  );
  window.__modelDrag = dt;
});
await page.evaluate(
  ({ x, y }) => {
    const dt = window.__modelDrag;
    const target = document.elementFromPoint(x, y);
    target.dispatchEvent(
      new DragEvent("drop", { dataTransfer: dt, clientX: x, clientY: y, bubbles: true, cancelable: true })
    );
    window.__modelDrag = null;
  },
  {
    x: positionedModelPage.x + positionedModelPage.width * 0.75,
    y: positionedModelPage.y + positionedModelPage.height * 0.6,
  }
);
await page.waitForFunction(
  () => window.__canvasToHost.some((m) => m.type === "insertModelAt" && m.frame),
  { timeout: 5000 }
);
const positionedDrop = (await canvasSent("insertModelAt")).filter((m) => m.frame).at(-1);
check(
  "fields: a positioned drop carries a frame in the parent content box",
  positionedDrop?.frame?.width === 40 &&
    positionedDrop?.frame?.height === 8 &&
    positionedDrop.frame.x >= 0 &&
    positionedDrop.frame.y >= 0 &&
    positionedDrop.frame.x + positionedDrop.frame.width <= 170 &&
    positionedDrop.frame.y + positionedDrop.frame.height <= 257,
  JSON.stringify(positionedDrop?.frame ?? null)
);

// The panel collapses/expands from its toggle (a user toggle wins).
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !document.querySelector(".rs-fields"), { timeout: 5000 });
check(
  "fields: the toggle collapses the panel",
  await page.evaluate(
    () => document.querySelector(".rs-fields-toggle")?.getAttribute("aria-expanded") === "false"
  )
);
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !!document.querySelector(".rs-fields"), { timeout: 5000 });
check("fields: the toggle expands the panel again", true);
await page.click(".rs-fields-toggle");
await page.waitForFunction(() => !document.querySelector(".rs-fields"), { timeout: 5000 });
check("fields: the toggle collapses the panel again", true);

// ── T6o: image assets (D020 / WP33) ─────────────────────────────────────────
// A reportset image resolves from the asset map; an empty/missing source keeps
// the explicit empty box and offers the in-place picker (a real button).
const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const imageIr = JSON.parse(JSON.stringify(sampleIr));
imageIr.document.children.push({
  id: "logo",
  kind: "image",
  image: { source: "assets/logo-abc.png", fit: "contain" },
});
await hostPost({ type: "load", locale: "en", ir: imageIr, mode: "design", sample: undefined, assets: {} });
await waitForRechunk("logo", "");
check(
  "image: a missing asset renders the explicit empty box",
  await page.evaluate(
    () => !!document.querySelector('.rs-sheets [data-rs-id="logo"].rs-image--empty')
  )
);
await new Promise((resolve) => setTimeout(resolve, 300));
await hostPost({
  type: "assets",
  assets: { "assets/logo-abc.png": PNG_BASE64 },
});
await page.waitForFunction(
  () =>
    !!document.querySelector(
      '.rs-sheets img[data-rs-id="logo"][src^="data:image/png"]'
    ),
  { timeout: 10000 }
);
check(
  "image: the asset broadcast renders the picked image",
  await page.evaluate(
    () =>
      !!document.querySelector(
        '.rs-sheets img[data-rs-id="logo"][src^="data:image/png"]'
      )
  )
);

const emptyImageIr = JSON.parse(JSON.stringify(sampleIr));
emptyImageIr.document.children.push({ id: "emptyImage", kind: "image" });
await hostPost({ type: "ir", ir: emptyImageIr });
await waitForRechunk("emptyImage", "");
await hostPost({ type: "selectBlock", id: "emptyImage" });
await page.waitForFunction(() => !!document.querySelector(".rs-image-pick"), {
  timeout: 10000,
});
check(
  "image: an empty Image offers the in-place picker",
  (await page.evaluate(() => document.querySelector(".rs-image-pick")?.textContent)) ===
    "Choose image…"
);
await page.click(".rs-image-pick");
const pickMessages = await canvasSent("pickImage");
check(
  "image: the picker button asks the host for the file",
  pickMessages.some((message) => message.id === "emptyImage")
);

const missingImageIr = JSON.parse(JSON.stringify(sampleIr));
missingImageIr.document.children.push({
  id: "missingImage",
  kind: "image",
  image: { source: "assets/gone.png", fit: "contain" },
});
await hostPost({ type: "ir", ir: missingImageIr });
await waitForRechunk("missingImage", "");
check(
  "image: a missing path stays an empty box (no broken img, no crash)",
  await page.evaluate(() => {
    const el = document.querySelector('.rs-sheets [data-rs-id="missingImage"]');
    return !!el && el.classList.contains("rs-image--empty") && !el.querySelector("img");
  })
);

// Model-less documents keep the panel closed once the user collapsed it.
await hostPost({ type: "load", locale: "en", ir: sampleIr, mode: "design", sample: undefined });
await waitForSheets(1);
check(
  "fields: a model-less document keeps the collapsed panel closed",
  await page.evaluate(() => !document.querySelector(".rs-fields"))
);

// ── diagnostics ──────────────────────────────────────────────────────────────
check("browser: no uncaught page errors", pageErrors.length === 0, pageErrors.slice(0, 3).join(" | "));
check("browser: no console errors", consoleErrors.length === 0, consoleErrors.slice(0, 3).join(" | "));

// ── T10: chunk failure reaches the host with detail (WP24) ───────────────────
// An invalid IR must be caught inside the canvas (renderer included), shown in
// the banner and posted to the host — never an uncaught page error. Runs after
// the console check because the failure intentionally logs.
await hostPost({
  type: "ir",
  ir: {
    schemaVersion: "2",
    layout: "positioned",
    meta: { name: "broken" },
    pageSetup: {
      size: "A4",
      margins: { top: 20, right: 20, bottom: 20, left: 20 },
      grid: { columns: 12 },
    },
    dataSources: [],
    fields: [],
    totals: [],
    document: null,
  },
});
await page.waitForFunction(
  () =>
    window.__canvasToHost.some(
      (m) =>
        m.type === "command" &&
        m.command === "rpt-studio.chunkError" &&
        typeof m.detail === "string" &&
        m.detail.length > 0
    ),
  { timeout: 5000 }
);
check("chunk failure: posted to the host with detail", true);
check(
  "chunk failure: canvas banner visible",
  await page.evaluate(() => !!document.querySelector(".rs-chunk-error"))
);

// ── T12: fit-width default on a narrow viewport (WP26c2, U4) ────────────────
// The FIRST load of a page wider than the viewport opens fitted; the wrapper
// never exceeds the viewport. Runs last: it changes the viewport and reloads.
await page.setViewport({ width: 700, height: 1400 });
await page.reload({ waitUntil: "networkidle0" });
await page.waitForFunction(
  () => window.__canvasToHost.some((message) => message.type === "ready"),
  { timeout: 20000 }
);
await hostPost({
  type: "load",
  locale: "en",
  ir: positionedIr,
  mode: "design",
  sample: undefined,
  precision: { unit: "mm", gridSize: 5, showGrid: false, showRulers: true, showSmartGuides: true },
});
await page.waitForFunction(
  () => document.querySelectorAll(".rs-page").length >= 1 && !!document.querySelector(".rs-zoom-chip"),
  { timeout: 10000 }
);
const fitDefault = await page.evaluate(() => {
  const wrap = document.querySelector(".rs-zoom")?.getBoundingClientRect();
  const sheets = document.querySelector(".rs-sheets")?.getBoundingClientRect();
  return {
    label: document.querySelector(".rs-zoom-label")?.textContent?.trim() ?? "",
    wrapperWidth: wrap?.width ?? 0,
    sheetWidth: sheets?.width ?? 0,
    inner: window.innerWidth,
  };
});
check(
  "fit: a narrow viewport opens below 100%",
  /^\d+%$/.test(fitDefault.label) && parseInt(fitDefault.label, 10) < 100,
  fitDefault.label
);
check(
  "fit: the wrapper never exceeds the viewport",
  fitDefault.wrapperWidth <= fitDefault.inner && fitDefault.wrapperWidth > 100,
  `${fitDefault.wrapperWidth} / ${fitDefault.inner}`
);
check(
  "fit: the sheet fills the viewport width minus the gutters",
  Math.abs(fitDefault.sheetWidth - (fitDefault.inner - 48)) <= 2,
  `${fitDefault.sheetWidth} vs ${fitDefault.inner - 48}`
);
check(
  "fit: no uncaught page errors after the reload",
  pageErrors.length === 0,
  pageErrors.slice(0, 3).join(" | ")
);

// ── T13: Italian canvas chrome (WP31 content pass) ───────────────────────────
await hostPost({
  type: "load",
  locale: "it-IT",
  ir: sampleIr,
  mode: "design",
  sample: undefined,
});
await waitForSheets(1);
check(
  "i18n: Italian zoom and hint chrome",
  await page.evaluate(() => {
    const zoom = document.querySelector(".rs-zoom-btn")?.getAttribute("aria-label");
    const hint = document.querySelector(".rs-hint")?.textContent ?? "";
    return zoom === "Riduci zoom" && hint.includes("Fai clic su un blocco");
  })
);
await page.click('.rs-sheets [data-rs-id="docTitle"]');
await page.waitForFunction(
  () => /Selezionato: Testo/.test(document.querySelector('.rs-canvas [role="status"]')?.textContent ?? ""),
  { timeout: 5000 }
);
check("i18n: Italian selection announcement", true);
check(
  "i18n: the document language follows the canvas locale",
  await page.evaluate(() => document.documentElement.lang === "it-IT")
);

await browser.close();
server.close();
console.log(failed === 0 ? "\nBROWSER E2E GREEN" : `\nBROWSER E2E: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);