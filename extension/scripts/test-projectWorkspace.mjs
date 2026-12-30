// D021 / W5 core: the vscode-free project resolver (src/project/workspace.ts)
// bundled with esbuild like the other host-core tests. Exercises nearest
// rpt-studio.toml lookup bounded by the workspace root, [data] path validation,
// project model loading, modelRef materialization/diagnostics/restore, project
// sample reading and precedence, and project scaffolding (real + in-memory fs).
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-project-workspace-"));
const bundlePath = path.join(tmp, "workspace.cjs");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "project", "workspace.ts")],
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
      {
        name: "vehicles",
        kind: "array",
        item: {
          name: "row",
          kind: "object",
          children: [
            { name: "id", kind: "number" },
            { name: "targa", kind: "string" },
          ],
        },
      },
    ],
  },
};
const modelText = `${JSON.stringify(model, null, 2)}\n`;

function makeIr(dataSources, fields = []) {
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
    fields,
    document: { id: "root", kind: "section" },
    totals: [],
    losses: [],
    decisions: [],
  };
}

// In-memory ProjectIo: files map, derived readDir entries, optional unreadable
// paths (exists true, read undefined), optional realpath override.
function memoryFs(entries, options = {}) {
  const files = new Map();
  const dirs = new Map();
  const addDir = (dir, name) => {
    if (!dirs.has(dir)) dirs.set(dir, new Set());
    dirs.get(dir).add(name);
  };
  const registerPath = (abs) => {
    let dir = path.dirname(abs);
    addDir(dir, path.basename(abs));
    while (true) {
      const parent = path.dirname(dir);
      if (parent === dir) break;
      addDir(parent, path.basename(dir));
      dir = parent;
    }
  };
  for (const [file, text] of Object.entries(entries)) {
    const abs = path.resolve(file);
    files.set(abs, text);
    registerPath(abs);
  }
  const unreadable = new Set(
    (options.unreadable ?? []).map((entry) => path.resolve(entry))
  );
  const extraExists = new Set(
    (options.exists ?? []).map((entry) => path.resolve(entry))
  );
  for (const abs of unreadable) registerPath(abs);
  for (const abs of extraExists) registerPath(abs);
  return {
    files,
    exists(candidate) {
      const abs = path.resolve(candidate);
      return files.has(abs) || unreadable.has(abs) || extraExists.has(abs) || dirs.has(abs);
    },
    read(candidate) {
      const abs = path.resolve(candidate);
      if (unreadable.has(abs)) return undefined;
      return files.get(abs);
    },
    readDir(candidate) {
      const names = dirs.get(path.resolve(candidate));
      return names ? [...names].sort() : undefined;
    },
    ...(options.realpath ? { realpath: options.realpath } : {}),
  };
}

const workspaceRoot = path.resolve(os.tmpdir(), "rpt-project-workspace-ws");

