// D020 / WP33: the reportset asset operations — add (dedupe by hash, container
// write, sealed in-memory), remove, existing companions preserved, and the
// file form refusing external assets until promotion.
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
  return out;
}

const corePath = path.join(os.tmpdir(), "rpt-d020-reportset-assets-core.js");
esbuild.buildSync({
  stdin: {
    contents: 'export * from "./reportsetCore";',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "d020-assets-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: corePath,
  logLevel: "silent",
});
const core = require(corePath);
const nodeFs = require(bundle("reportsetNodeFs.ts", "rpt-d020-node-fs.js"));
const fsApi = nodeFs.nodeReportsetFs();

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG = Buffer.from(PNG_BASE64, "base64");
const OTHER_PNG = Buffer.concat([PNG, Buffer.from([0x00])]); // same magic, different hash
const THIRD_PNG = Buffer.concat([PNG, Buffer.from([0x01])]); // distinct payload

const ws = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-assets-")).replace(/\\/g, "/");

function refOf(form, id = "orders") {
  if (form === "container") {
    return {
      id,
      form,
      rootPath: `${ws}/${id}.rpts`,
      manifestPath: `${ws}/${id}.rpts/${id}.rpts`,
    };
  }
  if (form === "sealed") {
    return { id, form, rootPath: ws, sealedPath: `${ws}/${id}.rptz` };
  }
  return { id, form, rootPath: ws, manifestPath: `${ws}/${id}.rpts` };
}

const run = async () => {
  // ── container ─────────────────────────────────────────────────────────────
  console.log("container:");
  fs.mkdirSync(`${ws}/orders.rpts`, { recursive: true });
  const container = refOf("container");
  const existing = { "assets/keep-00000000.png": OTHER_PNG.toString("base64") };
  const added = await core.addAssetToReportsetCore(
    fsApi,
    container,
    existing,
    PNG,
    "Logo Final.png"
  );
  check("add reports created", added.created === true);
  check("add returns a content-addressed path", /^assets\/logo-final-[0-9a-f]{8}\.png$/.test(added.path), added.path);
  check("the map carries the new asset", added.assets[added.path] === PNG_BASE64);
  check(
    "existing assets are preserved",
    added.assets["assets/keep-00000000.png"] === OTHER_PNG.toString("base64")
  );
  check(
    "the file is written under the container",
    fs.existsSync(`${container.rootPath}/${added.path}`)
  );
  check(
    "the written bytes match",
    fs.readFileSync(`${container.rootPath}/${added.path}`).equals(PNG)
  );

  const again = await core.addAssetToReportsetCore(
    fsApi,
    container,
    added.assets,
    PNG,
    "another-name.png"
  );
  check("the same bytes dedupe to the same path", again.path === added.path);
  check("dedupe reports created=false", again.created === false);
  check(
    "dedupe does not add a second entry",
    Object.keys(again.assets).length === Object.keys(added.assets).length
  );

  const different = await core.addAssetToReportsetCore(
    fsApi,
    container,
    added.assets,
    THIRD_PNG,
    "Logo Final.png"
  );
  check("different bytes get a different path", different.path !== added.path);
  check("both files exist", fs.existsSync(`${container.rootPath}/${different.path}`));

  const removed = await core.removeAssetFromReportsetCore(
    fsApi,
    container,
    different.assets,
    different.path
  );
  check("remove drops the map entry", removed[different.path] === undefined);
  check("remove keeps the other entries", removed[added.path] === PNG_BASE64);
  check(
    "remove deletes the container file",
    !fs.existsSync(`${container.rootPath}/${different.path}`)
  );

  // ── sealed ────────────────────────────────────────────────────────────────
  console.log("sealed:");
  const sealed = refOf("sealed");
  const sealedAdded = await core.addAssetToReportsetCore(
    fsApi,
    sealed,
    {},
    PNG,
    "logo.png"
  );
  check("sealed add is in-memory only", sealedAdded.created === true);
  check(
    "sealed add writes no file",
    !fs.existsSync(`${ws}/${sealedAdded.path}`)
  );
  check("sealed map carries the bytes", sealedAdded.assets[sealedAdded.path] === PNG_BASE64);
  const sealedRemoved = await core.removeAssetFromReportsetCore(
    fsApi,
    sealed,
    sealedAdded.assets,
    sealedAdded.path
  );
  check("sealed remove drops the entry", sealedRemoved[sealedAdded.path] === undefined);

  // ── file form ─────────────────────────────────────────────────────────────
  console.log("file form:");
  const file = refOf("file");
  let refused;
  try {
    await core.addAssetToReportsetCore(fsApi, file, {}, PNG, "logo.png");
    refused = false;
  } catch (err) {
    refused = /promote/.test(err.message);
  }
  check("the file form refuses external assets (promotion required)", refused);

  // ── typed validation ──────────────────────────────────────────────────────
  console.log("validation:");
  let unsupported;
  try {
    await core.addAssetToReportsetCore(
      fsApi,
      container,
      {},
      Buffer.from("not an image", "utf8"),
      "notes.txt"
    );
    unsupported = false;
  } catch (err) {
    unsupported = err.code === "asset.encoding";
  }
  check("unsupported bytes are a typed asset.encoding error", unsupported);

  let oversized;
  try {
    await core.addAssetToReportsetCore(
      fsApi,
      container,
      {},
      Buffer.alloc(20 * 1024 * 1024 + 1),
      "huge.png"
    );
    oversized = false;
  } catch (err) {
    oversized = err.code === "asset.tooLarge";
  }
  check("oversized bytes are a typed asset.tooLarge error", oversized);

  fs.rmSync(ws, { recursive: true, force: true });
};

run()
  .then(() => {
    if (failures > 0) {
      console.error(`\n${failures} failure(s)`);
      process.exit(1);
    }
    console.log("\nreportset asset checks passed");
  })
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });
