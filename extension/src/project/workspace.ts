// Project/workspace core for D021 (W5): a project is the folder containing the
// nearest `rpt-studio.toml` above a reportset (the D020 walk-up, bounded by the
// workspace root). Pure and `vscode`-free: file IO sits behind the small
// `ProjectIo` / `ProjectWriteIo` boundaries so the extension host, the MCP
// server and the unit tests share one implementation.
//
// Contract highlights (docs/DECISIONS.md D021, rpts-v2 §9.1):
// - no config above the reportset = single-report mode (unchanged);
// - `[data] model_dir` (default `models/`) and `[data] sample_data` (default
//   `sample-data.json`) are project-relative POSIX paths; an invalid value is a
//   located `config.value` issue and disables that shared lookup;
// - a project model is `<model_dir>/<modelId>.model.json`, the exact D019
//   `{ version: 1, root }` contract; ids match `^[A-Za-z0-9_-]+$`;
// - `dataSources[].modelRef` resolves to the inline `model` in a copy of the
//   IR (for validation/designer/export/runtime); the workspace `.rpts` keeps
//   `modelRef` for saving (`restoreModelRefs` or the caller's source IR);
// - sample precedence: report override > project sample > model-generated
//   sample > nothing.
import * as nodeFs from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { findConfigFile, locateKey, parseConfig } from "../config/parse";
import type { ConfigIssue, ProjectConfig } from "../config/parse";
import type { IrDataModel, IrDataSource, ProjectIR } from "../ir";
import {
  MODEL_CONTRACT_VERSION,
  isModelId,
  validateModelContract,
} from "./modelContract";

export { MODEL_ID_PATTERN, isModelId, validateModelContract } from "./modelContract";
export type { ModelContractIssue, ModelContractResult } from "./modelContract";

export const DEFAULT_MODEL_DIR = "models";
export const DEFAULT_SAMPLE_DATA = "sample-data.json";
export const MODEL_FILE_SUFFIX = ".model.json";
export const CONFIG_FILE_NAME = "rpt-studio.toml";

// ---------------------------------------------------------------------------
// Filesystem boundaries
// ---------------------------------------------------------------------------

/** The read-only filesystem boundary of the project core. */
export interface ProjectIo {
  exists(path: string): boolean;
  read(path: string): string | undefined;
  readDir?(path: string): string[] | undefined;
  /** Optional realpath resolution for containment checks (symlink escapes). */
  realpath?(path: string): string | undefined;
}

/** Node filesystem adapter (the extension host and MCP server use this). */
export function nodeProjectIo(): ProjectIo {
  return {
    exists(path) {
      try {
        return nodeFs.existsSync(path);
      } catch {
        return false;
      }
    },
    read(path) {
      try {
        return nodeFs.readFileSync(path, "utf8");
      } catch {
        return undefined;
      }
    },
    readDir(path) {
      try {
        return nodeFs.readdirSync(path);
      } catch {
        return undefined;
      }
    },
    realpath(path) {
      try {
        return nodeFs.realpathSync(path);
      } catch {
        return undefined;
      }
    },
  };
}

/** The write boundary used by `scaffoldProject` (atomic-ish writes). */
export interface ProjectWriteIo {
  mkdirp(path: string): void;
  writeText(path: string, text: string): void;
  rename?(from: string, to: string): void;
  exists?(path: string): boolean;
}

/** Node write adapter: recursive mkdir and write-to-temp + rename. */
export function nodeProjectWriteIo(): ProjectWriteIo {
  return {
    mkdirp(path) {
      nodeFs.mkdirSync(path, { recursive: true });
    },
    writeText(path, text) {
      nodeFs.writeFileSync(path, text, "utf8");
    },
    rename(from, to) {
      nodeFs.renameSync(from, to);
    },
    exists(path) {
      try {
        return nodeFs.existsSync(path);
      } catch {
        return false;
      }
    },
  };
}

// ---------------------------------------------------------------------------
// Project manifest / resolution
// ---------------------------------------------------------------------------

