// Extension-host adapter over the pure D021 project core (`workspace.ts`).
//
// Everything here is `vscode`-free so the designer, the command layer, the
// batch commands and the unit tests share one implementation. Paths are
// plain filesystem paths; the extension host passes `workspaceRoot().fsPath`
// and the reportset's project folder (containers point one level up).
import * as nodeFs from "node:fs";
import { dirname, join, parse, resolve } from "node:path";
import type { ProjectIR } from "../ir";
import { projectRootPath, type ReportsetForm } from "../reportsetPaths";
import {
  CONFIG_FILE_NAME,
  DEFAULT_MODEL_DIR,
  DEFAULT_SAMPLE_DATA,
  MODEL_FILE_SUFFIX,
  findProject,
  isModelId,
  nodeProjectWriteIo,
  projectSampleData,
  resolveReportModelRefs,
  restoreModelRefs,
  samplePrecedence,
  scaffoldProject,
  validateModelContract,
  type ModelRefProjectIR,
  type Project,
  type ProjectDiagnostic,
  type ProjectIo,
  type ProjectWriteIo,
  type SampleSelection,
} from "./workspace";

/** The path-only shape of a `ReportsetRef` (container roots point inside). */
export interface ReportsetFolderRef {
  id: string;
  form: ReportsetForm;
  /** `ReportsetRef.root.fsPath`. */
  rootPath: string;
}

/** The folder that owns the reportset project (container points one level up). */
export function projectFolderForRef(ref: ReportsetFolderRef): string {
  return resolve(
    projectRootPath({
      id: ref.id,
      form: ref.form,
      rootPath: resolve(ref.rootPath),
    })
  );
}

/**
 * The walk stop: the explicit workspace root when the host provides one, or
 * the filesystem root as a convenience default (nearest config still wins).
 * The extension always passes `workspaceRoot().fsPath` to preserve the bound.
 */
function projectWalkStop(folder: string, workspaceRootPath?: string): string {
  if (workspaceRootPath && workspaceRootPath.length > 0) {
    return resolve(workspaceRootPath);
  }
  return parse(folder).root;
}

/** Resolves the reportset folder (or a plain folder) to its owning project. */
export function projectForReportset(
  target: ReportsetFolderRef | string,
  workspaceRootPath?: string,
  io?: ProjectIo
): Project | undefined {
  const folder =
    typeof target === "string" ? resolve(target) : projectFolderForRef(target);
  const stop = projectWalkStop(folder, workspaceRootPath);
  return findProject(folder, stop, io);
}

/** `true` when any data source carries a `modelRef` key. */
export function hasModelRefs(ir: ProjectIR | ModelRefProjectIR): boolean {
  return (ir.dataSources ?? []).some(
    (source) => (source as { modelRef?: unknown }).modelRef !== undefined
  );
}

export interface MaterializeReportModelsOptions {
  /** Precomputed project (avoids another config walk). */
  project?: Project;
  io?: ProjectIo;
}

export interface MaterializedReportModels {
  ir: ProjectIR;
  errors: ProjectDiagnostic[];
  warnings: ProjectDiagnostic[];
  project?: Project;
}

/**
 * Materializes `dataSources[].modelRef` into a copy of the IR with inline
 * models for designer/validation/export/runtime. With no project or no
 * `modelRef` the original IR object is returned unchanged (single-report
 * compatibility). Unresolved/invalid/conflicting refs stay as authored and
 * surface as typed diagnostics; nothing is guessed or dropped.
 */
