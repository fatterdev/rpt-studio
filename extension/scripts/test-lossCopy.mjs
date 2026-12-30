// Loss copy gate (D017 / WP30): every catalog id in the closed LOSS-MAP has a
// plain-language title and explanation; statuses and OutOfScope reasons never
// leak internal vocabulary. The doc is the source of truth for the id list.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-loss-copy-"));
const bundle = path.join(tmp, "lossCopy.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "lossCopy.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const copy = await import(url.pathToFileURL(bundle).href);
const formBundle = path.join(tmp, "lossPatchForm.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "lossPatchForm.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: formBundle,
  logLevel: "silent",
});
const forms = await import(url.pathToFileURL(formBundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const lossMap = fs.readFileSync(path.join(repoRoot, "docs", "LOSS-MAP.md"), "utf8");
const ids = [...new Set([...lossMap.matchAll(/`(loss\.[a-z0-9.-]+)`/g)].map((m) => m[1]))].sort();
check("the catalog is not empty", ids.length >= 60, `${ids.length} ids`);

const missing = ids.filter((id) => !copy.LOSS_CATALOG_COPY[id]);
check(
  "every catalog id has plain-language copy",
  missing.length === 0,
  missing.join(", ")
);
const incomplete = ids.filter((id) => {
  const entry = copy.LOSS_CATALOG_COPY[id];
  return !entry || !entry.title?.trim() || !entry.explanation?.trim();
});
check("titles and explanations are non-empty", incomplete.length === 0, incomplete.join(", "));

const forbidden = ["outOfScope", "hostData", "fontLicense", "foreignRuntime", "nativeLibrary"];
const leaked = ids.flatMap((id) => {
  const entry = copy.LOSS_CATALOG_COPY[id];
  if (!entry) return [];
  const text = `${entry.title} ${entry.explanation}`;
  return forbidden.filter((word) => text.includes(word)).map((word) => `${id}:${word}`);
});
check("no internal status/reason tokens in the copy", leaked.length === 0, leaked.join(", "));

check("open reads as needs attention", copy.lossStatusLabel("open") === "Needs attention");
check("out of scope reads as not portable", copy.lossStatusLabel("outOfScope") === "Not portable");
check("status help explains both states", copy.lossStatusHelp("open").length > 20 && copy.lossStatusHelp("outOfScope").length > 20);

const hostDataEn = copy.lossOutOfScopeReason("hostData");
check("host data reason is plain", hostDataEn.includes("host application"));
check(
  "host data reason names the neutral data model",
  hostDataEn.includes("neutral data model") && hostDataEn.includes("runtime")
);
check("host data reason keeps the no-database boundary", hostDataEn.includes("never connects to a database"));
check(
  "host data reason accepts the importer message form",
  copy.lossOutOfScopeReason("hostData: connection stays with the host").includes("neutral data model")
);
check(
  "reason source prefers a valid message over a blank/legacy payload",
  copy.lossOutOfScopeReasonSource({ message: "hostData: connection", payload: "" }) ===
    "hostData: connection" &&
    copy.lossOutOfScopeReasonSource({ payload: "hostData" }) === "hostData" &&
    copy.lossOutOfScopeReasonSource({ message: "hostData: connection", payload: "other" }) ===
      "hostData: connection"
);
check("font reason is plain", copy.lossOutOfScopeReason("fontLicense").includes("licensing"));
check("foreign runtime reason is plain", copy.lossOutOfScopeReason("foreignRuntime").includes(".NET"));
check("native library reason is plain", copy.lossOutOfScopeReason("nativeLibrary").includes("native library"));
check("unknown reason falls back to the generic text", copy.lossOutOfScopeReason(undefined).includes("cannot be represented"));

check(
  "provenance names the source and the importer",
  copy.lossProvenance({ sourceRef: "Chart1" }, "rdl") === 'From "Chart1" in the rdl report'
);
check(
  "provenance without a source still names the origin",
  copy.lossProvenance({ sourceRef: "" }, undefined) === "From the imported report"
);

check("pending decision copy", copy.decisionStateLabel("pending") === "Waiting for the next import");
check("applied decision copy", copy.decisionStateLabel("applied") === "Applied");
check("orphan decision copy", copy.decisionStateLabel("orphan") === "No longer matches");

// ── Italian content pass (WP31) ─────────────────────────────────────────────
const itIds = Object.keys(copy.LOSS_CATALOG_COPY_IT ?? {});
check("Italian catalog mirrors the English ids", itIds.length === ids.length && ids.every((id) => itIds.includes(id)), `${itIds.length}/${ids.length}`);
check(
  "every Italian catalog entry is complete",
  ids.every((id) => {
    const entry = copy.LOSS_CATALOG_COPY_IT[id];
    return !!entry && entry.title.trim() !== "" && entry.explanation.trim() !== "";
  })
);
check(
  "Italian catalog copy is actually translated",
  copy.lossCatalogCopy("loss.kind.chart", "it").title !== copy.lossCatalogCopy("loss.kind.chart", "en").title
);
check("Italian status label", copy.lossStatusLabel("open", "it") === "Da controllare");
const hostDataIt = copy.lossOutOfScopeReason("hostData", "it");
check(
  "Italian out-of-scope reason",
  hostDataIt.includes("database") && hostDataIt.includes("modello dati neutro")
);
check("Italian provenance", copy.lossProvenance({ sourceRef: "Chart1" }, "rdl", "it") === 'Da "Chart1" nel report rdl');
check("Italian decision state", copy.decisionStateLabel("orphan", "it") === "Non corrisponde più");

for (const kind of ["binding", "filter", "visibility", "chart", "crosstab", "barcode", "format", "param", "groupKey"]) {
  const en = forms.lossFormDef(kind, "en");
  const it = forms.lossFormDef(kind, "it");
  check(`form ${kind}: English and Italian exist`, !!en && !!it);
  check(`form ${kind}: title is translated`, !!en && !!it && en.title !== it.title);
  check(
    `form ${kind}: every field is translated`,
    !!en && !!it && en.fields.length === it.fields.length && en.fields.every((field, index) => field.key === it.fields[index].key && field.label !== it.fields[index].label)
  );
}
check("the Italian chart options are translated", forms.lossFormDef("chart", "it").fields.find((f) => f.key === "kind").options[0].label !== forms.lossFormDef("chart", "en").fields.find((f) => f.key === "kind").options[0].label);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nloss copy checks passed");