try {
  // ── module boundary ───────────────────────────────────────────────────────
  console.log("module:");
  check("bundle loads in plain node without vscode", typeof mod.findProject === "function");
  check(
    "bundle carries no vscode import",
    !/require\(["']vscode["']\)|from\s+["']vscode["']/.test(bundleSource)
  );

  // ── findProject ───────────────────────────────────────────────────────────
  console.log("findProject:");
  const outerConfig = path.join(workspaceRoot, "rpt-studio.toml");
  const outerText =
    'version = 1\n[data]\nmodel_dir = "outer-models"\nsample_data = "outer.json"\n[defaults]\npage_size = "Letter"\n';
  const nestedRoot = path.join(workspaceRoot, "reports");
  const nestedConfig = path.join(nestedRoot, "rpt-studio.toml");
  const nestedText =
    'version = 1\n[data]\nmodel_dir = "shared/models"\nsample_data = "data/sample.json"\n';
  const deep = path.join(nestedRoot, "orders", "sub");
  const nestedFs = memoryFs({
    [outerConfig]: outerText,
    [nestedConfig]: nestedText,
  });
  const project = mod.findProject(deep, workspaceRoot, nestedFs);
  check("nearest config wins", project?.root === nestedRoot, project?.root);
  check("config path is the nearest file", project?.configPath === nestedConfig);
  check("config is parsed", project?.config?.version === 1);
  check(
    "no merge with the outer config",
    project?.config?.defaults?.pageSize === undefined
  );
  check(
    "model_dir resolves project-relative",
    project?.modelDir === path.join(nestedRoot, "shared", "models"),
    project?.modelDir
  );
  check(
    "sample_data resolves project-relative",
    project?.sampleDataPath === path.join(nestedRoot, "data", "sample.json"),
    project?.sampleDataPath
  );
  check("valid data paths report no issues", project?.issues?.length === 0, JSON.stringify(project?.issues));
  check(
    "valid flags",
    project?.modelDirValid === true && project?.sampleDataValid === true
  );

  const onlyOuter = memoryFs({ [outerConfig]: outerText });
  check(
    "walk stops at the workspace root (config above is never found)",
    mod.findProject(deep, nestedRoot, onlyOuter) === undefined
  );
  check(
    "no config returns undefined (single-report mode)",
    mod.findProject(deep, workspaceRoot, memoryFs({})) === undefined
  );

  const plainRoot = path.join(workspaceRoot, "plain");
  const plainConfig = path.join(plainRoot, "rpt-studio.toml");
  const plainProject = mod.findProject(
    plainRoot,
    workspaceRoot,
    memoryFs({ [plainConfig]: "version = 1\n" })
  );
  check(
    "defaults: models/ and sample-data.json",
    plainProject?.modelDir === path.join(plainRoot, "models") &&
      plainProject?.sampleDataPath === path.join(plainRoot, "sample-data.json") &&
      plainProject?.modelDirRelative === "models" &&
      plainProject?.sampleDataRelative === "sample-data.json"
  );

  const badRoot = path.join(workspaceRoot, "bad-paths");
  const badConfig = path.join(badRoot, "rpt-studio.toml");
  const badText =
    'version = 1\n[data]\nmodel_dir = "../escape"\nsample_data = "C:/abs.json"\n';
  const badProject = mod.findProject(
    badRoot,
    workspaceRoot,
    memoryFs({ [badConfig]: badText })
  );
  check("invalid data paths disable the shared lookup", badProject?.modelDir === undefined && badProject?.sampleDataPath === undefined);
  check("invalid data paths keep validity flags false", badProject?.modelDirValid === false && badProject?.sampleDataValid === false);
  const badValueIssues = badProject?.issues?.filter((entry) => entry.code === "config.value") ?? [];
  check("invalid model_dir is a located config.value error", badValueIssues.length === 2, JSON.stringify(badValueIssues));
  check(
    "the config.value issues locate the keys",
    badValueIssues.some((entry) => entry.message.includes("data.model_dir") && entry.line === 3 && entry.column === 1) &&
      badValueIssues.some((entry) => entry.message.includes("data.sample_data") && entry.line === 4 && entry.column === 1)
  );
  check(
    "invalid config.value issues are errors",
    badValueIssues.every((entry) => entry.severity === "error")
  );

  const partialRoot = path.join(workspaceRoot, "partial-paths");
  const partialConfig = path.join(partialRoot, "rpt-studio.toml");
  const partialProject = mod.findProject(
    partialRoot,
    workspaceRoot,
    memoryFs({
      [partialConfig]: 'version = 1\n[data]\nmodel_dir = "models"\nsample_data = "bad\\\\path"\n',
    })
  );
  check(
    "an invalid sample_data does not disable model_dir",
    partialProject?.modelDir === path.join(partialRoot, "models") &&
      partialProject?.modelDirValid === true &&
      partialProject?.sampleDataPath === undefined &&
      partialProject?.sampleDataValid === false
  );

  const unreadableRoot = path.join(workspaceRoot, "unreadable");
  const unreadableConfig = path.join(unreadableRoot, "rpt-studio.toml");
  const unreadableProject = mod.findProject(
    unreadableRoot,
    workspaceRoot,
    memoryFs({}, { unreadable: [unreadableConfig], exists: [unreadableConfig] })
  );
  check(
    "an unreadable nearest config is loud and disables the lookup",
    unreadableProject !== undefined &&
      unreadableProject.config === undefined &&
      unreadableProject.modelDir === undefined &&
      unreadableProject.issues.some((entry) => entry.code === "config.parse")
  );

  const parseErrorRoot = path.join(workspaceRoot, "parse-error");
  const parseErrorConfig = path.join(parseErrorRoot, "rpt-studio.toml");
  const parseErrorProject = mod.findProject(
    parseErrorRoot,
    workspaceRoot,
    memoryFs({ [parseErrorConfig]: "version = 1\n[data]\nmodel_dir = @\n" })
  );
  check(
    "a TOML parse error yields a project with issues and no config",
    parseErrorProject?.config === undefined &&
      parseErrorProject?.modelDir === undefined &&
      parseErrorProject?.issues.some((entry) => entry.code === "config.parse")
  );

  const symlinkRoot = path.join(workspaceRoot, "symlink");
  const symlinkConfig = path.join(symlinkRoot, "rpt-studio.toml");
  const outside = path.join(workspaceRoot, "outside");
  const symlinkProject = mod.findProject(
    symlinkRoot,
    workspaceRoot,
    memoryFs(
      { [symlinkConfig]: 'version = 1\n[data]\nmodel_dir = "models"\n' },
      {
        realpath: (candidate) => {
          if (path.resolve(candidate) === path.join(symlinkRoot, "models")) {
            return outside;
          }
          return path.resolve(candidate);
        },
      }
    )
  );
  check(
    "a symlink escape disables the shared lookup",
    symlinkProject?.modelDir === undefined &&
      symlinkProject?.issues.some(
        (entry) => entry.code === "config.value" && entry.message.includes("symlink")
      )
  );

  // ── loadProjectModels ─────────────────────────────────────────────────────
  console.log("loadProjectModels:");
  const modelsRoot = path.join(workspaceRoot, "models-project");
  const modelsConfig = path.join(modelsRoot, "rpt-studio.toml");
  const modelsDir = path.join(modelsRoot, "shared", "models");
  const goodModelFile = path.join(modelsDir, "dataset-deck-report.model.json");
  const badJsonFile = path.join(modelsDir, "badjson.model.json");
  const badKindFile = path.join(modelsDir, "badkind.model.json");
  const badNameFile = path.join(modelsDir, "bad name.model.json");
  const unreadableModelFile = path.join(modelsDir, "unreadable.model.json");
  const modelsFs = memoryFs(
    {
      [modelsConfig]: 'version = 1\n[data]\nmodel_dir = "shared/models"\n',
      [goodModelFile]: modelText,
      [badJsonFile]: "{",
      [badKindFile]: JSON.stringify({
        version: 1,
        root: { name: "x", kind: "table" },
      }),
      [badNameFile]: modelText,
      [path.join(modelsDir, "notes.txt")]: "ignored",
    },
    { unreadable: [unreadableModelFile], exists: [unreadableModelFile] }
  );
  const modelsProject = mod.findProject(modelsRoot, workspaceRoot, modelsFs);
  const loaded = mod.loadProjectModels(modelsProject);
  check("returns a Map", loaded instanceof Map);
  check("valid model is loaded by id", eq(loaded.get("dataset-deck-report"), model), JSON.stringify([...loaded.keys()]));
  check("only valid models enter the map", loaded.size === 1, String(loaded.size));
  const loadErrors = loaded.errors ?? [];
  check("tolerant errors collected (bad json/kind/name/unreadable)", loadErrors.length === 4, JSON.stringify(loadErrors));
  check(
    "all scan errors are model.refInvalid errors",
    loadErrors.every((entry) => entry.code === "model.refInvalid" && entry.severity === "error")
  );
  check(
    "invalid JSON names the file",
    loadErrors.some((entry) => entry.file === badJsonFile && entry.message.includes("not valid JSON"))
  );
  check(
    "invalid kind names the file",
    loadErrors.some((entry) => entry.file === badKindFile && entry.message.includes("unknown model kind"))
  );
  check(
    "invalid file name id is rejected",
    loadErrors.some((entry) => entry.file === badNameFile && entry.message.includes("invalid model id"))
  );
  check(
    "unreadable file is model.refInvalid",
    loadErrors.some((entry) => entry.file === unreadableModelFile && entry.message.includes("unreadable"))
  );
  const invalidModelsProject = mod.findProject(
    badRoot,
    workspaceRoot,
    memoryFs({ [badConfig]: badText })
  );
  const noModels = mod.loadProjectModels(invalidModelsProject);
  check(
    "invalid model_dir disables model loading",
    noModels instanceof Map && noModels.size === 0 && noModels.errors.length === 0
  );

  // ── resolveReportModelRefs / restoreModelRefs ─────────────────────────────
  console.log("resolveReportModelRefs:");
  const ir = makeIr([
    { id: "s1", kind: "sql", modelRef: "dataset-deck-report" },
    { id: "s2", kind: "sql", modelRef: "missing" },
    { id: "s3", kind: "sql", modelRef: "badjson" },
    { id: "s4", kind: "json", model: model },
    { id: "s5", kind: "sql", model: model, modelRef: "dataset-deck-report" },
    { id: "s6", kind: "sql", modelRef: "bad id" },
    { id: "s7", kind: "json" },
    { id: "s8", kind: "sql", modelRef: "unreadable" },
  ]);
  const irSnapshot = JSON.stringify(ir);
  const resolved = mod.resolveReportModelRefs(ir, modelsProject);
  check("the original IR is never mutated", JSON.stringify(ir) === irSnapshot);
  check("the returned IR is a copy", resolved.ir !== ir);
  const resolvedSources = resolved.ir.dataSources;
  check(
    "valid modelRef is materialized inline and modelRef dropped",
    eq(resolvedSources[0].model, model) && !("modelRef" in resolvedSources[0])
  );
  check(
    "missing modelRef stays unresolved (loud, no stale model)",
    resolvedSources[1].modelRef === "missing" && resolvedSources[1].model === undefined
  );
  check(
    "invalid model file keeps the modelRef and no model",
    resolvedSources[2].modelRef === "badjson" && resolvedSources[2].model === undefined
  );
  check(
    "inline model source is preserved",
    eq(resolvedSources[3].model, model) && !("modelRef" in resolvedSources[3])
  );
  check(
    "conflicting source is left as authored",
    eq(resolvedSources[4].model, model) && resolvedSources[4].modelRef === "dataset-deck-report"
  );
  check(
    "malformed modelRef is left as authored",
    resolvedSources[5].modelRef === "bad id" && resolvedSources[5].model === undefined
  );
  check(
    "source without model/modelRef is untouched",
    !("model" in resolvedSources[6]) && !("modelRef" in resolvedSources[6])
  );
  const resolveErrors = resolved.errors;
  const errorFor = (sourceId, code) =>
    resolveErrors.find((entry) => entry.sourceId === sourceId && entry.code === code);
  check("warnings are an empty array", Array.isArray(resolved.warnings) && resolved.warnings.length === 0);
  check("no error for the resolved source", !resolveErrors.some((entry) => entry.sourceId === "s1"));
  const unresolved = errorFor("s2", "model.refUnresolved");
  check(
    "missing file is model.refUnresolved with IR path and file path",
    unresolved?.path === "/dataSources/1/modelRef" &&
      unresolved?.modelRef === "missing" &&
      unresolved?.file === path.join(modelsDir, "missing.model.json") &&
      unresolved?.severity === "error",
    JSON.stringify(unresolved)
  );
  const invalidJson = errorFor("s3", "model.refInvalid");
  check(
    "invalid model file is model.refInvalid with file path",
    invalidJson?.path === "/dataSources/2/modelRef" &&
      invalidJson?.file === badJsonFile &&
      invalidJson?.message.includes("not valid JSON"),
    JSON.stringify(invalidJson)
  );
  const conflict = errorFor("s5", "model.refInlineConflict");
  check(
    "model + modelRef is model.refInlineConflict",
    conflict?.path === "/dataSources/4/modelRef" && conflict?.modelRef === "dataset-deck-report",
    JSON.stringify(conflict)
  );
  const malformed = errorFor("s6", "model.refInvalid");
  check(
    "malformed modelRef id is model.refInvalid",
    malformed?.path === "/dataSources/5/modelRef" &&
      malformed?.expected === "^[A-Za-z0-9_-]+$" &&
      malformed?.actual === "bad id",
    JSON.stringify(malformed)
  );
  const unreadableRef = errorFor("s8", "model.refInvalid");
  check(
    "unreadable model file is model.refInvalid",
    unreadableRef?.file === unreadableModelFile &&
      unreadableRef?.message.includes("unreadable"),
    JSON.stringify(unreadableRef)
  );
  check("exactly five resolution errors", resolveErrors.length === 5, String(resolveErrors.length));

  const singleReport = mod.resolveReportModelRefs(
    makeIr([{ id: "s1", kind: "sql", modelRef: "dataset-deck-report" }]),
    undefined
  );
  check(
    "modelRef outside a project is model.refUnresolved",
    singleReport.errors.length === 1 &&
      singleReport.errors[0].code === "model.refUnresolved" &&
      singleReport.errors[0].path === "/dataSources/0/modelRef" &&
      singleReport.ir.dataSources[0].modelRef === "dataset-deck-report" &&
      singleReport.ir.dataSources[0].model === undefined
  );

  const invalidConfigResolve = mod.resolveReportModelRefs(
    makeIr([{ id: "s1", kind: "sql", modelRef: "dataset-deck-report" }]),
    invalidModelsProject
  );
  check(
    "invalid project model_dir is model.refUnresolved",
    invalidConfigResolve.errors.length === 1 &&
      invalidConfigResolve.errors[0].code === "model.refUnresolved" &&
      invalidConfigResolve.errors[0].file === badConfig
  );

  const preloadedProject = mod.findProject(
    plainRoot,
    workspaceRoot,
    memoryFs({ [plainConfig]: "version = 1\n" })
  );
  const preloaded = mod.resolveReportModelRefs(
    makeIr([{ id: "s1", kind: "sql", modelRef: "dataset-deck-report" }]),
    preloadedProject,
    { models: new Map([["dataset-deck-report", model]]) }
  );
  check(
    "preloaded models resolve without re-reading files",
    preloaded.errors.length === 0 &&
      eq(preloaded.ir.dataSources[0].model, model) &&
      !("modelRef" in preloaded.ir.dataSources[0])
  );

  resolved.ir.meta.name = "Edited";
  const restored = mod.restoreModelRefs(resolved.ir, ir);
  check(
    "restoreModelRefs restores modelRef and drops the materialized model",
    restored.dataSources[0].modelRef === "dataset-deck-report" &&
      restored.dataSources[0].model === undefined
  );
  check(
    "restoreModelRefs preserves other edits and inline models",
    restored.meta.name === "Edited" &&
      eq(restored.dataSources[3].model, model) &&
      restored.dataSources[2].modelRef === "badjson" &&
      restored.dataSources[2].model === undefined
  );
  check(
    "restoreModelRefs does not mutate the resolved IR",
    eq(resolved.ir.dataSources[0].model, model) &&
      !("modelRef" in resolved.ir.dataSources[0])
  );

  // ── projectSampleData / samplePrecedence ──────────────────────────────────
  console.log("sample data:");
  const sampleRoot = path.join(workspaceRoot, "sample-project");
  const sampleConfig = path.join(sampleRoot, "rpt-studio.toml");
  const samplePath = path.join(sampleRoot, "data", "shared.json");
  const sampleValue = { ReportDataSet: { customers: [{ id: 1, name: "Ada" }] } };
  const sampleFs = memoryFs({
    [sampleConfig]: 'version = 1\n[data]\nsample_data = "data/shared.json"\n',
    [samplePath]: JSON.stringify(sampleValue),
  });
  const sampleProject = mod.findProject(sampleRoot, workspaceRoot, sampleFs);
  const projectSample = mod.projectSampleData(sampleProject);
  check(
    "projectSampleData reads [data] sample_data",
    projectSample?.path === samplePath &&
      projectSample?.exists === true &&
      eq(projectSample?.data, sampleValue) &&
      projectSample?.error === undefined
  );

  const defaultSampleRoot = path.join(workspaceRoot, "sample-default");
  const defaultSampleConfig = path.join(defaultSampleRoot, "rpt-studio.toml");
  const defaultSamplePath = path.join(defaultSampleRoot, "sample-data.json");
  const defaultSampleProject = mod.findProject(
    defaultSampleRoot,
    workspaceRoot,
    memoryFs({
      [defaultSampleConfig]: "version = 1\n",
      [defaultSamplePath]: '{"a":1}',
    })
  );
  const defaultSample = mod.projectSampleData(defaultSampleProject);
  check(
    "default sample_data is sample-data.json at the project root",
    defaultSample?.path === defaultSamplePath && eq(defaultSample?.data, { a: 1 })
  );

  const missingSampleRoot = path.join(workspaceRoot, "sample-missing");
  const missingSampleConfig = path.join(missingSampleRoot, "rpt-studio.toml");
  const missingSampleProject = mod.findProject(
    missingSampleRoot,
    workspaceRoot,
    memoryFs({ [missingSampleConfig]: "version = 1\n" })
  );
  const missingSample = mod.projectSampleData(missingSampleProject);
  check(
    "missing project sample is exists=false with no error",
    missingSample?.exists === false &&
      missingSample?.data === undefined &&
      missingSample?.error === undefined
  );

  const invalidSampleRoot = path.join(workspaceRoot, "sample-invalid");
  const invalidSampleConfig = path.join(invalidSampleRoot, "rpt-studio.toml");
  const invalidSamplePath = path.join(invalidSampleRoot, "sample-data.json");
  const invalidSampleProject = mod.findProject(
    invalidSampleRoot,
    workspaceRoot,
    memoryFs({
      [invalidSampleConfig]: "version = 1\n",
      [invalidSamplePath]: "{",
    })
  );
  const invalidSample = mod.projectSampleData(invalidSampleProject);
  check(
    "invalid project sample JSON is a typed sample.invalid error",
    invalidSample?.exists === true &&
      invalidSample?.data === undefined &&
      invalidSample?.error?.code === "sample.invalid" &&
      invalidSample?.error?.file === invalidSamplePath &&
      invalidSample?.error?.message.includes("not valid JSON")
  );

  const unreadableSampleProject = mod.findProject(
    invalidSampleRoot,
    workspaceRoot,
    memoryFs(
      { [invalidSampleConfig]: "version = 1\n" },
      { unreadable: [invalidSamplePath], exists: [invalidSamplePath] }
    )
  );
  const unreadableSample = mod.projectSampleData(unreadableSampleProject);
  check(
    "unreadable project sample is a typed sample.invalid error",
    unreadableSample?.exists === true &&
      unreadableSample?.error?.code === "sample.invalid" &&
      unreadableSample?.error?.message.includes("unreadable")
  );

  const badSampleProject = mod.findProject(
    badRoot,
    workspaceRoot,
    memoryFs({ [badConfig]: badText })
  );
  check(
    "invalid sample_data path disables projectSampleData",
    mod.projectSampleData(badSampleProject) === undefined
  );
  check("no project means no project sample", mod.projectSampleData(undefined) === undefined);

  const reportSample = { report: true };
  const projectSampleValue = { project: true };
  const modelSampleValue = { model: true };
  let modelThunks = 0;
  const reportWins = mod.samplePrecedence({
    reportSample,
    projectSample: projectSampleValue,
    modelSample: () => {
      modelThunks += 1;
      return modelSampleValue;
    },
  });
  check(
    "precedence: report override wins over project and model",
    reportWins.origin === "report" && eq(reportWins.data, reportSample) && modelThunks === 0
  );
  const projectWins = mod.samplePrecedence({
    projectSample: projectSampleValue,
    modelSample: () => {
      modelThunks += 1;
      return modelSampleValue;
    },
  });
  check(
    "precedence: project sample wins over model",
    projectWins.origin === "project" && eq(projectWins.data, projectSampleValue) && modelThunks === 0
  );
  const modelWins = mod.samplePrecedence({
    modelSample: () => {
      modelThunks += 1;
      return modelSampleValue;
    },
  });
  check(
    "precedence: model-generated sample is the last hit",
    modelWins.origin === "model" && eq(modelWins.data, modelSampleValue) && modelThunks === 1
  );
  const emptyReport = mod.samplePrecedence({
    reportSample: {},
    projectSample: projectSampleValue,
    modelSample: modelSampleValue,
  });
  check(
    "precedence: an empty report object is still present",
    emptyReport.origin === "report" && eq(emptyReport.data, {})
  );
  const none = mod.samplePrecedence({});
  check(
    "precedence: nothing yields origin none with no data",
    none.origin === "none" && !("data" in none)
  );

  // ── scaffoldProject ───────────────────────────────────────────────────────
  console.log("scaffoldProject:");
  const scaffoldRoot = path.join(tmp, "scaffold-project");
  const scaffoldSample = { ReportDataSet: { customers: [{ id: 1, name: "Ada" }] } };
  const scaffold = mod.scaffoldProject(scaffoldRoot, {
    modelId: "dataset-deck-report",
    model,
    sample: scaffoldSample,
  });
  check("scaffold returns the project paths", scaffold.root === path.resolve(scaffoldRoot) && scaffold.configPath === path.join(scaffoldRoot, "rpt-studio.toml") && scaffold.modelDir === path.join(scaffoldRoot, "models") && scaffold.modelPath === path.join(scaffoldRoot, "models", "dataset-deck-report.model.json") && scaffold.sampleDataPath === path.join(scaffoldRoot, "sample-data.json"));
  check("scaffold wrote the manifest, model and sample", fs.existsSync(scaffold.configPath) && fs.existsSync(scaffold.modelPath) && fs.existsSync(scaffold.sampleDataPath) && scaffold.sampleWritten === true);
  check("scaffold writes the manifest last", scaffold.written[scaffold.written.length - 1] === scaffold.configPath && scaffold.written.length === 3, JSON.stringify(scaffold.written));
  const configText = fs.readFileSync(scaffold.configPath, "utf8");
  check(
    "manifest has version 1 and [data] model_dir/sample_data",
    configText.includes("version = 1") &&
      configText.includes("[data]") &&
      configText.includes('model_dir = "models"') &&
      configText.includes('sample_data = "sample-data.json"') &&
      configText.endsWith("\n")
  );
  check(
    "model file is deterministic pretty JSON",
    fs.readFileSync(scaffold.modelPath, "utf8") === modelText
  );
  check(
    "sample file is canonical pretty JSON",
    fs.readFileSync(scaffold.sampleDataPath, "utf8") === `${JSON.stringify(scaffoldSample, null, 2)}\n`
  );

  const scaffoldProject = mod.findProject(scaffoldRoot, scaffoldRoot);
  check(
    "scaffolded manifest is found by findProject",
    scaffoldProject?.root === path.resolve(scaffoldRoot) &&
      scaffoldProject?.modelDir === path.join(scaffoldRoot, "models") &&
      scaffoldProject?.sampleDataPath === path.join(scaffoldRoot, "sample-data.json") &&
      scaffoldProject?.issues.length === 0,
    JSON.stringify(scaffoldProject?.issues)
  );
  const scaffoldModels = mod.loadProjectModels(scaffoldProject);
  check(
    "scaffolded model loads through loadProjectModels",
    scaffoldModels.errors.length === 0 &&
      eq(scaffoldModels.get("dataset-deck-report"), model)
  );
  check(
    "scaffolded sample reads through projectSampleData",
    eq(mod.projectSampleData(scaffoldProject)?.data, scaffoldSample)
  );

  const noSampleRoot = path.join(tmp, "scaffold-nosample");
  const noSample = mod.scaffoldProject(noSampleRoot, { modelId: "orders", model });
  check(
    "sample is optional",
    noSample.sampleWritten === false &&
      !fs.existsSync(noSample.sampleDataPath) &&
      fs.existsSync(noSample.configPath) &&
      mod.projectSampleData(mod.findProject(noSampleRoot, noSampleRoot))?.exists === false
  );

  const customRoot = path.join(tmp, "scaffold-custom");
  const custom = mod.scaffoldProject(customRoot, {
    modelId: "orders",
    model,
    modelDir: "shared/models",
    sampleData: "data/sample.json",
    sample: { a: 1 },
  });
  check(
    "custom model_dir/sample_data are written and resolved",
    custom.modelDir === path.join(customRoot, "shared", "models") &&
      custom.sampleDataPath === path.join(customRoot, "data", "sample.json") &&
      fs.existsSync(custom.modelPath) &&
      fs.existsSync(custom.sampleDataPath)
  );
  const customProject = mod.findProject(customRoot, customRoot);
  check(
    "custom [data] paths round-trip through findProject",
    customProject?.modelDir === custom.modelDir &&
      customProject?.sampleDataPath === custom.sampleDataPath &&
      customProject?.issues.length === 0
  );

  // In-memory write IO: temp + rename for every final file, manifest last.
  const memRoot = path.join(workspaceRoot, "scaffold-mem");
  const memFiles = new Map();
  const memOps = [];
  const memWriteIo = {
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
  };
  const memScaffold = mod.scaffoldProject(
    memRoot,
    { modelId: "orders", model, sample: { a: 1 } },
    memWriteIo
  );
  check(
    "in-memory scaffold writes every final file",
    memFiles.has(memScaffold.configPath) &&
      memFiles.has(memScaffold.modelPath) &&
      memFiles.has(memScaffold.sampleDataPath) &&
      memFiles.size === 3
  );
  const writeOps = memOps.filter((entry) => entry[0] === "write");
  const renameOps = memOps.filter((entry) => entry[0] === "rename");
  check(
    "in-memory scaffold writes temp files and renames atomically-ish",
    writeOps.length === 3 &&
      writeOps.every((entry) => entry[1].endsWith(".tmp")) &&
      renameOps.length === 3 &&
      renameOps.every((entry, index) => entry[1] === writeOps[index][1])
  );
  check(
    "in-memory scaffold renames model, sample then manifest last",
    eq(
      renameOps.map((entry) => entry[2]),
      [memScaffold.modelPath, memScaffold.sampleDataPath, memScaffold.configPath]
    )
  );
  check(
    "in-memory scaffold creates root and model directories",
    memOps.some((entry) => entry[0] === "mkdir" && entry[1] === path.resolve(memRoot)) &&
      memOps.some((entry) => entry[0] === "mkdir" && entry[1] === path.resolve(memScaffold.modelDir))
  );

  let threw = false;
  try {
    mod.scaffoldProject(path.join(tmp, "bad-id"), { modelId: "bad id", model });
  } catch {
    threw = true;
  }
  check("scaffold rejects an invalid modelId", threw);

  threw = false;
  try {
    mod.scaffoldProject(path.join(tmp, "bad-model"), {
      modelId: "orders",
      model: { version: 1, root: { name: "x", kind: "table" } },
    });
  } catch {
    threw = true;
  }
  check("scaffold rejects an invalid model contract", threw);

  threw = false;
  try {
    mod.scaffoldProject(path.join(tmp, "bad-dir"), {
      modelId: "orders",
      model,
      modelDir: "../escape",
    });
  } catch {
    threw = true;
  }
  check("scaffold rejects an invalid modelDir", threw);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nproject workspace checks passed");