export interface Project {
  /** Absolute folder containing `rpt-studio.toml`. */
  root: string;
  /** Absolute path of the project manifest. */
  configPath: string;
  /** Parsed config; undefined when the TOML is unreadable or fails to parse. */
  config?: ProjectConfig;
  /** Parse/config issues plus located `[data]` path validation issues. */
  issues: ConfigIssue[];
  /** Absolute validated model directory; undefined when `[data] model_dir` is invalid. */
  modelDir?: string;
  /** Absolute validated project sample path; undefined when `[data] sample_data` is invalid. */
  sampleDataPath?: string;
  /** Configured/default project-relative values (POSIX, even when invalid). */
  modelDirRelative: string;
  sampleDataRelative: string;
  modelDirValid: boolean;
  sampleDataValid: boolean;
  /** Filesystem boundary supplied to `findProject` (reused by later calls). */
  io?: ProjectIo;
}

export type ProjectDiagnosticCode =
  | "model.refUnresolved"
  | "model.refInvalid"
  | "model.refInlineConflict"
  | "sample.invalid";

/** One typed project/model diagnostic (D018: loud, structured, never silent). */
export interface ProjectDiagnostic {
  severity: "error" | "warning";
  code: ProjectDiagnosticCode | string;
  message: string;
  /** IR JSON path (`/dataSources/0/modelRef`) when applicable. */
  path?: string;
  /** Absolute filesystem path of the offending file when applicable. */
  file?: string;
  sourceId?: string;
  modelRef?: string;
  expected?: string;
  actual?: string;
  hint?: string;
}

/** D021 path grammar: relative POSIX path, safe segments, no traversal. */
export function isProjectRelativePath(value: unknown): value is string {
  if (typeof value !== "string" || value.length === 0) {
    return false;
  }
  if (value.startsWith("/") || value.includes("\\") || /^[A-Za-z]:/.test(value)) {
    return false;
  }
  const segments = value.split("/");
  return (
    segments.length > 0 &&
    segments.every(
      (segment) =>
        segment !== "." &&
        segment !== ".." &&
        /^[A-Za-z0-9][A-Za-z0-9 ._~-]*$/.test(segment)
    )
  );
}

function samePath(a: string, b: string): boolean {
  const left = resolve(a);
  const right = resolve(b);
  return process.platform === "win32"
    ? left.toLowerCase() === right.toLowerCase()
    : left === right;
}

function withinOrEqual(path: string, root: string): boolean {
  const rel = relative(resolve(root), resolve(path));
  return rel === "" || (!rel.startsWith("..") && !isAbsolute(rel));
}

function projectIo(project: Project, io?: ProjectIo): ProjectIo {
  return io ?? project.io ?? nodeProjectIo();
}

/** Realpath containment for an existing file; missing files are not escapes. */
function realpathInside(project: Project, io: ProjectIo, path: string): boolean {
  if (!io.realpath) {
    return true;
  }
  const realRoot = io.realpath(project.root);
  if (!realRoot) {
    return true;
  }
  const realTarget = io.realpath(path);
  if (!realTarget) {
    return true;
  }
  return withinOrEqual(realTarget, realRoot);
}

function resolveDataPath(
  root: string,
  text: string,
  config: ProjectConfig,
  issues: ConfigIssue[],
  key: "model_dir" | "sample_data",
  fallback: string,
  io: ProjectIo
): { relative: string; absolute?: string; valid: boolean } {
  const raw = key === "model_dir" ? config.data.modelDir : config.data.sampleData;
  // `parseConfig` drops a non-string value and records a located config.value
  // issue; do not silently replace that invalid value with the default.
  const typeError = issues.some(
    (entry) =>
      entry.code === "config.value" && entry.message.includes(`data.${key}`)
  );
  if (raw === undefined && typeError) {
    return { relative: fallback, valid: false };
  }
  const relativePath = raw ?? fallback;
  const at = locateKey(text, "data", key);
  if (!isProjectRelativePath(relativePath)) {
    issues.push({
      severity: "error",
      code: "config.value",
      message:
        `data.${key} must be a project-relative POSIX path ` +
        `(segments [A-Za-z0-9][A-Za-z0-9 ._~-]*, no leading /, no .., no drive, no backslash; got ${JSON.stringify(relativePath)})`,
      line: at.line,
      column: at.column,
    });
    return { relative: relativePath, valid: false };
  }
  const absolute = join(root, ...relativePath.split("/"));
  if (!withinOrEqual(absolute, root)) {
    issues.push({
      severity: "error",
      code: "config.value",
      message: `data.${key} escapes the project root`,
      line: at.line,
      column: at.column,
    });
    return { relative: relativePath, valid: false };
  }
  const realRoot = io.realpath?.(root);
  const realTarget = io.realpath?.(absolute);
  if (realRoot && realTarget && !withinOrEqual(realTarget, realRoot)) {
    issues.push({
      severity: "error",
      code: "config.value",
      message: `data.${key} escapes the project root through a symlink`,
      line: at.line,
      column: at.column,
    });
    return { relative: relativePath, valid: false };
  }
  return { relative: relativePath, absolute, valid: true };
}

