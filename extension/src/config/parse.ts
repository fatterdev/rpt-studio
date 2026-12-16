// Project configuration (`rpt-studio.toml`, D020 / WP34). Pure and
// `vscode`-free: the parser, the nearest-wins walk-up and the effective-config
// resolution. The host service (`config/service.ts`) supplies the filesystem;
// this module owns the format, the typed sections and the line/column issues.
//
// Rules (docs/PROJECT-CONFIG.md):
// - the nearest `rpt-studio.toml` above the reportset wins; there is no merge;
// - the walk stops at the workspace root and never goes above it;
// - a missing `version` warns and assumes 1; another version is an error;
// - unknown keys warn (forward compatibility), never fail the load;
// - no `[deploy]`, no secrets, no network.
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import type { IrPageSize } from "../ir";

// `smol-toml` ships ESM types plus a CJS `require` build; the extension bundles
// the CJS entry. A plain `require` keeps tsc out of the ESM/CJS type split and
// esbuild bundles the dependency into `dist/extension.js`.
const { parse: parseToml } = require("smol-toml") as {
  parse(text: string): Record<string, unknown>;
};

export const CONFIG_FILE_NAME = "rpt-studio.toml";
export const CONFIG_VERSION = 1;

export type ConfigSeverity = "error" | "warning";

/** One typed configuration problem, located in the source text. */
export interface ConfigIssue {
  severity: ConfigSeverity;
  /** `config.parse` | `config.version` | `config.value` | `config.unknownKey` */
  code: string;
  message: string;
  /** 1-based line. */
  line: number;
  /** 1-based column. */
  column: number;
}

export type ConfigPageSize =
  | "A0"
  | "A1"
  | "A2"
  | "A3"
  | "A4"
  | "A5"
  | "A6"
  | "Letter"
  | "Legal"
  | "Tabloid"
  | "Ledger";

export type ConfigOrientation = "portrait" | "landscape";
export type ConfigUnit = "mm" | "cm" | "in" | "pt" | "px";
export type ConfigExporter = "handlebars" | "razor" | "liquid" | "vue";
export type ConfigLocale = "en" | "it";
export type ConfigPagedJs = "local" | "cdn";

export interface ConfigMargin {
  top?: string;
  right?: string;
  bottom?: string;
  left?: string;
}

export interface ConfigDefaults {
  pageSize?: ConfigPageSize;
  orientation?: ConfigOrientation;
  margin?: ConfigMargin;
  unit?: ConfigUnit;
  grid?: number;
}

export interface ConfigExport {
  defaultExporter?: ConfigExporter;
  outDir?: string;
  razorNamespace?: string;
}

export interface ConfigBundle {
  outDir?: string;
  pagedjs?: ConfigPagedJs;
  sample?: boolean;
}

export interface ConfigBuild {
  root?: string;
  skip?: string[];
}

export interface ConfigUi {
  locale?: ConfigLocale;
}

export interface ConfigData {
  sampleData?: string;
  modelDir?: string;
}

/** The typed project configuration. Absent sections/keys stay undefined. */
export interface ProjectConfig {
  version: number;
  defaults: ConfigDefaults;
  export: ConfigExport;
  bundle: ConfigBundle;
  build: ConfigBuild;
  ui: ConfigUi;
  data: ConfigData;
  /** Unknown keys seen (warnings), kept for diagnostics. */
  unknown: string[];
  /** The file the config came from (absolute path or the test label). */
  file: string;
}

export interface ParsedConfig {
  config?: ProjectConfig;
  issues: ConfigIssue[];
}

export interface EffectiveConfig {
  config?: ProjectConfig;
  issues: ConfigIssue[];
  file?: string;
}

/** The filesystem boundary of the pure walk-up (the host service supplies it). */
export interface ConfigIo {
  exists(path: string): boolean;
  read(path: string): string | undefined;
}