export function materializeReportModels(
  ir: ProjectIR | ModelRefProjectIR,
  reportsetDir: string,
  workspaceRootPath?: string,
  options: MaterializeReportModelsOptions = {}
): MaterializedReportModels {
  const project =
    options.project ??
    projectForReportset(reportsetDir, workspaceRootPath, options.io);
  if (!hasModelRefs(ir)) {
    return { ir: ir as ProjectIR, errors: [], warnings: [], project };
  }
  const resolved = resolveReportModelRefs(ir, project, { io: options.io });
  if (!project) {
    // Single-report mode: nothing can resolve; keep the original IR unchanged
    // and still report every unresolved reference loudly.
    return {
      ir: ir as ProjectIR,
      errors: resolved.errors,
      warnings: resolved.warnings,
      project: undefined,
    };
  }
  return {
    ir: resolved.ir as ProjectIR,
    errors: resolved.errors,
    warnings: resolved.warnings,
    project,
  };
}

/**
 * Rebuilds the workspace `.rpts` save form from a resolved IR: sources that
 * were linked keep `modelRef` and drop the materialized inline model; other
 * edits are preserved.
 */
export function restoreLinkedModelRefs(
  resolvedIr: ProjectIR,
  originalIr: ProjectIR | ModelRefProjectIR
): ProjectIR {
  return restoreModelRefs(resolvedIr, originalIr) as ProjectIR;
}

export interface ReportsetSampleSelection extends SampleSelection {
  project?: Project;
  projectSamplePath?: string;
  /** Typed `sample.invalid` diagnostic when the project sample is unreadable. */
  error?: ProjectDiagnostic;
}

/**
 * D021 sample precedence for one reportset: report override > project shared
 * sample (`[data] sample_data`) > model-generated sample (lowest, lazy).
 */
export function sampleDataForReportset(
  reportsetDir: string,
  reportSample: unknown,
  modelSample?: unknown | (() => unknown),
  workspaceRootPath?: string,
  options: MaterializeReportModelsOptions = {}
): ReportsetSampleSelection {
  const project =
    options.project ??
    projectForReportset(reportsetDir, workspaceRootPath, options.io);
  const projectSample = projectSampleData(project, options.io);
  const selection = samplePrecedence({
    reportSample,
    projectSample:
      projectSample && projectSample.exists && !projectSample.error
        ? projectSample.data
        : undefined,
    modelSample,
  });
  return {
    ...selection,
    project,
    projectSamplePath: projectSample?.path,
    ...(projectSample?.error ? { error: projectSample.error } : {}),
  };
}

// ---------------------------------------------------------------------------
// Batch convert project creation (D021 W5.5 basic)
// ---------------------------------------------------------------------------

export interface EnsureBatchProjectOptions {
  /** First converted report's IR: its data source models seed `models/`. */
  ir?: ProjectIR;
  /** Shared sample data when available (written to `[data] sample_data`). */
  sample?: unknown;
  /** Project-relative model folder (default `models`). */
  modelDir?: string;
  /** Project-relative sample file (default `sample-data.json`). */
  sampleData?: string;
  /** Injectable write boundary (tests). */
  io?: ProjectWriteIo;
}

export interface EnsureBatchProjectResult {
  /** `true` when this call wrote the manifest (no `rpt-studio.toml` existed). */
  created: boolean;
  root: string;
  configPath: string;
  modelDir: string;
  modelPaths: string[];
  sampleDataPath: string;
  sampleWritten: boolean;
  skippedReason?: "exists";
}

