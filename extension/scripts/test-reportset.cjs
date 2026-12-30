// WP21 reportset tests: the pure form classifier (file/container/sealed/legacy,
// shadowing, container stem mismatch, ambiguity), the `.rptz` facades
// (pack/unpack/load_bytes, byte-exact manifest, fixed order, ledger never
// packed, missing asset loud, corrupt/future rejection), the image normalizers
// and the file → container → sealed transitions in a temp folder.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");
const repoRoot = path.resolve(extRoot, "..");

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const paths = bundle("reportsetPaths.ts", "rpt-reportset-paths.js");
const irMod = bundle("ir.ts", "rpt-reportset-ir.js");
const wasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

let failures = 0;
const check = (name, cond) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}`);
  if (!cond) failures++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// 1×1 transparent PNG.
const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG_BYTES = Buffer.from(PNG_BASE64, "base64");

const WS = "/ws";
const find = (candidates, id, form) =>
  candidates.find((candidate) => candidate.id === id && candidate.form === form);

// ── pure classification ──────────────────────────────────────────────────────
console.log("reportset classification:");
{
  const file = paths.classifyReportsetPaths([`${WS}/orders.rpts`], WS);
  check("file form", file.length === 1 && file[0].form === "file" && file[0].id === "orders");
  check("file root", file[0].rootPath === WS && file[0].manifestPath === `${WS}/orders.rpts`);

  const container = paths.classifyReportsetPaths([`${WS}/orders.rpts/orders.rpts`], WS);
  check(
    "container form",
    container.length === 1 &&
      container[0].form === "container" &&
      container[0].id === "orders" &&
      container[0].rootPath === `${WS}/orders.rpts`
  );

  const sealed = paths.classifyReportsetPaths([`${WS}/orders.rptz`], WS);
  check("sealed form", sealed.length === 1 && sealed[0].form === "sealed" && sealed[0].id === "orders");

  const legacy = paths.classifyReportsetPaths([`${WS}/projects/orders/report.rpts`], WS);
  check(
    "legacy form",
    legacy.length === 1 && legacy[0].form === "legacy" && legacy[0].legacy === true && legacy[0].id === "orders"
  );

  const renamed = paths.classifyReportsetPaths([`${WS}/projects/orders/report.rptstudio.json`], WS);
  check("legacy renamed file", renamed.length === 1 && renamed[0].form === "legacy");

  const shadowed = paths.classifyReportsetPaths(
    [`${WS}/projects/orders/report.rpts`, `${WS}/projects/orders/invoice.rpts`],
    WS
  );
  check(
    "legacy shadowed by canonical file",
    shadowed.length === 1 && shadowed[0].form === "file" && shadowed[0].id === "invoice"
  );

  const shadowedContainer = paths.classifyReportsetPaths(
    [`${WS}/projects/orders/report.rpts`, `${WS}/projects/orders/invoice.rpts/invoice.rpts`],
    WS
  );
  check(
    "legacy shadowed by container",
    shadowedContainer.length === 1 &&
      shadowedContainer[0].form === "container" &&
      shadowedContainer[0].id === "invoice"
  );

  const mismatch = paths.classifyReportsetPaths([`${WS}/orders.rpts/other.rpts`], WS);
  check(
    "container stem mismatch is loud",
    mismatch.length === 1 && !!mismatch[0].error && mismatch[0].form === "container"
  );

  const ambiguousFile = paths.classifyReportsetPaths(
    [`${WS}/orders.rpts`, `${WS}/orders.rptz`],
    WS
  );
  check(
    "file/sealed ambiguity merges into one candidate",
    ambiguousFile.length === 1 &&
      !!ambiguousFile[0].ambiguous &&
      ambiguousFile[0].ambiguous.rptsPath === `${WS}/orders.rpts` &&
      ambiguousFile[0].ambiguous.sealedPath === `${WS}/orders.rptz`
  );

  const ambiguousContainer = paths.classifyReportsetPaths(
    [`${WS}/orders.rpts/orders.rpts`, `${WS}/orders.rptz`],
    WS
  );
  check(
    "container/sealed ambiguity merges into one candidate",
    ambiguousContainer.length === 1 && ambiguousContainer[0].form === "container" && !!ambiguousContainer[0].ambiguous
  );

  const rootLegacy = paths.classifyReportsetPaths([`${WS}/report.rpts`], WS);
  check("workspace root legacy id is the workspace name", rootLegacy.length === 1 && rootLegacy[0].id === "ws");

  const sorted = paths.classifyReportsetPaths(
    [`${WS}/zeta/orders.rpts`, `${WS}/report.rpts`],
    WS
  );
  check("workspace root candidate sorts first", sorted[0].rootPath === WS);

  const targets = paths.ambiguityDeletionTargets(ambiguousFile[0], "sealed");
  check(
    "ambiguity keep .rptz deletes the .rpts manifest",
    targets.length === 1 && targets[0].path === `${WS}/orders.rpts` && targets[0].recursive === false
  );
  const containerTargets = paths.ambiguityDeletionTargets(ambiguousContainer[0], "sealed");
  check(
    "ambiguity keep .rptz deletes a container recursively",
    containerTargets.length === 1 && containerTargets[0].path === `${WS}/orders.rpts` && containerTargets[0].recursive === true
  );
  const sealedTargets = paths.ambiguityDeletionTargets(ambiguousFile[0], "rpts");
  check(
    "ambiguity keep .rpts deletes the .rptz",
    sealedTargets.length === 1 && sealedTargets[0].path === `${WS}/orders.rptz`
  );

  check(
    "file form guard refuses external assets",
    !!paths.fileFormAssetError(["assets/logo.png"])
  );
  check(
    "file form guard passes a self-contained document",
    paths.fileFormAssetError([]) === undefined
  );
  check(
    "legacy promotion guard refuses the legacy path",
    !!paths.legacyPromotionError(`${WS}/report/report.rpts`, `${WS}/report/report.rpts`)
  );
  check(
    "legacy promotion guard accepts a distinct target",
    paths.legacyPromotionError(`${WS}/proj/report.rpts`, `${WS}/proj/proj.rpts`) === undefined
  );

  check(
    "sealed batch export root is per reportset",
    paths.batchExportRootPath("sealed", `${WS}`, "orders") === `${WS}/orders`
  );
  check(
    "container batch export root is the project folder",
    paths.batchExportRootPath("container", `${WS}/orders.rpts`, "orders") === WS
  );
  check(
    "file batch export root is the project folder",
    paths.batchExportRootPath("file", `${WS}/proj`, "orders") === `${WS}/proj`
  );

  check(
    "manifest selection preserves an unedited v2 text",
    paths.manifestTextForPack({ migrated: false, manifestText: "raw" }, false) === "raw"
  );
  check(
    "manifest selection canonicalizes live designer edits",
    paths.manifestTextForPack({ migrated: false, manifestText: "raw" }, true) === undefined
  );
  check(
    "manifest selection canonicalizes migrated legacy documents",
    paths.manifestTextForPack({ migrated: true, manifestText: "raw" }, false) === undefined
  );
  check(
    "manifest selection falls back when no loaded text exists",
    paths.manifestTextForPack(undefined, false) === undefined
  );
}

// ── project folder for a new reportset (WP45) ───────────────────────────────
console.log("project folder:");
{
  check(
    "file form keeps its folder",
    paths.projectRootPath({ form: "file", rootPath: `${WS}/proj` }) === `${WS}/proj`
  );
  check(
    "container form points one level up",
    paths.projectRootPath({ form: "container", rootPath: `${WS}/proj/orders.rpts` }) === `${WS}/proj`
  );
  check(
    "sealed form keeps its folder",
    paths.projectRootPath({ form: "sealed", rootPath: `${WS}/proj` }) === `${WS}/proj`
  );
}

// ── legacy v1 asset bytes ───────────────────────────────────────────────────
console.log("legacy v1 assets:");
{
  const v1 = {
    schemaVersion: "1",
    layout: "positioned",
    meta: { name: "Legacy image" },
    pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
    fields: [],
    document: {
      id: "root",
      kind: "section",
      frame: { x: 0, y: 0, width: 190, height: 277 },
      children: [
        {
          id: "logo",
          kind: "image",
          assetId: "logo",
          frame: { x: 0, y: 0, width: 40, height: 20 },
        },
      ],
    },
    bindings: [],
    repeats: [],
    conditions: [],
    visibilities: [],
    losses: [],
    decisions: [],
    totals: [],
    assets: [{ id: "logo", mediaType: "image/png", dataBase64: PNG_BASE64 }],
  };
  const migrated = JSON.parse(wasm.migrate_report(JSON.stringify(v1)));
  check("migrate_report reports the migration", migrated.migrated === true);
  check(
    "migrate_report returns the legacy asset bytes",
    migrated.assets["assets/logo.png"] === PNG_BASE64
  );
  check(
    "migrate_report inlines the image path",
    migrated.ir.document.children[0].image.source === "assets/logo.png"
  );
  const legacyManifest = wasm.write_report(JSON.stringify(migrated.ir));
  const legacyPacked = wasm.pack_reportset(
    legacyManifest,
    JSON.stringify(migrated.assets)
  );
  const legacyLoaded = JSON.parse(wasm.load_bytes(legacyPacked));
  check(
    "legacy bytes survive pack/load",
    legacyLoaded.assets["assets/logo.png"] === PNG_BASE64
  );
  check(
    "v2 direct read returns an empty asset map",
    JSON.stringify(JSON.parse(wasm.migrate_report(legacyManifest)).assets) === "{}"
  );
}

// ── manifest preservation (rptz §3/§8) ──────────────────────────────────────
console.log("manifest preservation:");
{
  const parsed = JSON.parse(wasm.write_report(JSON.stringify(irMod.blankIr())));
  // Deliberately non-canonical: different key order, 4-space indentation and
  // surrounding blank lines. The container must preserve these exact bytes.
  const handFormatted = `\n\n${JSON.stringify(
    {
      document: parsed.document,
      fields: parsed.fields,
      pageSetup: parsed.pageSetup,
      meta: parsed.meta,
      layout: parsed.layout,
      schemaVersion: parsed.schemaVersion,
      dataSources: parsed.dataSources,
      totals: parsed.totals,
      losses: parsed.losses,
      decisions: parsed.decisions,
    },
    null,
    4
  )}\n\n`;
  const packed = wasm.pack_reportset(handFormatted, "{}");
  const entries = JSON.parse(wasm.unpack_container(packed));
  check(
    "hand-formatted v2 manifest preserved byte-for-byte",
    Buffer.from(entries[0].dataBase64, "base64").toString("utf8") === handFormatted
  );
  const loaded = JSON.parse(wasm.load_bytes(packed));
  check(
    "load_bytes returns the same hand-formatted text",
    loaded.manifest === handFormatted
  );
}

// ── pack / unpack / load_bytes ───────────────────────────────────────────────
console.log("sealed container:");
const blank = irMod.blankIr();
blank.meta.name = "Sealed fixture";
blank.document.children.push({
  id: "logo",
  kind: "image",
  label: "Company Logo.PNG",
  image: { source: "assets/logo.png", fit: "contain" },
  frame: { x: 0, y: 0, width: 40, height: 20 },
});
const manifest = wasm.write_report(JSON.stringify(blank));
const filesJson = JSON.stringify({
  "sample-data.json": Buffer.from('{"customer":{"name":"Ada"}}', "utf8").toString("base64"),
  "assets/logo.png": PNG_BASE64,
  "loss-ledger.md": Buffer.from("never packed", "utf8").toString("base64"),
});
const packed = wasm.pack_reportset(manifest, filesJson);
check("pack_reportset returns bytes", packed instanceof Uint8Array && packed.length > 0);
check("probe_container accepts the packed bytes", wasm.probe_container(packed) === true);
check("probe_container rejects garbage", wasm.probe_container(new Uint8Array([1, 2, 3])) === false);

const entries = JSON.parse(wasm.unpack_container(packed));
check(
  "entry order: manifest, sample-data, assets",
  eq(
    entries.map((entry) => entry.name),
    ["report.rpts", "sample-data.json", "assets/logo.png"]
  )
);
check(
  "manifest is byte-exact",
  Buffer.from(entries[0].dataBase64, "base64").toString("utf8") === manifest
);
check(
  "loss-ledger.md is never packed",
  !entries.some((entry) => entry.name === "loss-ledger.md")
);

const loaded = JSON.parse(wasm.load_bytes(packed));
check("load_bytes manifest is exact", loaded.manifest === manifest);
check("load_bytes assets", loaded.assets["assets/logo.png"] === PNG_BASE64);
check("load_bytes sampleData", loaded.sampleData.customer.name === "Ada");

let missingLoud = false;
try {
  wasm.pack_reportset(
    manifest,
    JSON.stringify({ "sample-data.json": filesJson ? JSON.parse(filesJson)["sample-data.json"] : "" })
  );
} catch (err) {
  missingLoud = String(err).includes("assets/logo.png");
}
check("missing asset fails with the path list", missingLoud);

let corruptRejected = false;
{
  const corrupt = new Uint8Array(packed);
  corrupt[corrupt.length - 1] ^= 0xff;
  try {
    wasm.load_bytes(corrupt);
  } catch {
    corruptRejected = true;
  }
}
check("corrupt container rejected loudly", corruptRejected);

let futureRejected = false;
{
  const future = new Uint8Array(packed);
  future[4] = 2;
  future[5] = 0;
  try {
    wasm.load_bytes(future);
  } catch (err) {
    futureRejected = String(err).includes("containerVersion");
  }
}
check("future containerVersion rejected loudly", futureRejected);

// ── image normalizers ────────────────────────────────────────────────────────
console.log("image normalizers:");
const dataUri = `data:image/png;base64,${PNG_BASE64}`;
const images = irMod.blankIr();
images.document.children.push(
  {
    id: "logo-a",
    kind: "image",
    label: "Company Logo.PNG",
    image: { source: dataUri },
    frame: { x: 0, y: 0, width: 40, height: 20 },
  },
  {
    id: "logo-b",
    kind: "image",
    label: "another-name.png",
    image: { source: dataUri },
    frame: { x: 0, y: 30, width: 40, height: 20 },
  },
  {
    id: "anonymous",
    kind: "image",
    image: { source: dataUri },
    frame: { x: 0, y: 60, width: 40, height: 20 },
  }
);
const externalized = JSON.parse(wasm.externalize_images(JSON.stringify(images)));
const externalPaths = Object.keys(externalized.files);
check(
  "externalize uses the label name",
  externalPaths.includes("assets/company-logo.png")
);
check(
  "externalize dedups by content (one file, first name wins)",
  externalPaths.length === 1 && externalized.files["assets/company-logo.png"] === PNG_BASE64
);
check(
  "both image nodes share the external path",
  externalized.ir.document.children.find((node) => node.id === "logo-a").image.source ===
    externalized.ir.document.children.find((node) => node.id === "logo-b").image.source
);

const anonymous = irMod.blankIr();
anonymous.document.children.push({
  id: "anonymous",
  kind: "image",
  image: { source: dataUri },
  frame: { x: 0, y: 0, width: 40, height: 20 },
});
const anonymousExternal = JSON.parse(wasm.externalize_images(JSON.stringify(anonymous)));
check(
  "externalize falls back to assets/img-<12hex>.<ext>",
  /^assets\/img-[0-9a-f]{12}\.png$/.test(Object.keys(anonymousExternal.files)[0])
);

const embedded = JSON.parse(
  wasm.embed_images(JSON.stringify(externalized.ir), JSON.stringify(externalized.files))
);
check("embed_images counts embedded images", embedded.embedded === 3);
check(
  "embed_images round-trips to a data URI",
  embedded.ir.document.children.find((node) => node.id === "logo-a").image.source.startsWith(
    "data:image/png;base64,"
  )
);
const missingEmbed = JSON.parse(
  wasm.embed_images(JSON.stringify(externalized.ir), JSON.stringify({}))
);
check(
  "embed_images reports missing files",
  eq(missingEmbed.missing, ["assets/company-logo.png"])
);
const unsupportedIr = irMod.blankIr();
unsupportedIr.document.children.push({
  id: "bad",
  kind: "image",
  image: { source: "assets/bad.bin" },
  frame: { x: 0, y: 0, width: 40, height: 20 },
});
const unsupported = JSON.parse(
  wasm.embed_images(
    JSON.stringify(unsupportedIr),
    JSON.stringify({ "assets/bad.bin": Buffer.from([1, 2, 3]).toString("base64") })
  )
);
check(
  "embed_images reports unsupported bytes",
  eq(unsupported.unsupported, ["assets/bad.bin"]) && unsupported.embedded === 0
);

// ── form transitions in a temp folder ───────────────────────────────────────
console.log("form transitions:");
const workspace = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-reportset-"));
try {
  const project = path.join(workspace, "orders");
  fs.mkdirSync(path.join(project, "assets"), { recursive: true });
  fs.writeFileSync(path.join(project, "orders.rpts"), manifest);
  fs.writeFileSync(path.join(project, "assets", "logo.png"), PNG_BYTES);
  fs.writeFileSync(path.join(project, "sample-data.json"), '{"customer":{"name":"Ada"}}\n');
  fs.writeFileSync(path.join(project, "loss-ledger.md"), "never packed\n");

  const readManifest = fs.readFileSync(path.join(project, "orders.rpts"), "utf8");
  const companions = JSON.stringify({
    "sample-data.json": fs
      .readFileSync(path.join(project, "sample-data.json"))
      .toString("base64"),
    "assets/logo.png": fs.readFileSync(path.join(project, "assets", "logo.png")).toString("base64"),
  });
  const sealed = wasm.pack_reportset(readManifest, companions);
  const sealedEntries = JSON.parse(wasm.unpack_container(sealed));
  check(
    "file → sealed packs only the reportset files",
    eq(
      sealedEntries.map((entry) => entry.name),
      ["report.rpts", "sample-data.json", "assets/logo.png"]
    )
  );
  check(
    "ledger stays out of the sealed file",
    !sealedEntries.some((entry) => entry.name === "loss-ledger.md")
  );

  const sealedPath = path.join(workspace, "orders.rptz");
  fs.writeFileSync(sealedPath, sealed);
  const fromDisk = JSON.parse(wasm.load_bytes(new Uint8Array(fs.readFileSync(sealedPath))));
  check("sealed save/load round-trip", fromDisk.manifest === readManifest);

  const unpacked = JSON.parse(wasm.unpack_container(new Uint8Array(fs.readFileSync(sealedPath))));
  const out = path.join(workspace, "unpacked");
  fs.mkdirSync(path.join(out, "assets"), { recursive: true });
  for (const entry of unpacked) {
    const name = entry.name === "report.rpts" ? "orders.rpts" : entry.name;
    const file = path.join(out, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, Buffer.from(entry.dataBase64, "base64"));
  }
  check(
    "unpack restores the container form",
    fs.readFileSync(path.join(out, "orders.rpts"), "utf8") === readManifest &&
      fs.readFileSync(path.join(out, "assets", "logo.png")).equals(PNG_BYTES)
  );

  const bareManifest = wasm.write_report(JSON.stringify(irMod.blankIr()));
  const manifestOnly = wasm.pack_reportset(bareManifest, "{}");
  const onlyEntries = JSON.parse(wasm.unpack_container(manifestOnly));
  check(
    "manifest-only entry set is the file form",
    onlyEntries.length === 1 && onlyEntries[0].name === "report.rpts"
  );
} finally {
  fs.rmSync(workspace, { recursive: true, force: true });
}

// ── workspace scan scalability: limits, truncation notice, lazy IR ───────────
async function testWorkspaceScan() {
  console.log("workspace scan scalability:");
  const scanTmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-workspace-scan-"));
  try {
    const scanEntry = path.join(scanTmp, "scan-entry.ts");
    fs.writeFileSync(
      scanEntry,
      `export { scanReportsetCandidates, scanReportsetCandidatesDetailed, scanReportsets, scanLimitFromEnv, scanTruncationNotice, DEFAULT_SCAN_LIMIT, SCAN_LIMIT_ENV } from ${JSON.stringify(
        path.join(extRoot, "src", "sidebar", "workspaceScan.ts")
      )};\n`,
      "utf8"
    );
    const scanBundle = path.join(scanTmp, "workspaceScan.cjs");
    await esbuild.build({
      entryPoints: [scanEntry],
      bundle: true,
      format: "cjs",
      platform: "node",
      outfile: scanBundle,
      logLevel: "silent",
      plugins: [
        {
          name: "scan-stubs",
          setup(build) {
            const stub = (filter, pathName) =>
              build.onResolve({ filter }, () => ({ path: pathName, namespace: "scan" }));
            stub(/^vscode$/, "vscode");
            stub(/^\.\.\/irStore$/, "irStore");
            stub(/^\.\.\/coreWasm$/, "coreWasm");
            stub(/^\.\.\/reportset$/, "reportset");
            stub(/^\.\.\/redaction$/, "redaction");
            build.onLoad({ filter: /.*/, namespace: "scan" }, (args) => {
              const sources = {
                vscode: `