const PAGE_SIZES: ConfigPageSize[] = [
  "A0",
  "A1",
  "A2",
  "A3",
  "A4",
  "A5",
  "A6",
  "Letter",
  "Legal",
  "Tabloid",
  "Ledger",
];
const ORIENTATIONS: ConfigOrientation[] = ["portrait", "landscape"];
const UNITS: ConfigUnit[] = ["mm", "cm", "in", "pt", "px"];
const EXPORTERS: ConfigExporter[] = ["handlebars", "razor", "liquid", "vue"];
const LOCALES: ConfigLocale[] = ["en", "it"];
const PAGEDJS: ConfigPagedJs[] = ["local", "cdn"];

/** The millimetre size of every preset (portrait). Ledger is landscape. */
export const PAGE_SIZE_MM: Record<ConfigPageSize, { width: number; height: number }> = {
  A0: { width: 841, height: 1189 },
  A1: { width: 594, height: 841 },
  A2: { width: 420, height: 594 },
  A3: { width: 297, height: 420 },
  A4: { width: 210, height: 297 },
  A5: { width: 148, height: 210 },
  A6: { width: 105, height: 148 },
  Letter: { width: 215.9, height: 279.4 },
  Legal: { width: 215.9, height: 355.6 },
  Tabloid: { width: 279.4, height: 431.8 },
  Ledger: { width: 431.8, height: 279.4 },
};

