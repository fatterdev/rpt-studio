// Notification copy gate (D017 / WP30): workspace-relative paths, plain form
// names (no working/container/sealed jargon), and no command ids in prose.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-user-copy-"));
const bundle = path.join(tmp, "userCopy.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "userCopy.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const copy = await import(url.pathToFileURL(bundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const root = path.join(path.sep === "\\" ? "C:\\workspace" : "/workspace");
const inside = path.join(root, "orders", "orders.rpts");
const outside = path.join(path.sep === "\\" ? "C:\\elsewhere" : "/elsewhere", "orders.rpts");

check("relative path inside the workspace", copy.displayPath(inside, root) === "orders/orders.rpts", copy.displayPath(inside, root));
check("path outside the workspace stays absolute", copy.displayPath(outside, root) === outside);
check("no root → absolute path", copy.displayPath(inside, undefined) === inside);

const forbidden = ["working reportset", "container form", "sealed form", "canonical form", "schemaVersion", "rpt-studio."];
const texts = {
  formNameFile: copy.formName("file"),
  formNameContainer: copy.formName("container"),
  formNameSealed: copy.formName("sealed"),
  ambiguity: copy.ambiguityText("orders", inside, outside, root),
  migrated: copy.migratedText(),
  already: copy.alreadyFormText("orders", "sealed"),
  done: copy.convertDoneText("orders", "sealed", inside, root),
  remove: copy.removeSourcePrompt("orders", "container", inside, "orders.rptz", root),
  unpack: copy.unpackPrompt("orders", inside, false, root),
  promote: copy.promotePrompt("orders"),
  promoteAssets: copy.promoteForAssetsPrompt("orders"),
  sealedSample: copy.sealedSampleText("orders"),
  noReportset: copy.noReportsetText(),
  packaged: copy.packageDoneText(inside, 1234, root),
  ledger: copy.ledgerWrittenText(inside, root),
  normalizeFiles: copy.normalizeFilesText("orders", 2, true),
  normalizeEmbedded: copy.normalizeEmbeddedText(2, ["logo.png"], ["chart.emf"]),
};
for (const [name, text] of Object.entries(texts)) {
  const hit = forbidden.filter((word) => text.toLowerCase().includes(word.toLowerCase()));
  check(`${name}: no internal jargon or command ids`, hit.length === 0, hit.join(", "));
}

check("folder form is named as a folder", copy.formName("container").includes("folder"));
check("packed form is named as packed", copy.formName("sealed").includes("packed"));
check("ambiguity uses relative paths", texts.ambiguity.includes("orders/orders.rpts") && !texts.ambiguity.includes(root));
check("ambiguity offers no command id", !texts.ambiguity.includes("resolveReportsetAmbiguity"));
check("done copy uses the relative target", texts.done.includes("orders/orders.rpts"));
check("package copy uses the relative target", texts.packaged.includes("orders/orders.rpts") && texts.packaged.includes("1234 bytes"));
check("ledger copy uses the relative target", texts.ledger.includes("orders/orders.rpts"));
check("normalize copy says moved, not externalized", texts.normalizeFiles.includes("moved") && !texts.normalizeFiles.includes("externalized"));
check("embedded copy reports missing + unsupported", texts.normalizeEmbedded.includes("missing: logo.png") && texts.normalizeEmbedded.includes("unsupported: chart.emf"));

// ── Italian bundle (WP31) ────────────────────────────────────────────────────
copy.setUserCopyLocale("it-IT");
check("Italian folder form", copy.formName("container").includes("cartella"));
check("Italian packed form", copy.formName("sealed").includes("compattato"));
check(
  "Italian copy keeps workspace-relative paths",
  copy.convertDoneText("orders", "sealed", inside, root).includes("orders/orders.rpts")
);
check("Italian export action", copy.actionOpenFile() === "Apri file");
check(
  "Italian export copy names the count and target",
  copy.exportDoneText(3, path.join(root, "export", "handlebars"), root).includes("3 file") &&
    copy.exportDoneText(3, path.join(root, "export", "handlebars"), root).includes("export/handlebars")
);
check(
  "Italian PDF copy keeps the relative path",
  copy.pdfSavedText(inside, root).includes("orders/orders.rpts")
);
check(
  "Italian notifications keep no internal jargon",
  !copy.formName("container").includes("container") &&
    !copy.formName("sealed").includes("sealed")
);
copy.setUserCopyLocale("en-US");
check("locale switches back to English", copy.actionOpenFile() === "Open file");

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nuser copy checks passed");