function makeUri(fsPath) {
  return {
    fsPath,
    path: String(fsPath).split(String.fromCharCode(92)).join("/"),
    toString() { return "file:///" + String(fsPath).split(String.fromCharCode(92)).join("/"); },
  };
}
const Uri = {
  file: makeUri,
  joinPath(uri, ...parts) { return makeUri(require("node:path").join(uri.fsPath, ...parts)); },
};
const workspace = {
  get workspaceFolders() {
    return globalThis.__scanRoot ? [{ uri: globalThis.__scanRoot }] : undefined;
  },
  async findFiles(include, exclude, maxResults) {
    (globalThis.__scanFindCalls ??= []).push({ include, exclude, maxResults });
    const table = globalThis.__scanFindResults ?? {};
    return table[include] ?? [];
  },
};
const window = {
  async showWarningMessage(message) {
    (globalThis.__scanWarnings ??= []).push(message);
    return undefined;
  },
};
module.exports = { Uri, workspace, window };
`,
                irStore: `module.exports = { workspaceRoot: () => globalThis.__scanRoot };`,
                coreWasm: `
module.exports = {
  migrateReport(text) {
    globalThis.__scanMigrateCalls = (globalThis.__scanMigrateCalls ?? 0) + 1;
    return {
      ir: { schemaVersion: "2", meta: { name: "loaded" }, document: { kind: "section", children: [] } },
      warnings: [],
      migrated: false,
      assets: {},
    };
  },
  unpackContainer(bytes) {
    globalThis.__scanUnpackCalls = (globalThis.__scanUnpackCalls ?? 0) + 1;
    return [{ name: "report.rpts", dataBase64: Buffer.from("{}", "utf8").toString("base64") }];
  },
};
`,
                reportset: `
