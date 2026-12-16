// PR5 designer mirror: calendar-period group bucketing and the first-match
// conditional style in the data view (renderIr.ts). The TS walker must agree
// with the Rust paginator: month/quarter buckets from ISO dates, and the first
// truthy `styleWhen` rule wins.
const path = require("path");
const os = require("os");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle() {
  const out = path.join(os.tmpdir(), "rpt-periods-styles.cjs");
  esbuild.buildSync({
    stdin: {
      contents: 'export * as render from "./renderIr";',
      resolveDir: path.join(extRoot, "webview", "src", "shared"),
      sourcefile: "test-periods-styles-entry.ts",
      loader: "ts",
    },
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const mod = bundle();
const render = mod.render;

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const frame = (x, y, width, height) => ({ x, y, width, height });
const band = (id, label) => ({
  id,
  kind: "section",
  frame: frame(0, 0, 190, 6),
  children: [{ id: `${id}-text`, kind: "text", text: label, frame: frame(0, 0, 190, 5) }],
});

const ir = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "Periods and styles" },
  pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
  dataSources: [],
  fields: [
    { path: "item.date", type: "date" },
    { path: "item.amount", type: "number" },
  ],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    frame: frame(0, 0, 190, 277),
    children: [
      {
        id: "rows",
        kind: "repeat",
        frame: frame(0, 0, 190, 8),
        repeat: {
          collectionPath: "items",
          alias: "item",
          groups: [
            { id: "byQuarter", keyPath: "item.date", period: "quarter", sortDir: "asc", header: band("qHead", "Q") },
            { id: "byMonth", keyPath: "item.date", period: "month", sortDir: "asc", header: band("mHead", "M") },
          ],
        },
        children: [
          {
            id: "amount",
            kind: "field",
            frame: frame(0, 0, 40, 6),
            data: { fieldPath: "item.amount" },
            styleWhen: [
              { condition: { lang: "rhai", source: 'field("item.amount") > 10' }, style: { background: "#ff0000" } },
              { condition: { lang: "rhai", source: "true" }, style: { background: "#00ff00" } },
            ],
          },
        ],
      },
    ],
  },
};

const sample = {
  items: [
    { date: "2026-02-10", amount: 20 },
    { date: "2026-01-05", amount: 5 },
    { date: "2026-03-03", amount: 20 },
    { date: "2026-01-20", amount: 5 },
    { date: "2026-01-06", amount: 20 },
    { date: "2026-01-07", amount: 5 },
    { date: "2026-01-08", amount: 20 },
  ],
};

// The stub expression engine mirrors the Rust conditions of the fixture.
render.setExprEvaluator((_ir, source, scopes) => {
  if (source === "true") {
    return true;
  }
  if (source.includes("item.amount")) {
    const row = scopes.length ? scopes[scopes.length - 1].row : undefined;
    return Number(row?.amount ?? 0) > 10;
  }
  return false;
});

const html = render.renderPositionedToHtml(ir, { mode: "data", sample });
check(
  "period groups: one quarter header",
  (html.match(/data-rs-id="qHead-text"/g) ?? []).length === 1,
  `${(html.match(/data-rs-id="qHead-text"/g) ?? []).length}`
);
check(
  "period groups: three month headers (Jan/Feb/Mar, not seven dates)",
  (html.match(/data-rs-id="mHead-text"/g) ?? []).length === 3,
  `${(html.match(/data-rs-id="mHead-text"/g) ?? []).length}`
);
check("conditional style: first matching rule paints red", html.includes("background-color: #ff0000"));
check("conditional style: fallback rule paints green", html.includes("background-color: #00ff00"));

// A non-date value keeps the raw key (never a crash); the group still opens.
const mixed = {
  items: [{ date: "not-a-date", amount: 5 }, ...sample.items],
};
let mixedHtml = "";
let threw = false;
try {
  mixedHtml = render.renderPositionedToHtml(ir, { mode: "data", sample: mixed });
} catch (err) {
  threw = true;
}
check("non-date period key keeps the raw key (no throw)", !threw && mixedHtml.length > 0);

if (failures > 0) {
  console.error(`\n${failures} periods/styles check(s) failed`);
  process.exit(1);
}
console.log("\nperiods/styles: all checks passed");