function issue(
  severity: ConfigSeverity,
  code: string,
  message: string,
  line = 1,
  column = 1
): ConfigIssue {
  return { severity, code, message, line: Math.max(1, line), column: Math.max(1, column) };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Best-effort line/column of a key: the `[table]` block first, then an inline
 * table occurrence on the same block (`margin = { top = "10" }`). Never throws;
 * an unlocatable key returns line 1, column 1.
 */
export function locateKey(
  text: string,
  table: string | undefined,
  key: string
): { line: number; column: number } {
  const lines = text.split(/\r?\n/);
  let current: string | undefined;
  const keyPattern = new RegExp(`^\\s*${escapeRegExp(key)}\\s*=`);
  const inlinePattern = new RegExp(`\\b${escapeRegExp(key)}\\s*=`);
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    const header = line.match(/^\s*\[([^\]]+)\]\s*(?:#.*)?$/);
    if (header) {
      current = header[1].trim();
      continue;
    }
    const inTable = table === undefined ? current === undefined : current === table;
    if (!inTable) {
      continue;
    }
    if (keyPattern.test(line)) {
      return { line: index + 1, column: line.indexOf(key) + 1 };
    }
    if (table !== undefined && inlinePattern.test(line)) {
      return { line: index + 1, column: line.indexOf(key) + 1 };
    }
  }
  return { line: 1, column: 1 };
}

function parseErrorIssue(err: unknown): ConfigIssue {
  if (isRecord(err)) {
    const line = typeof err.line === "number" ? err.line : 1;
    const column = typeof err.column === "number" ? err.column : 1;
    const message = err.message instanceof Error ? err.message.message : String(err.message ?? err);
    return issue("error", "config.parse", message, line, column);
  }
  return issue("error", "config.parse", String(err));
}

/** One typed section; a non-table value is a located error. */
function section(
  raw: Record<string, unknown>,
  name: string,
  text: string,
  issues: ConfigIssue[],
  unknown: string[]
): Record<string, unknown> | undefined {
  const value = raw[name];
  if (value === undefined) {
    return undefined;
  }
  if (!isRecord(value)) {
    const at = locateKey(text, undefined, name);
    issues.push(issue("error", "config.value", `[${name}] must be a table`, at.line, at.column));
    return undefined;
  }
  return value;
}

function unknownKeys(
  sectionName: string | undefined,
  value: Record<string, unknown>,
  known: string[],
  text: string,
  issues: ConfigIssue[],
  unknown: string[]
): void {
  for (const key of Object.keys(value)) {
    if (known.includes(key)) {
      continue;
    }
    unknown.push(sectionName ? `${sectionName}.${key}` : key);
    const at = locateKey(text, sectionName, key);
    issues.push(
      issue(
        "warning",
        "config.unknownKey",
        `unknown key "${sectionName ? `${sectionName}.` : ""}${key}" (ignored)`,
        at.line,
        at.column
      )
    );
  }
}

function readString(
  value: Record<string, unknown>,
  key: string,
  table: string,
  text: string,
  issues: ConfigIssue[],
  allowed?: readonly string[]
): string | undefined {
  const raw = value[key];
  if (raw === undefined) {
    return undefined;
  }
  const at = locateKey(text, table, key);
  if (typeof raw !== "string") {
    issues.push(issue("error", "config.value", `${table}.${key} must be a string`, at.line, at.column));
    return undefined;
  }
  if (allowed && !allowed.includes(raw)) {
    issues.push(
      issue(
        "error",
        "config.value",
        `${table}.${key} must be one of ${allowed.join(", ")} (got "${raw}")`,
        at.line,
        at.column
      )
    );
    return undefined;
  }
  return raw;
}

function readNumber(
  value: Record<string, unknown>,
  key: string,
  table: string,
  text: string,
  issues: ConfigIssue[],
  min?: number,
  max?: number
): number | undefined {
  const raw = value[key];
  if (raw === undefined) {
    return undefined;
  }
  const at = locateKey(text, table, key);
  if (typeof raw !== "number" || !Number.isFinite(raw)) {
    issues.push(issue("error", "config.value", `${table}.${key} must be a number`, at.line, at.column));
    return undefined;
  }
  if ((min !== undefined && raw < min) || (max !== undefined && raw > max)) {
    issues.push(
      issue(
        "error",
        "config.value",
        `${table}.${key} must be between ${min ?? "-∞"} and ${max ?? "∞"} (got ${raw})`,
        at.line,
        at.column
      )
    );
    return undefined;
  }
  return raw;
}

function readBoolean(
  value: Record<string, unknown>,
  key: string,
  table: string,
  text: string,
  issues: ConfigIssue[]
): boolean | undefined {
  const raw = value[key];
  if (raw === undefined) {
    return undefined;
  }
  const at = locateKey(text, table, key);
  if (typeof raw !== "boolean") {
    issues.push(issue("error", "config.value", `${table}.${key} must be true or false`, at.line, at.column));
    return undefined;
  }
  return raw;
}

function readStringArray(
  value: Record<string, unknown>,
  key: string,
  table: string,
  text: string,
  issues: ConfigIssue[]
): string[] | undefined {
  const raw = value[key];
  if (raw === undefined) {
    return undefined;
  }
  const at = locateKey(text, table, key);
  if (!Array.isArray(raw) || raw.some((entry) => typeof entry !== "string")) {
    issues.push(
      issue("error", "config.value", `${table}.${key} must be an array of strings`, at.line, at.column)
    );
    return undefined;
  }
  return raw as string[];
}

function readMargin(
  value: Record<string, unknown>,
  text: string,
  issues: ConfigIssue[]
): ConfigMargin | undefined {
  const raw = value.margin;
  if (raw === undefined) {
    return undefined;
  }
  const at = locateKey(text, "defaults", "margin");
  if (!isRecord(raw)) {
    issues.push(issue("error", "config.value", "defaults.margin must be a table", at.line, at.column));
    return undefined;
  }
  const margin: ConfigMargin = {};
  for (const side of ["top", "right", "bottom", "left"] as const) {
    const entry = raw[side];
    if (entry === undefined) {
      continue;
    }
    const sideAt = locateKey(text, "defaults", side);
    if (typeof entry !== "string" && typeof entry !== "number") {
      issues.push(
        issue("error", "config.value", `defaults.margin.${side} must be a string or number`, sideAt.line, sideAt.column)
      );
      continue;
    }
    const textValue = String(entry);
    const numeric = Number(textValue);
    if (!Number.isFinite(numeric) || numeric < 0) {
      issues.push(
        issue("error", "config.value", `defaults.margin.${side} must be a non-negative number (got "${textValue}")`, sideAt.line, sideAt.column)
      );
      continue;
    }
    margin[side] = textValue;
  }
  return margin;
}

/** Parses one `rpt-studio.toml` text. Never throws. */
export function parseConfig(text: string, file = CONFIG_FILE_NAME): ParsedConfig {
  let raw: unknown;
  try {
    raw = parseToml(text);
  } catch (err) {
    return { issues: [parseErrorIssue(err)] };
  }
  if (!isRecord(raw)) {
    return { issues: [issue("error", "config.parse", "the document must be a TOML table")] };
  }

  const issues: ConfigIssue[] = [];
  const unknown: string[] = [];

  // version: missing warns (assume 1), another version is an error.
  let version = CONFIG_VERSION;
  if (raw.version === undefined) {
    const at = locateKey(text, undefined, "version");
    issues.push(
      issue("warning", "config.version", `version is missing; assuming ${CONFIG_VERSION}`, at.line, at.column)
    );
  } else if (typeof raw.version !== "number" || !Number.isInteger(raw.version)) {
    const at = locateKey(text, undefined, "version");
    issues.push(issue("error", "config.version", "version must be an integer", at.line, at.column));
  } else if (raw.version !== CONFIG_VERSION) {
    const at = locateKey(text, undefined, "version");
    issues.push(
      issue(
        "error",
        "config.version",
        `unsupported version ${raw.version}; this extension supports ${CONFIG_VERSION}`,
        at.line,
        at.column
      )
    );
  } else {
    version = raw.version;
  }

  const defaultsRaw = section(raw, "defaults", text, issues, unknown);
  const exportRaw = section(raw, "export", text, issues, unknown);
  const bundleRaw = section(raw, "bundle", text, issues, unknown);
  const buildRaw = section(raw, "build", text, issues, unknown);
  const uiRaw = section(raw, "ui", text, issues, unknown);
  const dataRaw = section(raw, "data", text, issues, unknown);

  const knownTop = ["version", "defaults", "export", "bundle", "build", "ui", "data"];
  unknownKeys(undefined, raw, knownTop, text, issues, unknown);

  const config: ProjectConfig = {
    version,
    defaults: {},
    export: {},
    bundle: {},
    build: {},
    ui: {},
    data: {},
    unknown,
    file,
  };

  if (defaultsRaw) {
    unknownKeys("defaults", defaultsRaw, ["page_size", "orientation", "margin", "unit", "grid"], text, issues, unknown);
    config.defaults.pageSize = readString(
      defaultsRaw,
      "page_size",
      "defaults",
      text,
      issues,
      PAGE_SIZES
    ) as ConfigPageSize | undefined;
    config.defaults.orientation = readString(
      defaultsRaw,
      "orientation",
      "defaults",
      text,
      issues,
      ORIENTATIONS
    ) as ConfigOrientation | undefined;
    config.defaults.unit = readString(
      defaultsRaw,
      "unit",
      "defaults",
      text,
      issues,
      UNITS
    ) as ConfigUnit | undefined;
    config.defaults.grid = readNumber(defaultsRaw, "grid", "defaults", text, issues, 1, 24);
    config.defaults.margin = readMargin(defaultsRaw, text, issues);
  }

  if (exportRaw) {
    unknownKeys("export", exportRaw, ["default_exporter", "out_dir", "razor_namespace"], text, issues, unknown);
    config.export.defaultExporter = readString(
      exportRaw,
      "default_exporter",
      "export",
      text,
      issues,
      EXPORTERS
    ) as ConfigExporter | undefined;
    config.export.outDir = readString(exportRaw, "out_dir", "export", text, issues);
    config.export.razorNamespace = readString(exportRaw, "razor_namespace", "export", text, issues);
  }

  if (bundleRaw) {
    unknownKeys("bundle", bundleRaw, ["out_dir", "pagedjs", "sample"], text, issues, unknown);
    config.bundle.outDir = readString(bundleRaw, "out_dir", "bundle", text, issues);
    config.bundle.pagedjs = readString(
      bundleRaw,
      "pagedjs",
      "bundle",
      text,
      issues,
      PAGEDJS
    ) as ConfigPagedJs | undefined;
    config.bundle.sample = readBoolean(bundleRaw, "sample", "bundle", text, issues);
  }

  if (buildRaw) {
    unknownKeys("build", buildRaw, ["root", "skip"], text, issues, unknown);
    config.build.root = readString(buildRaw, "root", "build", text, issues);
    config.build.skip = readStringArray(buildRaw, "skip", "build", text, issues);
  }

  if (uiRaw) {
    unknownKeys("ui", uiRaw, ["locale"], text, issues, unknown);
    config.ui.locale = readString(uiRaw, "locale", "ui", text, issues, LOCALES) as
      | ConfigLocale
      | undefined;
  }

  if (dataRaw) {
    unknownKeys("data", dataRaw, ["sample_data", "model_dir"], text, issues, unknown);
    config.data.sampleData = readString(dataRaw, "sample_data", "data", text, issues);
    config.data.modelDir = readString(dataRaw, "model_dir", "data", text, issues);
  }

  return { config, issues };
}

/** The commented starter file `rpt-studio.createProjectConfig` writes. */
export function configTemplate(): string {
  return `# rpt-studio project configuration (D020).
# The nearest rpt-studio.toml above a reportset wins; there is no merge.
# Precedence: reportset > project config > workspace settings > built-in.

version = 1

[defaults]
page_size = "A4"          # A0-A6, Letter, Legal, Tabloid, Ledger
orientation = "portrait"  # portrait | landscape
margin = { top = "10", right = "10", bottom = "10", left = "10" }  # mm
unit = "mm"               # mm | cm | in | pt | px
grid = 5                  # columns, 1-24

[export]
default_exporter = "razor" # handlebars | razor | liquid | vue
out_dir = "export"
razor_namespace = "My.Reports"

[bundle]
out_dir = "export/runtime"
pagedjs = "local"          # local | cdn
sample = true

[build]
root = "."
skip = ["node_modules", "target", "dist"]

[ui]
locale = "en"              # en | it

[data]
sample_data = "sample-data.json"
model_dir = "models"
`;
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

/**
 * The nearest `rpt-studio.toml` from `startDir` up to `stopDir` (inclusive),
 * never above it. `exists` is injected so the walk-up is pure and testable.
 */
export function findConfigFile(
  startDir: string,
  stopDir: string,
  exists: (path: string) => boolean
): string | undefined {
  let dir = resolve(startDir);
  const stop = resolve(stopDir);
  while (true) {
    const candidate = join(dir, CONFIG_FILE_NAME);
    if (exists(candidate)) {
      return candidate;
    }
    if (samePath(dir, stop)) {
      return undefined;
    }
    const parent = dirname(dir);
    if (samePath(parent, dir) || !withinOrEqual(parent, stop)) {
      return undefined;
    }
    dir = parent;
  }
}

/**
 * The effective config for a reportset: the nearest file wins, its issues ride
 * along, and an invalid nearest file is never silently replaced by a farther
 * one (D018: loud, not forgiving).
 */
export function resolveEffectiveConfig(
  startDir: string,
  stopDir: string,
  io: ConfigIo
): EffectiveConfig {
  const file = findConfigFile(startDir, stopDir, io.exists);
  if (!file) {
    return { issues: [] };
  }
  const text = io.read(file);
  if (text === undefined) {
    return {
      issues: [issue("error", "config.parse", `cannot read ${file}`, 1, 1)],
      file,
    };
  }
  const parsed = parseConfig(text, file);
  return { ...parsed, file };
}

/** The reportset page size as an IR size (custom sizes for the presets the IR
 * does not name natively). */
export function irPageSize(
  size: ConfigPageSize,
  orientation: ConfigOrientation = "portrait"
): IrPageSize {
  const mm = PAGE_SIZE_MM[size];
  const width = orientation === "landscape" ? mm.height : mm.width;
  const height = orientation === "landscape" ? mm.width : mm.height;
  if (
    orientation === "portrait" &&
    (size === "A4" || size === "A5" || size === "Letter" || size === "Legal")
  ) {
    return size;
  }
  return { width, height };
}

/** The millimetre margins of a config, with the D015 built-in fallback (20 mm). */
export function configMargins(
  config: ProjectConfig | undefined
): { top: number; right: number; bottom: number; left: number } {
  const margin = config?.defaults.margin;
  const value = (entry: string | undefined): number => {
    if (entry === undefined) {
      return 20;
    }
    const numeric = Number(entry);
    return Number.isFinite(numeric) && numeric >= 0 ? numeric : 20;
  };
  return {
    top: value(margin?.top),
    right: value(margin?.right),
    bottom: value(margin?.bottom),
    left: value(margin?.left),
  };
}
