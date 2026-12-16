// D020 / WP38: the build-all model — output ids, the collision preflight, the
// static site index and the reportsets found under `[build] root`/`skip`.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const build = bundle("buildAll.ts", "rpt-d020-buildall.js");
const nodeFs = bundle("reportsetNodeFs.ts", "rpt-d020-buildall-fs.js");
const fsApi = nodeFs.nodeReportsetFs();

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

console.log("output ids:");
check("a name is slugged", build.outputId("Quarterly Report", "q1") === "quarterly-report");
check("accents and punctuation collapse", build.outputId("Rapporto Città 2026!", "x") === "rapporto-citt-2026");
check("an empty name falls back to the id", build.outputId("", "orders") === "orders");
check("an empty id falls back to report", build.outputId(undefined, "") === "report");

console.log("preflight:");
const pre = build.preflightReports([
  { id: "orders", name: "Orders" },
  { id: "invoices", name: "Invoices" },
]);
check("distinct names pass", pre.ok === true);
check("the output ids are recorded", pre.outputIds.orders === "orders" && pre.outputIds.invoices === "invoices");
const collision = build.preflightReports([
  { id: "orders", name: "Report" },
  { id: "invoices", name: "Report" },
]);
check("a duplicate output id blocks", collision.ok === false);
check(
  "the collision names both ids",
  collision.collisions[0]?.outputId === "report" &&
    collision.collisions[0]?.ids.join(",") === "invoices,orders",
  JSON.stringify(collision.collisions)
);

console.log("dirty editors:");
const dirty = build.dirtyEditorsUnder(
  [
    { uri: "C:/ws/orders.rpts", isDirty: true, kind: "custom" },
    { uri: "C:/ws/reports/invoices.rpts/invoices.rpts", isDirty: true, kind: "custom" },
    { uri: "C:/ws/sample-data.json", isDirty: true, kind: "text" },
    { uri: "C:/ws/clean.rpts", isDirty: false, kind: "custom" },
    { uri: "C:/other/outside.rpts", isDirty: true, kind: "custom" },
    { uri: "C:/ws/orders.rpts", isDirty: true, kind: "custom" },
  ],
  "C:/ws",
  true
);
check("keeps dirty custom and text editors", dirty.length === 3, JSON.stringify(dirty));
check(
  "labels are relative and sorted",
  dirty.map((editor) => editor.label).join(",") ===
    "orders.rpts,reports/invoices.rpts/invoices.rpts,sample-data.json",
  dirty.map((editor) => editor.label).join(",")
);
check("dedupes the same resource", dirty.filter((editor) => editor.label === "orders.rpts").length === 1);
check("ignores a clean editor", !dirty.some((editor) => editor.label === "clean.rpts"));
check("ignores a sibling outside the root", !dirty.some((editor) => editor.label.includes("outside")));
const caseSensitive = build.dirtyEditorsUnder(
  [
    { uri: "/ws/a.rpts", isDirty: true, kind: "custom" },
    { uri: "/WS/b.rpts", isDirty: true, kind: "custom" },
  ],
  "/ws",
  false
);
check(
  "case-sensitive by default",
  caseSensitive.length === 1 && caseSensitive[0].label === "a.rpts",
  JSON.stringify(caseSensitive)
);
const rootFile = build.dirtyEditorsUnder(
  [{ uri: "C:/ws/rpt-studio.toml", isDirty: true, kind: "text" }],
  "C:/ws/",
  true
);
check("a file directly in the root is kept", rootFile.length === 1 && rootFile[0].label === "rpt-studio.toml");

console.log("site index:");
const index = build.siteIndex([
  { outputId: "orders", title: "Orders", pdf: "orders.pdf" },
  { outputId: "a-b", title: "<A & B>" },
]);
check("links the report sample", index.includes('href="orders/index.html"'));
check("links the PDF when present", index.includes('href="orders/orders.pdf"'));
check("escapes the title", index.includes("&lt;A &amp; B&gt;"));
check("sorts by title", index.indexOf("&lt;A &amp; B&gt;") < index.indexOf(">Orders<"));
check("is a complete document", index.startsWith("<!doctype html>") && index.includes("</html>"));

console.log("find:");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-buildall-")).replace(/\\/g, "/");
fs.mkdirSync(`${ws}/node_modules`, { recursive: true });
fs.writeFileSync(`${ws}/orders.rpts`, "{}");
fs.mkdirSync(`${ws}/invoices.rpts`, { recursive: true });
fs.writeFileSync(`${ws}/invoices.rpts/invoices.rpts`, "{}");
fs.writeFileSync(`${ws}/sealed.rptz`, "not really sealed");
fs.writeFileSync(`${ws}/node_modules/ignored.rpts`, "{}");
fs.mkdirSync(`${ws}/skipme`, { recursive: true });
fs.writeFileSync(`${ws}/skipme/ignored.rpts`, "{}");
fs.mkdirSync(`${ws}/sub`, { recursive: true });
fs.writeFileSync(`${ws}/sub/build.rpts`, "{}");

const run = async () => {
  const all = await build.findReportsets(fsApi, ws);
  const ids = all.map((candidate) => `${candidate.id}:${candidate.form}`).sort();
  check(
    "finds file, container and sealed forms",
    ids.includes("orders:file") && ids.includes("invoices:container") && ids.includes("sealed:sealed"),
    ids.join(",")
  );
  check(
    "the core scanner skips node_modules",
    !all.some((candidate) => candidate.rootPath.includes("/node_modules/")),
    all.map((candidate) => candidate.rootPath).join(",")
  );
  const skipped = await build.findReportsets(fsApi, ws, { skip: ["skipme"] });
  check("the configured skip folder is excluded", !skipped.some((candidate) => candidate.id === "ignored"));
  const rooted = await build.findReportsets(fsApi, ws, { root: "sub" });
  check("the build root narrows the scan", rooted.length === 1 && rooted[0].id === "build", JSON.stringify(rooted.map((c) => c.id)));
  fs.rmSync(ws, { recursive: true, force: true });
};

run()
  .then(() => {
    if (failures > 0) {
      console.error(`\n${failures} failure(s)`);
      process.exit(1);
    }
    console.log("\nbuild-all checks passed");
  })
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });
