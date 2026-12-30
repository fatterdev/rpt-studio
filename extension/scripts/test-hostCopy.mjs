// Host copy gate (D017 / WP31 content pass): every host notification/QuickPick
// key has English + Italian, interpolation works, and English is the default.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-host-copy-"));

function load(entry, name) {
  const outfile = path.join(tmp, `${name}.cjs`);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(outfile).href);
}

const host = await load("src/hostCopy.ts", "hostCopy");
const i18n = await load("src/i18n.ts", "i18n");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const keys = Object.keys(host.HOST_COPY);
check("host copy has a substantial catalog", keys.length >= 100, `${keys.length}`);
check("every host key has both languages", i18n.catalogGaps(host.HOST_COPY).length === 0, i18n.catalogGaps(host.HOST_COPY).join(", "));
check("no empty host translations", Object.values(host.HOST_COPY).every((entry) => entry.en.trim() && entry.it.trim()));

host.setHostCopyLocale("en-US");
check("English is the default", host.tHost("openFolderFirst") === "rpt-studio: open a folder first.");
host.setHostCopyLocale("it-IT");
check("Italian host copy", host.tHost("openFolderFirst") === "rpt-studio: apri prima una cartella.");
check(
  "Italian layout preset copy",
  host.tHost("layoutAuthorLabel") === "Autore" &&
    host.tHost("layoutImportLabel") === "Importa e migra" &&
    host.tHost("layoutDataLabel") === "Dati" &&
    host.tHost("layoutAllLabel") === "Tutto"
);
host.setHostCopyLocale("en-US");
check(
  "English layout preset copy",
  host.tHost("layoutAuthorLabel") === "Author" &&
    host.tHost("layoutImportLabel") === "Import-Migrate" &&
    host.tHost("layoutDataLabel") === "Data" &&
    host.tHost("layoutAllLabel") === "All" &&
    host.tHost("layoutCurrent") === "current"
);
host.setHostCopyLocale("it-IT");
check("interpolation works", host.tHost("errorPrefixed", { message: "boom" }) === "rpt-studio: boom");
check("unknown locale falls back to English", (host.setHostCopyLocale("de-DE"), host.tHost("openFolderFirst").startsWith("rpt-studio: open a folder")));
check("Italian is restored for the next checks", (host.setHostCopyLocale("it"), host.tHost("openFolderFirst").includes("cartella")));

const mappingKeys = [
  "mapToDataModelNoDesigner",
  "mapToDataModelPickTarget",
  "mapToDataModelImportOption",
  "mapToDataModelImportDescription",
  "mapToDataModelInvalidSource",
  "mapToDataModelSummaryComplete",
  "mapToDataModelSummaryPartial",
  "mapToDataModelSummaryBlocked",
  "actionApplyMapping",
  "actionApplyPartialMapping",
  "undoMapToDataModel",
  "mapToDataModelDone",
  "mapToDataModelFailed",
  "mapToDataModelSaveFailed",
  "mapToDataModelModelDirInvalid",
];
check(
  "mapping copy has both languages",
  mappingKeys.every(
    (key) =>
      typeof host.HOST_COPY[key]?.en === "string" &&
      typeof host.HOST_COPY[key]?.it === "string" &&
      host.HOST_COPY[key].en.trim() !== "" &&
      host.HOST_COPY[key].it.trim() !== ""
  )
);
check(
  "mapping copy is translated",
  mappingKeys.every((key) => host.HOST_COPY[key].en !== host.HOST_COPY[key].it)
);
host.setHostCopyLocale("en-US");
const mappingSummary = host.tHost("mapToDataModelSummaryPartial", {
  mappedTables: 2,
  mappedFields: 5,
  unmappedSources: 1,
  unmappedFields: 3,
  ambiguous: 1,
  warnings: 2,
});
check(
  "mapping summary interpolation",
  mappingSummary.includes("2 table(s) and 5 field(s)") &&
    mappingSummary.includes("1 unmapped table(s)") &&
    mappingSummary.includes("2 warning(s)")
);

const projectKeys = [
  "modelRefProblems",
  "modelRefProblemsShort",
  "projectSampleInvalid",
  "batchProjectCreated",
];
check(
  "project model copy has both languages and is translated",
  projectKeys.every(
    (key) =>
      typeof host.HOST_COPY[key]?.en === "string" &&
      typeof host.HOST_COPY[key]?.it === "string" &&
      host.HOST_COPY[key].en.trim() !== "" &&
      host.HOST_COPY[key].it.trim() !== "" &&
      host.HOST_COPY[key].en !== host.HOST_COPY[key].it
  )
);
host.setHostCopyLocale("en-US");
const projectProblems = host.tHost("modelRefProblems", {
  reportset: "orders",
  count: 2,
  message: "modelRef missing",
});
check(
  "project model problem interpolation",
  projectProblems.includes("orders") &&
    projectProblems.includes("2") &&
    projectProblems.includes("modelRef missing")
);

const formulaKeys = [
  "formulaNoDesigner",
  "formulaNoExpressions",
  "formulaPickPlaceholder",
  "formulaRunSuffix",
  "formulaEditPrompt",
  "formulaEditPlaceholder",
  "formulaEmptyError",
  "formulaLangError",
  "formulaCompileError",
  "formulaInvalidSource",
  "formulaUnresolvedWarning",
  "formulaNoBinding",
  "formulaNodeNotFound",
  "formulaLangUnsupported",
  "undoEditFormula",
];
check(
  "formulas host copy has both languages",
  formulaKeys.every(
    (key) =>
      typeof host.HOST_COPY[key]?.en === "string" &&
      typeof host.HOST_COPY[key]?.it === "string" &&
      host.HOST_COPY[key].en.trim() !== "" &&
      host.HOST_COPY[key].it.trim() !== ""
  )
);
check(
  "formulas host copy is translated",
  formulaKeys.every((key) => host.HOST_COPY[key].en !== host.HOST_COPY[key].it)
);
host.setHostCopyLocale("en-US");
check(
  "formulas edit copy interpolates",
  host.tHost("formulaEditPrompt", { node: "n1" }).includes("n1") &&
    host.tHost("formulaCompileError", { message: "boom" }).includes("boom") &&
    host.tHost("formulaUnresolvedWarning", { path: "@Total" }).includes("@Total") &&
    host.tHost("formulaNodeNotFound", { nodeId: "n7" }).includes("n7")
);
check(
  "formulas unresolved warning points to Losses and Problems",
  host.tHost("formulaUnresolvedWarning", { path: "@Total" }).includes(
    "Losses and Problems"
  )
);
host.setHostCopyLocale("it-IT");
check(
  "formulas unresolved warning is Italian",
  host.tHost("formulaUnresolvedWarning", { path: "@Total" }).includes(
    "Perdite e Problemi"
  )
);

console.log(failed === 0 ? "\nHOST COPY GREEN" : `\nHOST COPY: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