/**
 * Finds the project owning `reportsetDir`: the nearest `rpt-studio.toml`
 * walking up to `workspaceRoot` (inclusive, never above it). Returns
 * `undefined` in single-report mode. The walk starts at the reportset's
 * project folder (container callers pass `projectRootPath`).
 */
export function findProject(
  reportsetDir: string,
  workspaceRoot: string,
  fsLike?: ProjectIo
): Project | undefined {
  const io = fsLike ?? nodeProjectIo();
  const configPath = findConfigFile(reportsetDir, workspaceRoot, (candidate) =>
    io.exists(candidate)
  );
  if (!configPath) {
    return undefined;
  }
  const root = dirname(resolve(configPath));
  const text = io.read(configPath);
  if (text === undefined) {
    return {
      root,
      configPath,
      issues: [
        {
          severity: "error",
          code: "config.parse",
          message: `cannot read ${configPath}`,
          line: 1,
          column: 1,
        },
      ],
      modelDirRelative: DEFAULT_MODEL_DIR,
      sampleDataRelative: DEFAULT_SAMPLE_DATA,
      modelDirValid: false,
      sampleDataValid: false,
      io,
    };
  }
  const parsed = parseConfig(text, configPath);
  const issues = [...parsed.issues];
  if (!parsed.config) {
    return {
      root,
      configPath,
      issues,
      modelDirRelative: DEFAULT_MODEL_DIR,
      sampleDataRelative: DEFAULT_SAMPLE_DATA,
      modelDirValid: false,
      sampleDataValid: false,
      io,
    };
  }
  const model = resolveDataPath(
    root,
    text,
    parsed.config,
    issues,
    "model_dir",
    DEFAULT_MODEL_DIR,
    io
  );
  const sample = resolveDataPath(
    root,
    text,
    parsed.config,
    issues,
    "sample_data",
    DEFAULT_SAMPLE_DATA,
    io
  );
  return {
    root,
    configPath,
    config: parsed.config,
    issues,
    modelDir: model.absolute,
    sampleDataPath: sample.absolute,
    modelDirRelative: model.relative,
    sampleDataRelative: sample.relative,
    modelDirValid: model.valid,
    sampleDataValid: sample.valid,
    io,
  };
}

/** Absolute `<project>/<model_dir>/<modelId>.model.json`, or undefined when invalid. */
export function projectModelPath(
  project: Project,
  modelId: string
): string | undefined {
  if (!project.modelDir || !project.modelDirValid || !isModelId(modelId)) {
    return undefined;
  }
  const file = join(project.modelDir, `${modelId}${MODEL_FILE_SUFFIX}`);
  return withinOrEqual(file, project.root) ? file : undefined;
}

// ---------------------------------------------------------------------------
// Project models
// ---------------------------------------------------------------------------

/** A map id -> model carrying the tolerant scan diagnostics. */
export interface ProjectModels extends Map<string, IrDataModel> {
  readonly errors: ProjectDiagnostic[];
}

function modelMap(errors: ProjectDiagnostic[]): ProjectModels {
  const map = new Map<string, IrDataModel>() as ProjectModels;
  Object.defineProperty(map, "errors", {
    value: errors,
    enumerable: false,
    writable: false,
  });
  return map;
}

interface ParsedModelFile {
  model?: IrDataModel;
  message?: string;
}

