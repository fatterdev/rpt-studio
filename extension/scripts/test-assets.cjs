// D020 / WP33: the pure image asset rules — magic-byte sniffing, the
// content-addressed name (`assets/<slug>-<hash8>.<ext>`), the size limit, the
// PDF-encodability split, the picker list and the missing-source scan.
const fs = require("fs");
const os = require("os");
const path = require("path");
const crypto = require("crypto");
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

const assets = bundle("assets.ts", "rpt-d020-assets.js");

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG = Buffer.from(PNG_BASE64, "base64");
const JPEG = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46]);
const GIF = Buffer.from("GIF89a\x01\x00\x01\x00", "latin1");
const WEBP = Buffer.concat([
  Buffer.from("RIFF", "latin1"),
  Buffer.from([0x1a, 0x00, 0x00, 0x00]),
  Buffer.from("WEBPVP8 ", "latin1"),
  Buffer.from([0x00, 0x00, 0x00, 0x00]),
]);
const BMP = Buffer.from("BM\x3a\x00\x00\x00\x00\x00\x00\x00", "latin1");
const SVG = Buffer.from(
  '<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>',
  "utf8"
);
const TEXT = Buffer.from("this is not an image", "utf8");

// ── sniffing ────────────────────────────────────────────────────────────────
console.log("asset sniffing:");
check("png", assets.sniffImage(PNG)?.format === "png");
check("jpeg", assets.sniffImage(JPEG)?.format === "jpeg");
check("gif", assets.sniffImage(GIF)?.format === "gif");
check("webp", assets.sniffImage(WEBP)?.format === "webp");
check("bmp", assets.sniffImage(BMP)?.format === "bmp");
check("svg (xml declaration)", assets.sniffImage(SVG)?.format === "svg");
check(
  "svg (utf-8 BOM + whitespace)",
  assets.sniffImage(
    Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from("  <svg/>", "utf8")])
  )?.format === "svg"
);
check("text is not an image", assets.sniffImage(TEXT) === undefined);
check("empty bytes are not an image", assets.sniffImage(Buffer.alloc(0)) === undefined);
check("png mime", assets.sniffImage(PNG)?.mime === "image/png");
check("jpeg extension", assets.sniffImage(JPEG)?.extension === "jpg");

// ── naming + hashing ────────────────────────────────────────────────────────
console.log("asset naming:");
const hash8 = crypto.createHash("sha256").update(PNG).digest("hex").slice(0, 8);
const name = assets.assetFileName("Logo Final.png", PNG);
check("name is under assets/", name.startsWith("assets/"), name);
check("name carries the slug + hash8", name === `assets/logo-final-${hash8}.png`, name);
check(
  "the extension comes from the sniffed format, not the input name",
  assets.assetFileName("picture.bin", PNG).endsWith(".png")
);
check(
  "the slug is lowercased and hyphenated",
  assets.assetFileName("My  Logo (final)!!.PNG", PNG).includes("assets/my-logo-final-")
);
check(
  "an empty slug falls back to image",
  assets.assetFileName("!!!.png", PNG).startsWith("assets/image-")
);
check(
  "path separators in the original name are stripped",
  assets.assetFileName("C:\\tmp\\logo.png", PNG).startsWith("assets/logo-")
);
check("sha256Hex matches node crypto", assets.sha256Hex(PNG) === crypto.createHash("sha256").update(PNG).digest("hex"));
check("assetHash decodes base64", assets.assetHash(PNG_BASE64) === assets.sha256Hex(PNG));
check("assetDisplayName", assets.assetDisplayName("assets/logo-1a2b3c4d.png") === "logo-1a2b3c4d.png");

// ── validation limits ───────────────────────────────────────────────────────
console.log("asset limits:");
check("the limit is 20 MiB", assets.MAX_ASSET_BYTES === 20 * 1024 * 1024);
try {
  assets.validateAsset("ok.png", PNG);
  check("a valid image passes", true);
} catch {
  check("a valid image passes", false);
}
try {
  assets.validateAsset("huge.png", Buffer.alloc(assets.MAX_ASSET_BYTES + 1));
  check("an oversized file is refused", false);
} catch (err) {
  check("an oversized file is refused", err.code === "asset.tooLarge", err.code);
}
try {
  assets.validateAsset("notes.txt", TEXT);
  check("an unsupported file is refused", false);
} catch (err) {
  check("an unsupported file is refused", err.code === "asset.encoding", err.code);
}
check(
  "the typed error carries a human message",
  (() => {
    try {
      assets.validateAsset("notes.txt", TEXT);
      return false;
    } catch (err) {
      return err.message.includes("not a supported image");
    }
  })()
);

// ── PDF safety ──────────────────────────────────────────────────────────────
console.log("pdf safety:");
check("png is pdf-safe", assets.isPdfSafeFormat("png"));
check("jpeg is pdf-safe", assets.isPdfSafeFormat("jpeg"));
check("bmp is pdf-safe", assets.isPdfSafeFormat("bmp"));
check("gif is not pdf-safe", !assets.isPdfSafeFormat("gif"));
check("webp is not pdf-safe", !assets.isPdfSafeFormat("webp"));
check("svg is not pdf-safe", !assets.isPdfSafeFormat("svg"));

// ── picker list ─────────────────────────────────────────────────────────────
console.log("picker list:");
const choices = assets.assetChoices({
  "assets/logo-aaaaaaaa.png": PNG_BASE64,
  "assets/anim-bbbbbbbb.gif": GIF.toString("base64"),
  "assets/readme.txt": TEXT.toString("base64"),
});
check("only images are listed", choices.length === 2, JSON.stringify(choices.map((c) => c.path)));
check("the list is sorted by path", choices[0].path < choices[1].path);
const pngChoice = choices.find((choice) => choice.path.endsWith(".png"));
check("small images carry a thumbnail", pngChoice?.thumbnail?.startsWith("data:image/png;base64,"));
check("gif is flagged as not pdf-safe", choices.some((c) => c.path.endsWith(".gif") && !c.pdfSafe));
check(
  "a large payload omits the thumbnail",
  assets.assetChoices({ "assets/big-cccccccc.png": PNG_BASE64 }, 8)[0].thumbnail === undefined
);
check("human size bytes", assets.formatBytes(512) === "512 B");
check("human size KB", assets.formatBytes(4096) === "4.0 KB");
check("human size MB", assets.formatBytes(3 * 1024 * 1024) === "3.0 MB");

// ── IR scans ────────────────────────────────────────────────────────────────
console.log("ir scans:");
const ir = {
  document: {
    kind: "section",
    children: [
      { id: "logo", kind: "image", image: { source: "assets/logo.png" } },
      { id: "again", kind: "image", image: { source: "assets/logo.png" } },
      { id: "gone", kind: "image", image: { source: "assets/gone.png" } },
      { id: "inline", kind: "image", image: { source: "data:image/png;base64,AAAA" } },
      { id: "empty", kind: "image" },
    ],
  },
};
check(
  "referenced node ids",
  JSON.stringify(assets.imageNodeIdsForSource(ir, "assets/logo.png")) ===
    JSON.stringify(["logo", "again"])
);
check(
  "missing paths exclude data: URIs and empty placements",
  JSON.stringify(assets.missingAssetPaths(ir, { "assets/logo.png": PNG_BASE64 })) ===
    JSON.stringify(["assets/gone.png"])
);
check(
  "all present has no missing paths",
  assets.missingAssetPaths(ir, {
    "assets/logo.png": PNG_BASE64,
    "assets/gone.png": PNG_BASE64,
  }).length === 0
);

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nasset checks passed");