function makeUri(fsPath) {
  return {
    fsPath,
    path: String(fsPath).split(String.fromCharCode(92)).join("/"),
    toString() { return "file:///" + String(fsPath).split(String.fromCharCode(92)).join("/"); },
  };
}
function classifyReportsetUris(uris) {
  const out = [];
  for (const uri of uris) {
    const normalized = uri.fsPath.split(String.fromCharCode(92)).join("/");
    const name = normalized.split("/").pop();
    const dir = uri.fsPath.slice(0, uri.fsPath.length - name.length - 1);
    if (name.includes("bad")) {
      out.push({ id: name, form: "file", root: makeUri(dir), manifest: uri, error: "synthetic form error" });
    } else if (name.endsWith(".rptz")) {
      out.push({ id: name.slice(0, -5), form: "sealed", root: makeUri(dir), sealed: uri });
    } else if (name.endsWith(".rptstudio.json")) {
      out.push({ id: "legacy", form: "legacy", root: makeUri(dir), manifest: uri, legacy: true });
    } else {
      out.push({ id: name.replace(/\\.rpts$/, ""), form: "file", root: makeUri(dir), manifest: uri });
    }
  }
  return out;
}
function isWorkspaceRootReportset(ref, root) {
  return ref.root.fsPath === root.fsPath;
}
module.exports = { classifyReportsetUris, isWorkspaceRootReportset };
`,
                redaction: `module.exports = { redactForLog: (value) => value };`,
              };
              return { contents: sources[args.path] ?? "module.exports = {};", loader: "js" };
            });
          },
        },
      ],
    });
    const scan = require(scanBundle);
    const scanUri = (fsPath) => ({
      fsPath,
      path: fsPath.split("\\").join("/"),
      toString: () => `file:///${fsPath.split("\\").join("/")}`,
    });
    const scanWs = path.join(scanTmp, "ws");
    fs.mkdirSync(scanWs, { recursive: true });
    const ordersPath = path.join(scanWs, "orders.rpts");
    const badPath = path.join(scanWs, "bad.rpts");
    const sealedPath = path.join(scanWs, "sealed.rptz");
    fs.writeFileSync(ordersPath, "{}", "utf8");
    fs.writeFileSync(badPath, "{}", "utf8");
    fs.writeFileSync(sealedPath, Buffer.from([1, 2, 3]));

    check(
      "scan default limit is raised to 10000 and env override parses",
      scan.DEFAULT_SCAN_LIMIT === 10000 &&
        scan.scanLimitFromEnv({}) === 10000 &&
        scan.scanLimitFromEnv({ RPT_STUDIO_SCAN_LIMIT: "25000" }) === 25000 &&
        scan.scanLimitFromEnv({ RPT_STUDIO_SCAN_LIMIT: "bad" }) === 10000 &&
        scan.scanLimitFromEnv({ RPT_STUDIO_SCAN_LIMIT: "0" }) === 10000
    );
    check(
      "truncation notice names the limit and override env",
      scan.scanTruncationNotice([]) === undefined &&
        /rpts 3/.test(scan.scanTruncationNotice([{ kind: "rpts", limit: 3 }])) &&
        scan.scanTruncationNotice([{ kind: "rpts", limit: 3 }]).includes(scan.SCAN_LIMIT_ENV)
    );

    const prevLimit = process.env.RPT_STUDIO_SCAN_LIMIT;
    try {
      process.env.RPT_STUDIO_SCAN_LIMIT = "3";
      globalThis.__scanRoot = scanUri(scanWs);
      globalThis.__scanFindResults = {
        "**/*.rpts": [
          scanUri(path.join(scanWs, "a.rpts")),
          scanUri(path.join(scanWs, "b.rpts")),
          scanUri(path.join(scanWs, "c.rpts")),
        ],
        "**/*.rptz": [],
        "**/*.rptstudio.json": [],
      };
      globalThis.__scanFindCalls = [];
      globalThis.__scanWarnings = [];
      const truncatedScan = await scan.scanReportsetCandidatesDetailed();
      check(
        "findFiles uses the raised/env limit instead of the old 400 cap",
        globalThis.__scanFindCalls.length === 3 &&
          globalThis.__scanFindCalls.every((call) => call.maxResults === 3),
        JSON.stringify(globalThis.__scanFindCalls.map((call) => call.maxResults))
      );
      check(
        "reaching the limit is reported as truncated with an explicit warning",
        truncatedScan.candidates.length === 3 &&
          truncatedScan.truncated.some((entry) => entry.kind === "rpts" && entry.limit === 3) &&
          /result limit/.test(truncatedScan.notice ?? "") &&
          globalThis.__scanWarnings.length === 1 &&
          /rpts 3/.test(globalThis.__scanWarnings[0]),
        JSON.stringify({ truncated: truncatedScan.truncated, warnings: globalThis.__scanWarnings })
      );

      process.env.RPT_STUDIO_SCAN_LIMIT = "10";
      globalThis.__scanFindCalls = [];
      globalThis.__scanWarnings = [];
      const completeScan = await scan.scanReportsetCandidatesDetailed();
      check(
        "below the limit no truncation notice is raised",
        completeScan.candidates.length === 3 &&
          completeScan.truncated.length === 0 &&
          completeScan.notice === undefined &&
          globalThis.__scanWarnings.length === 0
      );

      delete process.env.RPT_STUDIO_SCAN_LIMIT;
      globalThis.__scanFindCalls = [];
      globalThis.__scanFindResults = {
        "**/*.rpts": [scanUri(ordersPath), scanUri(badPath)],
        "**/*.rptz": [],
        "**/*.rptstudio.json": [],
      };
      globalThis.__scanMigrateCalls = 0;
      const entries = await scan.scanReportsets();
      const orders = entries.find((entry) => entry.id === "orders");
      const bad = entries.find((entry) => entry.error);
      check(
        "scanReportsets does not load IR for every reportset eagerly",
        entries.length === 2 &&
          !!orders &&
          !!bad &&
          globalThis.__scanMigrateCalls === 0 &&
          globalThis.__scanFindCalls.every((call) => call.maxResults === 10000),
        JSON.stringify({ entries: entries.map((entry) => entry.id), calls: globalThis.__scanFindCalls })
      );
      const firstIr = orders.ir;
      check(
        "lazy IR loads on first access and caches",
        firstIr?.meta?.name === "loaded" &&
          globalThis.__scanMigrateCalls === 1 &&
          orders.ir === firstIr &&
          globalThis.__scanMigrateCalls === 1
      );
      check(
        "error candidates expose no IR and never trigger a load",
        bad.ir === undefined && globalThis.__scanMigrateCalls === 1
      );

      globalThis.__scanFindResults = {
        "**/*.rpts": [],
        "**/*.rptz": [scanUri(sealedPath)],
        "**/*.rptstudio.json": [],
      };
      globalThis.__scanUnpackCalls = 0;
      const sealedEntries = await scan.scanReportsets();
      check(
        "sealed reportset IR is unpacked lazily on access",
        sealedEntries.length === 1 &&
          globalThis.__scanUnpackCalls === 0 &&
          sealedEntries[0].ir?.meta?.name === "loaded" &&
          globalThis.__scanUnpackCalls === 1
      );
    } finally {
      if (prevLimit === undefined) {
        delete process.env.RPT_STUDIO_SCAN_LIMIT;
      } else {
        process.env.RPT_STUDIO_SCAN_LIMIT = prevLimit;
      }
      for (const key of [
        "__scanRoot",
        "__scanFindResults",
        "__scanFindCalls",
        "__scanWarnings",
        "__scanMigrateCalls",
        "__scanUnpackCalls",
      ]) {
        delete globalThis[key];
      }
    }
  } finally {
    fs.rmSync(scanTmp, { recursive: true, force: true });
  }
}

testWorkspaceScan().then(
  () => {
    if (failures > 0) {
      console.error(`\n${failures} check(s) failed.`);
      process.exit(1);
    }
    console.log("\nAll reportset checks passed.");
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);