function parseModelText(text: string): ParsedModelFile {
  let raw: unknown;
  try {
    raw = JSON.parse(text) as unknown;
  } catch (err) {
    return {
      message: `not valid JSON: ${err instanceof Error ? err.message : String(err)}`,
    };
  }
  const result = validateModelContract(raw);
  if (!result.model) {
    return {
      message: result.issues
        .map((entry) => `${entry.path || "/"}: ${entry.message}`)
        .join("; "),
    };
  }
  return { model: result.model };
}

/**
 * Reads `<project>/<model_dir>/*.model.json` and returns a map id -> model.
 * Invalid/unreadable files are tolerated (they do not throw): each yields a
 * typed `model.refInvalid` diagnostic on the map's `errors` array.
 */
export function loadProjectModels(
  project: Project,
  io?: ProjectIo
): ProjectModels {
  const errors: ProjectDiagnostic[] = [];
  const models = modelMap(errors);
  if (!project.modelDir || !project.modelDirValid) {
    return models;
  }
  const fs = projectIo(project, io);
  if (!fs.readDir) {
    return models;
  }
  const entries = fs.readDir(project.modelDir);
  if (!entries) {
    return models;
  }
  const files = entries
    .filter((entry) => entry.endsWith(MODEL_FILE_SUFFIX))
    .sort();
  for (const name of files) {
    const id = name.slice(0, -MODEL_FILE_SUFFIX.length);
    const file = join(project.modelDir, name);
    if (!isModelId(id)) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message:
          `model file "${name}" has an invalid model id; expected ` +
          `<id>${MODEL_FILE_SUFFIX} with id matching ^[A-Za-z0-9_-]+$`,
        file,
        modelRef: id,
      });
      continue;
    }
    if (!realpathInside(project, fs, file)) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message: `model file ${file} escapes the project root through a symlink`,
        file,
        modelRef: id,
      });
      continue;
    }
    const text = fs.read(file);
    if (text === undefined) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message: `model file ${file} is unreadable`,
        file,
        modelRef: id,
      });
      continue;
    }
    const parsed = parseModelText(text);
    if (!parsed.model) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message: `model file ${file} is invalid: ${parsed.message ?? "contract violation"}`,
        file,
        modelRef: id,
      });
      continue;
    }
    models.set(id, parsed.model);
  }
  return models;
}

// ---------------------------------------------------------------------------
// Report modelRef resolution
// ---------------------------------------------------------------------------

/** A data source as read from disk: inline `model` xor project `modelRef`. */
export type ModelRefDataSource = IrDataSource & { modelRef?: string };
export type ModelRefProjectIR = Omit<ProjectIR, "dataSources"> & {
  dataSources: ModelRefDataSource[];
};

export interface ResolveReportOptions {
  io?: ProjectIo;
  /** Optional preloaded valid models (keyed by id); avoids re-reading files. */
  models?: ReadonlyMap<string, IrDataModel>;
}

export interface ResolvedReportIr {
  /**
   * Copy of the IR for designer/validation/export/runtime: every resolved
   * `modelRef` is replaced by the inline `model` (the `modelRef` key is
   * removed). Unresolved/invalid/conflicting sources stay as authored.
   */
  ir: ModelRefProjectIR;
  errors: ProjectDiagnostic[];
  warnings: ProjectDiagnostic[];
}

function cloneJson<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/**
 * Materializes `dataSources[].modelRef` into a copy of the IR with inline
 * `model` for validation, binding diagnostics, designer, export and runtime.
 * The original IR is never mutated (keep it for saving the workspace `.rpts`;
 * `restoreModelRefs` rebuilds the linked form from a resolved copy).
 *
 * Diagnostics (errors): `model.refInlineConflict`, `model.refInvalid` (bad id
 * or unreadable/invalid model file), `model.refUnresolved` (no project, invalid
 * project model_dir, or missing model file). Nothing is guessed or silently
 * dropped.
 */
