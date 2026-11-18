// WP27a sample-data tests: the canonical text, the container companion
// read/write round-trip, the deterministic skeleton from the core, and the
// file → container promotion that carries it. The command itself is host
// chrome; its manifest surface is pinned by test-contributions.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

// One bundle for the whole graph: coreWasm, reportsetCore and the Node fs
// adapter share a single wasm instance (initCoreWasm once).
function bundleAll() {
  const out = path.join(os.tmpdir(), "rpt-sample-data.js");
  esbuild.buildSync({
    stdin: {
      contents: [
        'export * as core from "./coreWasm";',
        'export * as reportset from "./reportsetCore";',
        'export * as nodeFs from "./reportsetNodeFs";',
        'export * as ir from "./ir";',
      ].join("\n"),
      resolveDir: path.join(extRoot, "src"),
      sourcefile: "test-sample-data-entry.ts",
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

const mod = bundleAll();
mod.core.initCoreWasm(extRoot);

let failures = 0;
const check = (name, cond) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}`);
  if (!cond) failures++;
};

function fixtureIr() {
  const ir = mod.ir.blankIr();
  ir.meta.name = "Orders";
  ir.fields = [
    { path: "customer.name", type: "string", label: "Customer" },
    { path: "item.sku", type: "string", label: "SKU" },
    { path: "item.qty", type: "number", label: "Quantity" },
  ];
  ir.document.children.push({
    id: "items",
    kind: "repeat",
    frame: { x: 0, y: 0, width: 170, height: 40 },
    repeat: { collectionPath: "items", alias: "item" },
    children: [
      { id: "sku", kind: "field", frame: { x: 0, y: 0, width: 80, height: 8 }, data: { fieldPath: "item.sku" } },
      { id: "qty", kind: "field", frame: { x: 80, y: 0, width: 40, height: 8 }, data: { fieldPath: "item.qty" } },
    ],
  });
  return ir;
}

async function main() {
  const ir = fixtureIr();

  // ── canonical text ────────────────────────────────────────────────────────
  console.log("sample-data text:");
  const text = mod.reportset.sampleDataText({ customer: { name: "Ada" } });
  check("pretty JSON with two-space indent", text.includes('\n  "customer"'));
  check("trailing newline", text.endsWith("}\n"));

  // ── deterministic skeleton ────────────────────────────────────────────────
  console.log("generated skeleton:");
  const skeleton = mod.core.sampleData(JSON.stringify(ir));
  check("reportName mirrors meta.name", skeleton.reportName === "Orders");
  check("declared field lands at its path", skeleton.customer?.name === "Customer");
  check("repeat rows are deterministic", Array.isArray(skeleton.items) && skeleton.items.length === 2);
  check("row field values", skeleton.items[0].sku === "SKU" && skeleton.items[0].qty === 1);
  check("second row iteration", skeleton.items[1].sku === "SKU 2" && skeleton.items[1].qty === 2);

  // ── file → container promotion carries the sample data ───────────────────
  console.log("promotion:");
  const workspace = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-sample-"));
  try {
    const project = path.join(workspace, "orders");
    fs.mkdirSync(project, { recursive: true });
    const manifest = path.join(project, "orders.rpts");
    fs.writeFileSync(manifest, mod.core.canonicalIrText(ir), "utf8");
    const fsAdapter = mod.nodeFs.nodeReportsetFs();
    const ref = {
      id: "orders",
      form: "file",
      rootPath: project.replace(/\\/g, "/"),
      manifestPath: manifest.replace(/\\/g, "/"),
    };
    const promoted = await mod.reportset.promoteFileToContainerCore(
      fsAdapter,
      ref,
      ir,
      {},
      skeleton
    );
    check("promoted form is container", promoted.form === "container");
    check(
      "container folder keeps the reportset id",
      promoted.rootPath.endsWith("/orders.rpts")
    );
    check(
      "file form manifest was replaced by the container folder",
      fs.existsSync(manifest) && fs.statSync(manifest).isDirectory()
    );
    const samplePath = path.join(promoted.rootPath, "sample-data.json");
    check("sample-data.json written", fs.existsSync(samplePath));
    check(
      "sample-data.json is the canonical text",
      fs.readFileSync(samplePath, "utf8") === mod.reportset.sampleDataText(skeleton)
    );

    // ── read / write round-trip ─────────────────────────────────────────────
    console.log("container companion:");
    const readBack = await mod.reportset.readSampleDataFile(fsAdapter, promoted.rootPath);
    check("read returns the parsed object", readBack.customer.name === "Customer");
    check("read preserves repeat rows", readBack.items[1].sku === "SKU 2");

    const next = { customer: { name: "Globex" }, items: [{ sku: "X-1", qty: 9 }] };
    await mod.reportset.writeSampleDataFile(fsAdapter, promoted.rootPath, next);
    const reread = await mod.reportset.readSampleDataFile(fsAdapter, promoted.rootPath);
    check("write overwrites the companion", reread.customer.name === "Globex");
    check("write uses the canonical text", fs.readFileSync(samplePath, "utf8").endsWith("}\n"));

    // ── container save writes companions (WP28 review M7) ──────────────────
    const asset = Buffer.from("asset-bytes").toString("base64");
    await mod.reportset.saveReportsetCore(
      fsAdapter,
      promoted,
      ir,
      { "assets/logo.png": asset },
      { customer: { name: "Ada" } }
    );
    check(
      "container save writes assets",
      fs.existsSync(path.join(promoted.rootPath, "assets", "logo.png"))
    );
    check(
      "container save writes sample-data.json",
      JSON.parse(fs.readFileSync(samplePath, "utf8")).customer.name === "Ada"
    );

    // ── a sealed pack ignores a stray sibling sample-data.json ─────────────
    const sealedRoot = path.join(workspace, "sealed");
    fs.mkdirSync(sealedRoot, { recursive: true });
    fs.writeFileSync(path.join(sealedRoot, "sample-data.json"), '{"stray":true}\n');
    const sealedRef = {
      id: "sealed",
      form: "sealed",
      rootPath: sealedRoot.replace(/\\/g, "/"),
      sealedPath: path.join(sealedRoot, "sealed.rptz").replace(/\\/g, "/"),
    };
    const packed = await mod.reportset.packReportsetCore(
      fsAdapter,
      sealedRef,
      ir,
      {},
      undefined
    );
    const entries = mod.core.unpackContainer(packed);
    check(
      "a sealed pack ignores a stray sibling sample-data.json",
      !entries.some((entry) => entry.name === "sample-data.json")
    );

    fs.writeFileSync(samplePath, "{ not json", "utf8");
    let loud = false;
    try {
      await mod.reportset.readSampleDataFile(fsAdapter, promoted.rootPath);
    } catch (err) {
      loud = String(err).includes("not valid JSON");
    }
    check("invalid JSON is loud", loud);

    fs.rmSync(samplePath);
    const absent = await mod.reportset.readSampleDataFile(fsAdapter, promoted.rootPath);
    check("absent companion is undefined", absent === undefined);
  } finally {
    fs.rmSync(workspace, { recursive: true, force: true });
  }
}

main().then(
  () => {
    if (failures > 0) {
      console.error(`\n${failures} check(s) failed.`);
      process.exit(1);
    }
    console.log("\nAll sample-data checks passed.");
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);