function sanitizeModelId(raw: string, fallback: string): string {
  const cleaned = raw
    .trim()
    .replace(/[^A-Za-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return isModelId(cleaned) ? cleaned : fallback;
}

function uniqueModelId(base: string, used: Set<string>): string {
  if (!used.has(base)) {
    return base;
  }
  let index = 2;
  while (used.has(`${base}-${index}`) || !isModelId(`${base}-${index}`)) {
    index += 1;
  }
  return `${base}-${index}`;
}

function writeAtomic(io: ProjectWriteIo, target: string, text: string): void {
  if (io.rename) {
    const temp = `${target}.tmp`;
    io.writeText(temp, text);
    io.rename(temp, target);
  } else {
    io.writeText(target, text);
  }
}

function batchConfigText(modelDir: string, sampleData: string): string {
  return (
    `# rpt-studio project configuration (D020 + D021).\n` +
    `version = 1\n` +
    `\n` +
    `[data]\n` +
    `model_dir = "${modelDir}"\n` +
    `sample_data = "${sampleData}"\n`
  );
}

/**
 * Ensures the batch output folder is a project: when `rpt-studio.toml` is
 * absent, writes it with the default `[data] model_dir` / `sample_data`
 * paths, creates `models/` and writes the first converted report's valid data
 * source models as `<modelId>.model.json` (via `scaffoldProject`) plus the
 * shared sample when available. Existing projects are left untouched.
 */
export function ensureBatchProject(
  batchDir: string,
  options: EnsureBatchProjectOptions = {}
): EnsureBatchProjectResult {
  const io = options.io ?? nodeProjectWriteIo();
  const root = resolve(batchDir);
  const modelDirRelative = options.modelDir ?? DEFAULT_MODEL_DIR;
  const sampleDataRelative = options.sampleData ?? DEFAULT_SAMPLE_DATA;
  const configPath = join(root, CONFIG_FILE_NAME);
  const modelDir = join(root, ...modelDirRelative.split("/"));
  const sampleDataPath = join(root, ...sampleDataRelative.split("/"));
  const exists = io.exists ? io.exists(configPath) : nodeFs.existsSync(configPath);
  if (exists) {
    return {
      created: false,
      root,
      configPath,
      modelDir,
      modelPaths: [],
      sampleDataPath,
      sampleWritten: false,
      skippedReason: "exists",
    };
  }

  const models: Array<{ id: string; model: unknown }> = [];
  const used = new Set<string>();
  const sources = options.ir?.dataSources ?? [];
  for (const source of sources) {
    const raw = (source as { model?: unknown }).model;
    if (!raw || typeof raw !== "object") {
      continue;
    }
    const validation = validateModelContract(raw);
    if (!validation.model) {
      continue;
    }
    const id = uniqueModelId(
      sanitizeModelId(source.id, `model-${models.length + 1}`),
      used
    );
    used.add(id);
    models.push({ id, model: validation.model });
  }

  if (models.length > 0) {
    const first = models[0];
    const extraPaths: string[] = [];
    if (models.length > 1) {
      // Write extra models before the manifest (which scaffoldProject writes
      // last) so a partial scaffold never claims the folder as a project.
      io.mkdirp(modelDir);
      for (const entry of models.slice(1)) {
        const file = join(modelDir, `${entry.id}${MODEL_FILE_SUFFIX}`);
        writeAtomic(io, file, `${JSON.stringify(entry.model, null, 2)}\n`);
        extraPaths.push(file);
      }
    }
    const scaffolded = scaffoldProject(
      root,
      {
        modelId: first.id,
        model: first.model as Parameters<typeof scaffoldProject>[1]["model"],
        sample: options.sample,
        modelDir: modelDirRelative,
        sampleData: sampleDataRelative,
      },
      io
    );
    return {
      created: true,
      root: scaffolded.root,
      configPath: scaffolded.configPath,
      modelDir: scaffolded.modelDir,
      modelPaths: [scaffolded.modelPath, ...extraPaths],
      sampleDataPath: scaffolded.sampleDataPath,
      sampleWritten: scaffolded.sampleWritten,
    };
  }

  // No model yet: still create the project manifest and the models/ folder so
  // the batch output can be linked later; write the shared sample only when
  // one is available (never a fabricated override).
  io.mkdirp(root);
  io.mkdirp(modelDir);
  let sampleWritten = false;
  if (options.sample !== undefined) {
    io.mkdirp(dirname(sampleDataPath));
    writeAtomic(io, sampleDataPath, `${JSON.stringify(options.sample, null, 2)}\n`);
    sampleWritten = true;
  }
  writeAtomic(io, configPath, batchConfigText(modelDirRelative, sampleDataRelative));
  return {
    created: true,
    root,
    configPath,
    modelDir,
    modelPaths: [],
    sampleDataPath,
    sampleWritten,
  };
}