export function resolveReportModelRefs(
  ir: ProjectIR | ModelRefProjectIR,
  project: Project | undefined,
  options: ResolveReportOptions = {}
): ResolvedReportIr {
  const copy = cloneJson(ir) as ModelRefProjectIR;
  const errors: ProjectDiagnostic[] = [];
  const warnings: ProjectDiagnostic[] = [];
  const sources = copy.dataSources ?? [];
  for (let index = 0; index < sources.length; index++) {
    const source = sources[index];
    if (source.modelRef === undefined) {
      continue;
    }
    const irPath = `/dataSources/${index}/modelRef`;
    const rawRef: unknown = source.modelRef;
    if (source.model !== undefined) {
      errors.push({
        severity: "error",
        code: "model.refInlineConflict",
        message:
          `data source "${source.id}" carries both inline model and modelRef; ` +
          `use inline model xor project modelRef`,
        path: irPath,
        sourceId: source.id,
        modelRef: typeof rawRef === "string" ? rawRef : String(rawRef),
      });
      continue;
    }
    if (!isModelId(rawRef)) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message:
          `modelRef ${JSON.stringify(rawRef)} is not a valid model id ` +
          `(expected ^[A-Za-z0-9_-]+$)`,
        path: irPath,
        sourceId: source.id,
        expected: "^[A-Za-z0-9_-]+$",
        actual: String(rawRef),
      });
      continue;
    }
    const modelRef = rawRef;
    if (!project) {
      errors.push({
        severity: "error",
        code: "model.refUnresolved",
        message:
          `modelRef "${modelRef}" cannot resolve: no rpt-studio.toml project ` +
          `above the reportset (single-report mode)`,
        path: irPath,
        sourceId: source.id,
        modelRef,
      });
      continue;
    }
    if (!project.modelDir || !project.modelDirValid) {
      errors.push({
        severity: "error",
        code: "model.refUnresolved",
        message:
          `modelRef "${modelRef}" cannot resolve: the project [data] model_dir ` +
          `is invalid or the config is unreadable (${project.configPath})`,
        path: irPath,
        sourceId: source.id,
        modelRef,
        file: project.configPath,
      });
      continue;
    }
    const file = projectModelPath(project, modelRef);
    if (!file) {
      errors.push({
        severity: "error",
        code: "model.refInvalid",
        message: `modelRef "${modelRef}" resolves outside the project root`,
        path: irPath,
        sourceId: source.id,
        modelRef,
      });
      continue;
    }
    let model: IrDataModel | undefined = options.models?.get(modelRef);
    if (!model) {
      const fs = projectIo(project, options.io);
      if (!fs.exists(file)) {
        errors.push({
          severity: "error",
          code: "model.refUnresolved",
          message: `modelRef "${modelRef}" cannot resolve: ${file} does not exist`,
          path: irPath,
          sourceId: source.id,
          modelRef,
          file,
        });
        continue;
      }
      if (!realpathInside(project, fs, file)) {
        errors.push({
          severity: "error",
          code: "model.refInvalid",
          message: `model file ${file} escapes the project root through a symlink`,
          path: irPath,
          sourceId: source.id,
          modelRef,
          file,
        });
        continue;
      }
      const text = fs.read(file);
      if (text === undefined) {
        errors.push({
          severity: "error",
          code: "model.refInvalid",
          message: `model file ${file} is unreadable`,
          path: irPath,
          sourceId: source.id,
          modelRef,
          file,
        });
        continue;
      }
      const parsed = parseModelText(text);
      if (!parsed.model) {
        errors.push({
          severity: "error",
          code: "model.refInvalid",
          message: `model file ${file} is invalid: ${parsed.message ?? "contract violation"}`,
          path: irPath,
          sourceId: source.id,
          modelRef,
          file,
        });
        continue;
      }
      model = parsed.model;
    }
    if (!model) {
      continue;
    }
    // Materialize in memory: drop modelRef so invariant 29 (xor) holds on the
    // resolved IR, and attach a defensive copy of the project model.
    delete source.modelRef;
    source.model = cloneJson(model);
  }
  return { ir: copy, errors, warnings };
}

/**
 * Rebuilds the workspace save form from a resolved IR: for every source that
 * originally carried `modelRef` (and no inline model), removes the
 * materialized inline `model` and restores the original `modelRef`. Other
 * edits in `resolvedIr` are preserved. Callers may instead keep and save the
 * original source IR directly; explicit link/detach commands should update
 * that topology explicitly rather than relying on this restore.
 */
