// W4 host integration — pure helpers of the `rpt-studio.mapToDataModel`
// command: plan counts/outcome/confirmation text (EN + IT) and safe mapping
// file ids, plus the shared data-model file helpers. The VS Code host flow is
// exercised through the bundled module with a minimal `vscode` stub; no host
// is started here.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-mapping-command-"));
const bundle = path.join(tmp, "mappingCommand.mjs");
const hostBundle = path.join(tmp, "hostCopy.mjs");
const vscodeStub = path.join(tmp, "vscode-stub.mjs");
fs.writeFileSync(vscodeStub, "export {};\n", "utf8");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "mappingCommand.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
  alias: { vscode: vscodeStub },
});
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "hostCopy.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: hostBundle,
  logLevel: "silent",
});

const mod = await import(url.pathToFileURL(bundle).href);
const host = await import(url.pathToFileURL(hostBundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed += 1;
};

// ── safe ids and mapping file names ─────────────────────────────────────────
check(
  "mappingModelId prefers the target source id",
  mod.mappingModelId("DataSetDeckReport", "DeckRoot") === "DataSetDeckReport"
);
check(
  "mappingModelId falls back to the model root name",
  mod.mappingModelId("", "DeckRoot") === "DeckRoot"
);
check(
  "mappingModelId sanitizes unsafe characters",
  /^[A-Za-z0-9_-]+$/.test(mod.mappingModelId("bad id/../x", "DeckRoot")) &&
    mod.mappingModelId("bad id/../x", "DeckRoot") === "bad-id-x",
  mod.mappingModelId("bad id/../x", "DeckRoot")
);
check(
  "mappingModelId never returns an empty id",
  mod.mappingModelId("!!!", "???") === "model",
  mod.mappingModelId("!!!", "???")
);
check(
  "mappingFileName is <safe id>.mapping.json",
  mod.mappingFileName("DataSetDeckReport") === "DataSetDeckReport.mapping.json" &&
    mod.mappingFileName("../evil") === "evil.mapping.json",
  mod.mappingFileName("../evil")
);

// ── shared data-model file helpers ──────────────────────────────────────────
check(
  "modelFormatFor recognizes xsd/xml/csv/tsv/json schema",
  mod.modelFormatFor("deck.xsd", new Uint8Array())?.format === "xsd" &&
    mod.modelFormatFor("deck.xml", new Uint8Array())?.format === "xml" &&
    mod.modelFormatFor("deck.csv", new Uint8Array())?.format === "csv" &&
    mod.modelFormatFor("deck.tsv", new Uint8Array())?.kind === "csv" &&
    mod.modelFormatFor("deck.schema.json", new Uint8Array())?.format === "json-schema" &&
    mod.modelFormatFor("deck.txt", new Uint8Array()) === undefined
);
check(
  "sourceIdFromName derives a safe source id",
  mod.sourceIdFromName("orders.schema.json") === "orders" &&
    mod.sourceIdFromName("deck data.xsd") === "deck-data" &&
    mod.sourceIdFromName("???.json") === "data"
);

// ── plan summary / outcome / applicability ──────────────────────────────────
const basePlan = {
  targetSourceId: "Target",
  targetModelId: "Target",
  targetModel: {
    version: 1,
    root: {
      name: "Target",
      kind: "object",
      children: [
        {
          name: "Rows",
          kind: "array",
          item: { name: "Rows", kind: "object", children: [{ name: "Id", kind: "number" }] },
        },
      ],
    },
  },
  ok: true,
  complete: true,
  tables: [{}, {}],
  fields: [{}, {}, {}, {}, {}],
  tableMap: {},
  fieldMap: {},
  unmappedSources: [],
  unmappedFields: [],
  ambiguous: [],
  warnings: [],
  errors: [],
  legacyModels: [],
  legacyTables: [],
  targetSourceKind: "dataset",
  targetSourceDescription: "",
  removedLegacySourceIds: [],
  retainedLegacySourceIds: [],
};
const completePlan = { ...basePlan };
const partialPlan = {
  ...basePlan,
  complete: false,
  unmappedSources: [{ legacyTableKey: "Legacy" }],
  unmappedFields: [{}, {}, {}],
  ambiguous: [{ kind: "table" }],
  warnings: [{ code: "w" }, { code: "w2" }],
  retainedLegacySourceIds: ["Legacy"],
};
const blockedPlan = {
  ...basePlan,
  ok: false,
  complete: false,
  warnings: [{ code: "w" }],
  ambiguous: [{ kind: "field" }],
  errors: [
    { code: "e1", severity: "error", message: "boom" },
    { code: "e2", severity: "error", message: "bang" },
  ],
};

check(
  "mappingPlanCounts reports mapped/unmapped/ambiguous/warnings/errors",
  JSON.stringify(mod.mappingPlanCounts(partialPlan)) ===
    JSON.stringify({
      mappedTables: 2,
      mappedFields: 5,
      unmappedSources: 1,
      unmappedFields: 3,
      ambiguous: 1,
      warnings: 2,
      errors: 0,
    }),
  JSON.stringify(mod.mappingPlanCounts(partialPlan))
);
check(
  "mappingPlanOutcome distinguishes complete/partial/blocked",
  mod.mappingPlanOutcome(completePlan) === "complete" &&
    mod.mappingPlanOutcome(partialPlan) === "partial" &&
    mod.mappingPlanOutcome(blockedPlan) === "blocked"
);
check(
  "mappingPlanCanApply allows partial but never blocked",
  mod.mappingPlanCanApply(completePlan) === true &&
    mod.mappingPlanCanApply(partialPlan) === true &&
    mod.mappingPlanCanApply(blockedPlan) === false
);

host.setHostCopyLocale("en-US");
const completeEn = mod.mappingSummaryText(completePlan, host.tHost);
const partialEn = mod.mappingSummaryText(partialPlan, host.tHost);
const blockedEn = mod.mappingSummaryText(blockedPlan, host.tHost);
check(
  "complete summary (EN) carries counts",
  completeEn.includes("mapping complete") &&
    completeEn.includes("2 table(s)") &&
    completeEn.includes("5 field(s)") &&
    completeEn.includes("Apply the mapping?"),
  completeEn
);
check(
  "partial summary (EN) carries counts and partial action",
  partialEn.includes("partial") &&
    partialEn.includes("1 unmapped table(s)") &&
    partialEn.includes("3 unmapped field(s)") &&
    partialEn.includes("1 ambiguous") &&
    partialEn.includes("2 warning(s)") &&
    partialEn.includes("Apply the partial mapping?"),
  partialEn
);
check(
  "blocked summary (EN) carries errors and detail",
  blockedEn.includes("blocked by 2 error(s)") &&
    blockedEn.includes("boom; bang") &&
    blockedEn.includes("1 ambiguous") &&
    blockedEn.includes("1 warning(s)"),
  blockedEn
);

host.setHostCopyLocale("it-IT");
const completeIt = mod.mappingSummaryText(completePlan, host.tHost);
const partialIt = mod.mappingSummaryText(partialPlan, host.tHost);
const blockedIt = mod.mappingSummaryText(blockedPlan, host.tHost);
check(
  "summaries are localized in Italian",
  completeIt.includes("mappatura completa") &&
    partialIt.includes("mappatura parziale") &&
    blockedIt.includes("mappatura bloccata da 2 errore/i") &&
    completeIt.includes("2 tabella/e") &&
    partialIt.includes("3 campo/i non mappati"),
  `${completeIt} | ${partialIt} | ${blockedIt}`
);

console.log(failed === 0 ? "\nMAPPING COMMAND GREEN" : `\nMAPPING COMMAND: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
