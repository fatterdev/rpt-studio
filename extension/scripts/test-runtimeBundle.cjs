// D020 / WP37: the offline runtime bundle — the local Paged.js asset, the
// sample/README copy (D018), the byte-direct verify path and the PDF page count.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");
const repoRoot = path.resolve(extRoot, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-bundle-"));

const shimPath = path.join(tmp, "vscode-shim.cjs");
fs.writeFileSync(
  shimPath,
  `globalThis.__rptBundleWrites = globalThis.__rptBundleWrites || [];
module.exports = {
  env: { language: "en" },
  Uri: { joinPath: (...parts) => ({ fsPath: parts.map((part) => part.fsPath ?? part).join("/") }) },
  workspace: { fs: {
    readFile: async () => { throw new Error("no fs in this test"); },
    writeFile: async (uri, bytes) => { globalThis.__rptBundleWrites.push({ path: uri.fsPath, bytes }); },
    createDirectory: async () => {},
  } },
};
`
);

const out = path.join(tmp, "runtimeBundle.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "runtimeBundle.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: out,
  logLevel: "silent",
  alias: { vscode: shimPath },
});
const bundle = require(out);

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const ir = JSON.parse(
  require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js")).migrate_report(
    fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
  )
).ir;
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));
const data = JSON.parse(runtimeWasm.sample_data(JSON.stringify(ir)));

console.log("assets:");
const paged = path.join(extRoot, "runtime", "dist", "paged.polyfill.js");
check("the local Paged.js polyfill exists", fs.existsSync(paged));
check("the polyfill is the real distribution", fs.existsSync(paged) && fs.statSync(paged).size > 100_000);
check(
  "the sample loads the local polyfill",
  bundle.SAMPLE_HTML(ir, data).includes('src="./paged.polyfill.js"')
);
check(
  "the sample has no remote script by default",
  !/<script[^>]+src=["']https?:/.test(bundle.SAMPLE_HTML(ir, data))
);
check(
  "an explicit CDN config is still possible",
  bundle.SAMPLE_HTML(ir, data, bundle.PAGEDJS_CDN).includes("cdn.jsdelivr.net")
);
check(
  "the sample fetches the bundle assets",
  bundle.SAMPLE_HTML(ir, data).includes('fetch("./assets.json")')
);
check(
  "the sample passes the assets option",
  bundle.SAMPLE_HTML(ir, data).includes("renderToHtml(template, data, { assets })")
);

console.log("readme:");
const readme = bundle.SAMPLE_README('["0","1","2"]');
check("the README names the local polyfill", readme.includes("paged.polyfill.js"));
check("the README names the bundle assets", readme.includes("assets.json"));
check("the README says the sample needs no network", readme.includes("no network access"));
check("the README carries the D018 strict semantics", readme.includes("structured error"));
check("the retired D014 phrase is gone", !readme.includes("degrade to visible placeholders"));
check("the README keeps the engine guarantee", readme.includes("No network calls from the engine"));

console.log("pdf page count:");
const fakePdf = Buffer.from(
  "%PDF-1.7\n1 0 obj << /Type /Pages /Count 2 >> endobj\n2 0 obj << /Type /Page >> endobj\n3 0 obj << /Type /Page >> endobj\n"
);
check("counts /Page and not /Pages", bundle.countPdfPages(fakePdf) === 2, String(bundle.countPdfPages(fakePdf)));
check("empty bytes count zero", bundle.countPdfPages(new Uint8Array()) === 0);

console.log("verify:");
const template = JSON.stringify(ir);
const sealedBytes = Buffer.from(
  runtimeWasm.pack_reportset(template, JSON.stringify({}))
);
const sealed = bundle.readRuntimeSealed({ fsPath: extRoot }, sealedBytes);
check("the sealed template carries the same manifest", sealed.manifest === template);
check("the sealed template carries its assets", typeof sealed.assets === "object" && sealed.assets !== null);
const result = bundle.verifyRuntimeTemplate({ fsPath: extRoot }, template, data);
check("the blank template renders HTML and PDF", result.ok === true, JSON.stringify(result.errors));
check("the PDF has at least one page", result.pages >= 1, String(result.pages));
check("the PDF has bytes", result.pdfBytes > 0, String(result.pdfBytes));
check("the HTML has bytes", result.htmlBytes > 0, String(result.htmlBytes));
let brokenThrew = false;
try {
  bundle.verifyRuntimeTemplate({ fsPath: extRoot }, "{ not a template", {});
} catch {
  brokenThrew = true;
}
check("a broken template fails loudly (the host catches it)", brokenThrew);

(async () => {
  console.log("bundle writer:");
  const fakeAssets = {
    glue: Buffer.from("glue"),
    wasm: Buffer.from("wasm"),
    pageTokens: Buffer.from("page-tokens"),
    pagedjs: Buffer.from("pagedjs"),
    versions: '["0","1","2"]',
    sampleData: data,
  };
  const files = await bundle.writeRuntimeBundle(
    { fsPath: "/out" },
    {
      ir,
      assets: fakeAssets,
      reportsetAssets: { "assets/logo.png": "AAAA" },
      sampleData: data,
      templateText: template,
      sealed: sealedBytes,
    }
  );
  const writes = globalThis.__rptBundleWrites ?? [];
  check("the writer reports nine files", files === 9, String(files));
  check("the writer emits assets.json", writes.some((write) => write.path.endsWith("/assets.json")));
  const assetsWrite = writes.find((write) => write.path.endsWith("/assets.json"));
  check(
    "assets.json carries the reportset bytes",
    !!assetsWrite &&
      JSON.parse(Buffer.from(assetsWrite.bytes).toString("utf8"))["assets/logo.png"] === "AAAA"
  );
})().then(() => {
  fs.rmSync(tmp, { recursive: true, force: true });
  if (failures > 0) {
    console.error(`\n${failures} failure(s)`);
    process.exit(1);
  }
  console.log("\nruntime bundle checks passed");
}).catch((err) => {
  console.error(err);
  process.exit(1);
});