export function restoreModelRefs(
  resolvedIr: ProjectIR | ModelRefProjectIR,
  originalIr: ProjectIR | ModelRefProjectIR
): ModelRefProjectIR {
  const copy = cloneJson(resolvedIr) as ModelRefProjectIR;
  const originalById = new Map<string, ModelRefDataSource>();
  for (const source of originalIr.dataSources ?? []) {
    if (!originalById.has(source.id)) {
      originalById.set(source.id, source as ModelRefDataSource);
    }
  }
  const originalSources = originalIr.dataSources ?? [];
  copy.dataSources = (copy.dataSources ?? []).map((source, index) => {
    const original =
      originalById.get(source.id) ??
      (originalSources[index]?.id === source.id
        ? (originalSources[index] as ModelRefDataSource)
        : undefined);
    if (
      original &&
      original.modelRef !== undefined &&
      original.model === undefined
    ) {
      delete source.model;
      source.modelRef = original.modelRef;
    }
    return source;
  });
  return copy;
}

// ---------------------------------------------------------------------------
// Sample data
// ---------------------------------------------------------------------------

export interface ProjectSampleData {
  /** Absolute path of the configured project sample file. */
  path: string;
  /** true when the file exists on disk. */
  exists: boolean;
  /** Parsed JSON sample when the file exists and is valid. */
  data?: unknown;
  /** Typed diagnostic when the file exists but is unreadable or not JSON. */
  error?: ProjectDiagnostic;
}

/**
 * Reads the project's shared sample at `<project-root>/<data.sample_data>`
 * (default `sample-data.json`). Returns undefined when there is no project or
 * the configured sample_data path is invalid; a missing file is
 * `{ exists: false }`; an unreadable/invalid file carries a typed
 * `sample.invalid` diagnostic (never a silent fallback).
 */
export function projectSampleData(
  project: Project | undefined,
  io?: ProjectIo
): ProjectSampleData | undefined {
  if (!project || !project.sampleDataPath || !project.sampleDataValid) {
    return undefined;
  }
  const path = project.sampleDataPath;
  const fs = projectIo(project, io);
  if (!fs.exists(path)) {
    return { path, exists: false };
  }
  if (!realpathInside(project, fs, path)) {
    return {
      path,
      exists: true,
      error: {
        severity: "error",
        code: "sample.invalid",
        message: `project sample ${path} escapes the project root through a symlink`,
        file: path,
      },
    };
  }
  const text = fs.read(path);
  if (text === undefined) {
    return {
      path,
      exists: true,
      error: {
        severity: "error",
        code: "sample.invalid",
        message: `project sample ${path} is unreadable`,
        file: path,
      },
    };
  }
  try {
    const data = JSON.parse(text) as unknown;
    return { path, exists: true, data };
  } catch (err) {
    return {
      path,
      exists: true,
      error: {
        severity: "error",
        code: "sample.invalid",
        message: `project sample ${path} is not valid JSON: ${
          err instanceof Error ? err.message : String(err)
        }`,
        file: path,
      },
    };
  }
}

export type SampleOrigin = "report" | "project" | "model" | "none";

export interface SamplePrecedenceInput {
  /** Report container/sealed companion override (highest). */
  reportSample?: unknown;
  /** Project shared sample (`projectSampleData(project)?.data`). */
  projectSample?: unknown;
  /** Deterministic model-generated sample over the resolved IR (lowest). */
  modelSample?: unknown | (() => unknown);
}

export interface SampleSelection {
  data?: unknown;
  origin: SampleOrigin;
}

/**
 * D021 sample precedence, highest first: report container override > project
 * sample > model-generated sample > nothing. `undefined` means absent; a model
 * sample thunk is only invoked when the higher-precedence sources are absent.
 */
export function samplePrecedence(input: SamplePrecedenceInput): SampleSelection {
  if (input.reportSample !== undefined) {
    return { data: input.reportSample, origin: "report" };
  }
  if (input.projectSample !== undefined) {
    return { data: input.projectSample, origin: "project" };
  }
  const model =
    typeof input.modelSample === "function"
      ? (input.modelSample as () => unknown)()
      : input.modelSample;
  if (model !== undefined) {
    return { data: model, origin: "model" };
  }
  return { origin: "none" };
}

