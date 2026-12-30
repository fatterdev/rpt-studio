// D021 / W5 host adapter checks: extension/src/project/host.ts wrapped over the
// pure workspace core (esbuild bundle, no vscode). Exercises project lookup for
// reportset refs/folders, modelRef materialization/diagnostics, linked save
// form restore, sample precedence (report > project > model) and batch project
// scaffolding on real temp directories.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-project-host-"));
const bundlePath = path.join(tmp, "host.cjs");

esbuild.buildSync({
  stdin: {
    contents:
      'export * from "./project/host";\nexport * from "./project/workspace";\n',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "test-project-host-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundlePath,
  logLevel: "silent",
});

const require = createRequire(import.meta.url);
const mod = require(bundlePath);
const bundleSource = fs.readFileSync(bundlePath, "utf8");

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures += 1;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const model = {
  version: 1,
  root: {
    name: "ReportDataSet",
    kind: "object",
    children: [
      {
        name: "customers",
        kind: "array",
        item: {
          name: "row",
          kind: "object",
          children: [
            { name: "id", kind: "number" },
            { name: "name", kind: "string" },
          ],
        },
      },
    ],
  },
};
const modelText = `${JSON.stringify(model, null, 2)}\n`;

function makeIr(dataSources, extra = {}) {
  return {
    $schema:
      "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json",
    schemaVersion: "2",
    layout: "flow",
    meta: { name: "Orders" },
    pageSetup: {
      size: "A4",
      margins: { top: 10, right: 10, bottom: 10, left: 10 },
    },
    dataSources,
    fields: [],
    document: { id: "root", kind: "section" },
    totals: [],
    losses: [],
    decisions: [],
    ...extra,
  };
}

try {
  console.log("module boundary:");
  check("host bundle loads without vscode", typeof mod.materializeReportModels === "function");
  check(
    "host bundle carries no vscode import",
    !/require\(["']vscode["']\)|from\s+["']vscode["']/.test(bundleSource)
  );
  check(
    "host exposes the helper surface",
    typeof mod.projectForReportset === "function" &&
      typeof mod.projectFolderForRef === "function" &&
      typeof mod.restoreLinkedModelRefs === "function" &&
      typeof mod.sampleDataForReportset === "function" &&
      typeof mod.ensureBatchProject === "function" &&
      typeof mod.hasModelRefs === "function"
  );

  // ── fixture workspace/project ────────────────────────────────────────────
  const ws = path.join(tmp, "workspace");
  const projectRoot = path.join(ws, "project");
  const modelsDir = path.join(projectRoot, "models");
  const reportsDir = path.join(projectRoot, "reports");
  const samplePath = path.join(projectRoot, "data", "shared.json");
  const projectSampleValue = { ReportDataSet: { customers: [{ id: 7, name: "Shared" }] } };
  fs.mkdirSync(modelsDir, { recursive: true });
  fs.mkdirSync(reportsDir, { recursive: true });
  fs.mkdirSync(path.dirname(samplePath), { recursive: true });
  fs.writeFileSync(
    path.join(projectRoot, "rpt-studio.toml"),
    'version = 1\n[data]\nmodel_dir = "models"\nsample_data = "data/shared.json"\n',
    "utf8"
  );
  fs.writeFileSync(path.join(modelsDir, "shared.model.json"), modelText, "utf8");
  fs.writeFileSync(path.join(modelsDir, "broken.model.json"), "{", "utf8");
  fs.writeFileSync(samplePath, JSON.stringify(projectSampleValue), "utf8");

  const fileRef = { id: "orders", form: "file", rootPath: path.join(reportsDir, "orders") };
  const containerRef = {
    id: "orders",
    form: "container",
    rootPath: path.join(reportsDir, "orders.rpts"),
  };
  const sealedRef = { id: "orders", form: "sealed", rootPath: reportsDir };

  console.log("projectForReportset:");
  check(
    "container root resolves one level up to its project folder",
    mod.projectFolderForRef(containerRef) === path.resolve(reportsDir),
    mod.projectFolderForRef(containerRef)
  );
  check(
    "file/sealed roots resolve to their own folder",
    mod.projectFolderForRef(fileRef) === path.resolve(fileRef.rootPath) &&
      mod.projectFolderForRef(sealedRef) === path.resolve(reportsDir)
  );
  const foundByFolder = mod.projectForReportset(
    path.join(reportsDir, "nested", "deep"),
    ws
  );
  check(
    "folder target walks up to rpt-studio.toml",
    foundByFolder?.root === path.resolve(projectRoot),
    foundByFolder?.root
  );
  check(
    "reportset ref target resolves the owning project",
    mod.projectForReportset(fileRef, ws)?.root === path.resolve(projectRoot) &&
      mod.projectForReportset(containerRef, ws)?.root === path.resolve(projectRoot) &&
      mod.projectForReportset(sealedRef, ws)?.root === path.resolve(projectRoot)
  );
  check(
    "walk stops at the workspace root (config above is not found)",
    mod.projectForReportset(path.join(ws, "other"), projectRoot) === undefined
  );
  const singleWs = path.join(tmp, "single");
  fs.mkdirSync(path.join(singleWs, "orders"), { recursive: true });
  check(
    "single-report mode (no config) returns undefined",
    mod.projectForReportset({ id: "orders", form: "file", rootPath: path.join(singleWs, "orders") }, singleWs) === undefined
  );

  // ── materializeReportModels ──────────────────────────────────────────────
  console.log("materializeReportModels:");
  const inlineIr = makeIr([{ id: "s1", kind: "json", model }]);
  const inlineResult = mod.materializeReportModels(
    inlineIr,
    reportsDir,
    ws
  );
  check(
    "no modelRef returns the original IR object unchanged",
    inlineResult.ir === inlineIr && inlineResult.errors.length === 0 && inlineResult.warnings.length === 0
  );
  check(
    "project is still reported for an inline/no-ref IR",
    inlineResult.project?.root === path.resolve(projectRoot)
  );
  const singleInline = mod.materializeReportModels(
    inlineIr,
    path.join(singleWs, "orders"),
    singleWs
  );
  check(
    "no project + no modelRef returns original IR and no diagnostics",
    singleInline.ir === inlineIr &&
      singleInline.project === undefined &&
      singleInline.errors.length === 0
  );

  const linkedIr = makeIr([
    { id: "s1", kind: "sql", modelRef: "shared" },
    { id: "s2", kind: "sql", modelRef: "missing" },
    { id: "s3", kind: "sql", modelRef: "broken" },
    { id: "s4", kind: "sql", modelRef: "bad id" },
    { id: "s5", kind: "json", model, modelRef: "shared" },
    { id: "s6", kind: "json" },
  ]);
  const linkedSnapshot = JSON.stringify(linkedIr);
  const resolved = mod.materializeReportModels(linkedIr, reportsDir, ws);
  check("the original linked IR is never mutated", JSON.stringify(linkedIr) === linkedSnapshot);
  check(
    "resolved IR is a copy with the inline model and no modelRef",
    resolved.ir !== linkedIr &&
      eq(resolved.ir.dataSources[0].model, model) &&
      !("modelRef" in resolved.ir.dataSources[0])
  );
  check(
    "unresolved/invalid/conflict sources stay as authored",
    resolved.ir.dataSources[1].modelRef === "missing" &&
      resolved.ir.dataSources[1].model === undefined &&
      resolved.ir.dataSources[2].modelRef === "broken" &&
      resolved.ir.dataSources[3].modelRef === "bad id" &&
      resolved.ir.dataSources[4].modelRef === "shared" &&
      eq(resolved.ir.dataSources[4].model, model)
  );
  const bySource = (id) => resolved.errors.find((entry) => entry.sourceId === id);
  check(
    "missing modelRef -> model.refUnresolved with path + modelRef",
    bySource("s1") === undefined &&
      bySource("s2")?.code === "model.refUnresolved" &&
      bySource("s2")?.path === "/dataSources/1/modelRef" &&
      bySource("s2")?.modelRef === "missing" &&
      bySource("s2")?.file === path.join(modelsDir, "missing.model.json")
  );
  check(
    "invalid model file -> model.refInvalid",
    bySource("s3")?.code === "model.refInvalid" &&
      bySource("s3")?.file === path.join(modelsDir, "broken.model.json")
  );
  check(
    "malformed id -> model.refInvalid",
    bySource("s4")?.code === "model.refInvalid" && bySource("s4")?.expected === "^[A-Za-z0-9_-]+$"
  );
  check(
    "inline model + modelRef -> model.refInlineConflict",
    bySource("s5")?.code === "model.refInlineConflict"
  );
  check("project is returned alongside diagnostics", resolved.project?.root === path.resolve(projectRoot));
  check("warnings array is present and empty", Array.isArray(resolved.warnings) && resolved.warnings.length === 0);

  const noProjectLinked = mod.materializeReportModels(
    makeIr([{ id: "s1", kind: "sql", modelRef: "shared" }]),
    path.join(singleWs, "orders"),
    singleWs
  );
  check(
    "modelRef outside a project returns the original IR unchanged with model.refUnresolved",
    noProjectLinked.ir.dataSources[0].modelRef === "shared" &&
      noProjectLinked.ir.dataSources[0].model === undefined &&
      noProjectLinked.project === undefined &&
      noProjectLinked.errors.length === 1 &&
      noProjectLinked.errors[0].code === "model.refUnresolved"
  );

  const preloaded = mod.materializeReportModels(
    makeIr([{ id: "s1", kind: "sql", modelRef: "shared" }]),
    reportsDir,
    ws,
    { project: foundByFolder }
  );
  check(
    "precomputed project option avoids a new lookup and resolves",
    preloaded.errors.length === 0 && eq(preloaded.ir.dataSources[0].model, model)
  );

  // ── restoreLinkedModelRefs ───────────────────────────────────────────────
  console.log("restoreLinkedModelRefs:");
  resolved.ir.meta.name = "Edited";
  resolved.ir.dataSources.push({ id: "new", kind: "json", model });
  const restored = mod.restoreLinkedModelRefs(resolved.ir, linkedIr);
  check(
    "linked source gets modelRef back and loses the materialized inline model",
    restored.dataSources[0].modelRef === "shared" &&
      restored.dataSources[0].model === undefined
  );
  check(
    "other edits and inline sources are preserved",
    restored.meta.name === "Edited" &&
      eq(restored.dataSources[4].model, model) &&
      eq(restored.dataSources[6].model, model) &&
      restored.dataSources[6].modelRef === undefined
  );
  check(
    "restore does not mutate the resolved IR",
    eq(resolved.ir.dataSources[0].model, model) && !("modelRef" in resolved.ir.dataSources[0])
  );
  const inlineRestored = mod.restoreLinkedModelRefs(inlineIr, inlineIr);
  check(
    "inline-only IR round-trips without modelRef",
    eq(inlineRestored.dataSources[0].model, model) &&
      !("modelRef" in inlineRestored.dataSources[0])
  );
  check(
    "hasModelRefs detects linked and inline IRs",
    mod.hasModelRefs(linkedIr) === true && mod.hasModelRefs(inlineIr) === false
  );

  // ── sampleDataForReportset ───────────────────────────────────────────────
  console.log("sampleDataForReportset:");
  const reportSampleValue = { ReportDataSet: { customers: [{ id: 1, name: "Override" }] } };
  const modelSampleValue = { ReportDataSet: { customers: [{ id: 2, name: "Model" }] } };
  let thunkCalls = 0;
  const modelThunk = () => {
    thunkCalls += 1;
    return modelSampleValue;
  };
  const reportWins = mod.sampleDataForReportset(
    reportsDir,
    reportSampleValue,
    modelThunk,
    ws
  );
  check(
    "report override wins over project sample and model (thunk not called)",
    reportWins.origin === "report" &&
      eq(reportWins.data, reportSampleValue) &&
      thunkCalls === 0
  );
  const projectWins = mod.sampleDataForReportset(
    reportsDir,
    undefined,
    modelThunk,
    ws
  );
  check(
    "project sample wins over model (thunk not called)",
    projectWins.origin === "project" &&
      eq(projectWins.data, projectSampleValue) &&
      projectWins.projectSamplePath === samplePath &&
      projectWins.error === undefined &&
      thunkCalls === 0
  );
  const noProjectSample = mod.sampleDataForReportset(
    path.join(singleWs, "orders"),
    undefined,
    modelThunk,
    singleWs
  );
  check(
    "no project falls back to the model sample thunk",
    noProjectSample.origin === "model" &&
      eq(noProjectSample.data, modelSampleValue) &&
      thunkCalls === 1 &&
      noProjectSample.project === undefined
  );
  const missingSampleRoot = path.join(tmp, "missing-sample-project");
  fs.mkdirSync(path.join(missingSampleRoot, "orders"), { recursive: true });
  fs.writeFileSync(path.join(missingSampleRoot, "rpt-studio.toml"), "version = 1\n", "utf8");
  const missingSample = mod.sampleDataForReportset(
    path.join(missingSampleRoot, "orders"),
    undefined,
    modelSampleValue,
    missingSampleRoot
  );
  check(
    "missing project sample falls back to the model sample",
    missingSample.origin === "model" &&
      eq(missingSample.data, modelSampleValue) &&
      missingSample.project?.root === path.resolve(missingSampleRoot)
  );
  const invalidSampleRoot = path.join(tmp, "invalid-sample-project");
  fs.mkdirSync(path.join(invalidSampleRoot, "orders"), { recursive: true });
  fs.writeFileSync(path.join(invalidSampleRoot, "rpt-studio.toml"), "version = 1\n", "utf8");
  fs.writeFileSync(path.join(invalidSampleRoot, "sample-data.json"), "{", "utf8");
  const invalidSample = mod.sampleDataForReportset(
    path.join(invalidSampleRoot, "orders"),
    undefined,
    modelSampleValue,
    invalidSampleRoot
  );
  check(
    "invalid project sample is a typed sample.invalid error and falls back to model",
    invalidSample.origin === "model" &&
      invalidSample.error?.code === "sample.invalid" &&
      invalidSample.error?.file === path.join(invalidSampleRoot, "sample-data.json")
  );
  const noneSample = mod.sampleDataForReportset(
    path.join(singleWs, "orders"),
    undefined,
    undefined,
    singleWs
  );
  check(
    "nothing available yields origin none with no data",
    noneSample.origin === "none" && !("data" in noneSample)
  );

  // ── ensureBatchProject ───────────────────────────────────────────────────
  console.log("ensureBatchProject:");
  const batchModel = {
    version: 1,
    root: {
      name: "BatchDataSet",
      kind: "object",
      children: [
        {
          name: "rows",
          kind: "array",
          item: {
            name: "row",
            kind: "object",
            children: [{ name: "label", kind: "string" }],
          },
        },
      ],
    },
  };
  const batchSample = { BatchDataSet: { rows: [{ label: "one" }] } };
  const batchRoot = path.join(tmp, "batch-with-model");
  const batchIr = makeIr([
    { id: "dataset deck", kind: "sql", model: batchModel },
    { id: "second", kind: "sql", model: batchModel },
    { id: "invalid", kind: "sql", model: { version: 1, root: { name: "x", kind: "table" } } },
    { id: "dataset-deck", kind: "sql", model: batchModel },
  ]);
  const created = mod.ensureBatchProject(batchRoot, { ir: batchIr, sample: batchSample });
  check(
    "creates the project manifest and reports paths",
    created.created === true &&
      created.root === path.resolve(batchRoot) &&
      created.configPath === path.join(batchRoot, "rpt-studio.toml") &&
      created.modelDir === path.join(batchRoot, "models") &&
      created.sampleDataPath === path.join(batchRoot, "sample-data.json") &&
      created.sampleWritten === true
  );
  check(
    "writes every valid model from the first converted report with unique sanitized ids",
    created.modelPaths.length === 3 &&
      created.modelPaths[0] === path.join(batchRoot, "models", "dataset-deck.model.json") &&
      created.modelPaths[1] === path.join(batchRoot, "models", "second.model.json") &&
      created.modelPaths[2] === path.join(batchRoot, "models", "dataset-deck-2.model.json") &&
      created.modelPaths.every((file) => fs.existsSync(file)),
    JSON.stringify(created.modelPaths)
  );
  check(
    "manifest has version 1 and default [data] model_dir/sample_data",
    fs.readFileSync(created.configPath, "utf8") ===
      '# rpt-studio project configuration (D020 + D021).\nversion = 1\n\n[data]\nmodel_dir = "models"\nsample_data = "sample-data.json"\n'
  );
  check(
    "shared sample-data.json is canonical pretty JSON",
    fs.readFileSync(created.sampleDataPath, "utf8") === `${JSON.stringify(batchSample, null, 2)}\n`
  );
  const batchProject = mod.findProject(path.join(batchRoot, "anything"), batchRoot);
  check(
    "scaffolded batch project resolves through findProject with no issues",
    batchProject?.root === path.resolve(batchRoot) && batchProject?.issues.length === 0
  );
  const batchModels = mod.loadProjectModels(batchProject);
  check(
    "scaffolded batch models load through loadProjectModels",
    batchModels.errors.length === 0 &&
      batchModels.size === 3 &&
      eq(batchModels.get("dataset-deck"), batchModel) &&
      eq(batchModels.get("dataset-deck-2"), batchModel)
  );
  check(
    "scaffolded batch sample reads through projectSampleData",
    eq(mod.projectSampleData(batchProject)?.data, batchSample)
  );
  const again = mod.ensureBatchProject(batchRoot, { ir: batchIr, sample: batchSample });
  check(
    "second call is idempotent (existing manifest left untouched)",
    again.created === false && again.skippedReason === "exists" && again.modelPaths.length === 0
  );

  const noModelRoot = path.join(tmp, "batch-no-model");
  const noModel = mod.ensureBatchProject(noModelRoot, {
    ir: makeIr([{ id: "s1", kind: "sql" }]),
  });
  check(
    "no model still creates the manifest and an empty models/ folder",
    noModel.created === true &&
      fs.existsSync(noModel.configPath) &&
      fs.statSync(noModel.modelDir).isDirectory() &&
      noModel.modelPaths.length === 0 &&
      noModel.sampleWritten === false &&
      !fs.existsSync(noModel.sampleDataPath)
  );
  check(
    "no-model manifest resolves as a valid project",
    mod.findProject(noModelRoot, noModelRoot)?.issues.length === 0
  );

  const sampleOnlyRoot = path.join(tmp, "batch-sample-only");
  const sampleOnly = mod.ensureBatchProject(sampleOnlyRoot, { sample: { a: 1 } });
  check(
    "sample without model is written with the manifest",
    sampleOnly.created === true &&
      sampleOnly.sampleWritten === true &&
      eq(JSON.parse(fs.readFileSync(sampleOnly.sampleDataPath, "utf8")), { a: 1 })
  );

  const existingRoot = path.join(tmp, "batch-existing");
  fs.mkdirSync(existingRoot, { recursive: true });
  const existingConfig = path.join(existingRoot, "rpt-studio.toml");
  fs.writeFileSync(existingConfig, "# custom\nversion = 1\n", "utf8");
  const existing = mod.ensureBatchProject(existingRoot, { ir: batchIr, sample: batchSample });
  check(
    "an existing project is never overwritten",
    existing.created === false &&
      fs.readFileSync(existingConfig, "utf8") === "# custom\nversion = 1\n" &&
      !fs.existsSync(path.join(existingRoot, "models"))
  );

  // In-memory write IO: manifest written last and atomic-ish via temp+rename.
  const memRoot = path.join(tmp, "batch-mem");
  const memFiles = new Map();
  const memOps = [];
  const memIo = {
    mkdirp(dir) {
      memOps.push(["mkdir", dir]);
    },
    writeText(file, text) {
      memOps.push(["write", file]);
      memFiles.set(file, text);
    },
    rename(from, to) {
      memOps.push(["rename", from, to]);
      memFiles.set(to, memFiles.get(from));
      memFiles.delete(from);
    },
    exists(file) {
      return memFiles.has(file);
    },
  };
  const memResult = mod.ensureBatchProject(memRoot, {
    ir: makeIr([{ id: "orders", kind: "json", model: batchModel }]),
    io: memIo,
  });
  const renameTargets = memOps.filter((entry) => entry[0] === "rename").map((entry) => entry[2]);
  check(
    "in-memory scaffold writes model then manifest last through temp+rename",
    memResult.created === true &&
      memFiles.has(memResult.configPath) &&
      memFiles.has(memResult.modelPaths[0]) &&
      renameTargets[renameTargets.length - 1] === memResult.configPath &&
      memOps.filter((entry) => entry[0] === "write").every((entry) => entry[1].endsWith(".tmp"))
  );
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nproject host checks passed");