// ---------------------------------------------------------------------------
// Project scaffolding
// ---------------------------------------------------------------------------

export interface ScaffoldProjectOptions {
  modelId: string;
  model: IrDataModel;
  sample?: unknown;
  /** Optional project-relative model folder (default `models`). */
  modelDir?: string;
  /** Optional project-relative sample file (default `sample-data.json`). */
  sampleData?: string;
}

export interface ScaffoldProjectResult {
  root: string;
  configPath: string;
  modelDir: string;
  modelPath: string;
  sampleDataPath: string;
  sampleWritten: boolean;
  /** Files written, in write order (manifest last). */
  written: string[];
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

function scaffoldConfigText(modelDir: string, sampleData: string): string {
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
 * Creates a minimal project at `projectRoot`: `rpt-studio.toml` with
 * `[data] model_dir` / `sample_data`, `models/<modelId>.model.json` and the
 * optional shared sample file. Writes are atomic-ish (temp + rename when the
 * write IO supports rename) and the manifest is written last so a partial
 * scaffold never claims the folder as a project. The caller's node fs is the
 * default; tests pass an in-memory `ProjectWriteIo`.
 */
export function scaffoldProject(
  projectRoot: string,
  options: ScaffoldProjectOptions,
  io: ProjectWriteIo = nodeProjectWriteIo()
): ScaffoldProjectResult {
  const root = resolve(projectRoot);
  if (!isModelId(options.modelId)) {
    throw new Error(
      `invalid modelId ${JSON.stringify(options.modelId)}: expected ^[A-Za-z0-9_-]+$`
    );
  }
  const modelDirRelative = options.modelDir ?? DEFAULT_MODEL_DIR;
  const sampleDataRelative = options.sampleData ?? DEFAULT_SAMPLE_DATA;
  if (!isProjectRelativePath(modelDirRelative)) {
    throw new Error(
      `invalid modelDir ${JSON.stringify(modelDirRelative)}: expected a project-relative POSIX path`
    );
  }
  if (!isProjectRelativePath(sampleDataRelative)) {
    throw new Error(
      `invalid sampleData ${JSON.stringify(sampleDataRelative)}: expected a project-relative POSIX path`
    );
  }
  const validation = validateModelContract(options.model);
  if (!validation.model) {
    throw new Error(
      `invalid model: ${validation.issues
        .map((entry) => `${entry.path || "/"}: ${entry.message}`)
        .join("; ")}`
    );
  }
  const model = validation.model;
  const modelDir = join(root, ...modelDirRelative.split("/"));
  const sampleDataPath = join(root, ...sampleDataRelative.split("/"));
  const modelPath = join(
    modelDir,
    `${options.modelId}${MODEL_FILE_SUFFIX}`
  );
  if (
    !withinOrEqual(modelDir, root) ||
    !withinOrEqual(sampleDataPath, root) ||
    !withinOrEqual(modelPath, root)
  ) {
    throw new Error("scaffold paths escape the project root");
  }
  const configPath = join(root, CONFIG_FILE_NAME);
  const written: string[] = [];

  io.mkdirp(root);
  io.mkdirp(modelDir);
  writeAtomic(io, modelPath, `${JSON.stringify(model, null, 2)}\n`);
  written.push(modelPath);

  let sampleWritten = false;
  if (options.sample !== undefined) {
    io.mkdirp(dirname(sampleDataPath));
    writeAtomic(io, sampleDataPath, `${JSON.stringify(options.sample, null, 2)}\n`);
    written.push(sampleDataPath);
    sampleWritten = true;
  }

  writeAtomic(
    io,
    configPath,
    scaffoldConfigText(modelDirRelative, sampleDataRelative)
  );
  written.push(configPath);

  return {
    root,
    configPath,
    modelDir,
    modelPath,
    sampleDataPath,
    sampleWritten,
    written,
  };
}

// Keep the contract version import meaningful for callers checking a model's
// version without importing modelContract directly.
export { MODEL_CONTRACT_VERSION };
