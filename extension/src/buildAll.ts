// Build-all model (D020 / WP38). Pure: finding the reportsets under a build
// root, the output-id collision preflight and the static site index. The host
// command owns the progress/cancellation, the dirty prompt and the writes.
import type { ProjectIR } from "./ir";
import { normalizePath } from "./reportsetPaths";
import type { PathReportsetCandidate, PathReportsetRef } from "./reportsetPaths";
import { ReportsetFs, scanReportsetPathsCore } from "./reportsetCore";

/** One reportset ready to build (the host fills IR/assets/sample). */
export interface BuildReport {
  ref: PathReportsetRef;
  /** The output folder name (`export/site/<outputId>/`). */
  outputId: string;
  /** `meta.name` (or the id when absent). */
  title: string;
  ir: ProjectIR;
  assets: Record<string, string>;
  sampleData?: unknown;
  manifestText: string;
}

export interface BuildSummary {
  built: BuildReport[];
  failed: Array<{ id: string; message: string }>;
  skipped: Array<{ id: string; message: string }>;
}

/** A safe folder name: lowercase, hyphenated, non-empty. */
export function outputId(name: string | undefined, id: string): string {
  const source = (name ?? "").trim() || id;
  const slug = source
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64)
    .replace(/-+$/g, "");
  return slug || "report";
}

export interface PreflightInput {
  id: string;
  name?: string;
}

export interface PreflightResult {
  ok: boolean;
  /** Output ids claimed by more than one reportset (the build must stop). */
  collisions: Array<{ outputId: string; ids: string[] }>;
  /** id → output id (first claim; collisions still carry all ids). */
  outputIds: Record<string, string>;
}

/**
 * The blocking preflight: two reportsets with the same `meta.name` (or stem)
 * would overwrite each other's site folder, so the build stops before writing.
 */
export function preflightReports(reports: PreflightInput[]): PreflightResult {
  const byOutput = new Map<string, string[]>();
  const outputIds: Record<string, string> = {};
  for (const report of reports) {
    const id = outputId(report.name, report.id);
    const ids = byOutput.get(id) ?? [];
    ids.push(report.id);
    byOutput.set(id, ids);
    if (!(report.id in outputIds)) {
      outputIds[report.id] = id;
    }
  }
  const collisions = [...byOutput.entries()]
    .filter(([, ids]) => ids.length > 1)
    .map(([outputIdValue, ids]) => ({ outputId: outputIdValue, ids: [...ids].sort() }))
    .sort((a, b) => a.outputId.localeCompare(b.outputId));
  return { ok: collisions.length === 0, collisions, outputIds };
}

/** One dirty workbench tab as the host sees it (custom designer or text). */
export interface DirtyTabInput {
  /** Absolute resource path. */
  uri: string;
  isDirty: boolean;
  kind: "custom" | "text";
}

export interface DirtyEditor {
  /** Workspace-relative label for the prompt detail. */
  label: string;
  /** Absolute, normalized path. */
  path: string;
  kind: "custom" | "text";
}

/**
 * The dirty editors under the build root (D020 quality follow-up). The old
 * check read `workspace.textDocuments`, which never sees the custom designer
 * documents: unsaved canvas edits were silently built from the stale disk
 * copy. This helper takes the workbench tabs (custom + text), keeps only the
 * dirty ones under `root` and returns stable labels. `caseInsensitive` is true
 * on Windows, where the filesystem compares paths case-insensitively.
 */
export function dirtyEditorsUnder(
  tabs: DirtyTabInput[],
  root: string,
  caseInsensitive = false
): DirtyEditor[] {
  const normalizedRoot = normalizePath(root);
  const rootKey = caseInsensitive ? normalizedRoot.toLowerCase() : normalizedRoot;
  const rootPrefix = rootKey.endsWith("/") ? rootKey : `${rootKey}/`;
  const seen = new Set<string>();
  const editors: DirtyEditor[] = [];
  for (const tab of tabs) {
    if (!tab.isDirty) {
      continue;
    }
    const normalized = normalizePath(tab.uri);
    const key = caseInsensitive ? normalized.toLowerCase() : normalized;
    if (key !== rootKey && !key.startsWith(rootPrefix)) {
      continue;
    }
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    const relative = normalized.slice(normalizedRoot.length).replace(/^\/+/, "");
    editors.push({ label: relative || normalized, path: normalized, kind: tab.kind });
  }
  return editors.sort((a, b) => a.label.localeCompare(b.label));
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export interface SiteEntry {
  outputId: string;
  title: string;
  /** The per-report PDF file name, when the target included PDFs. */
  pdf?: string;
}

/** The static `export/site/index.html` (links to each report and its PDF). */
export function siteIndex(entries: SiteEntry[]): string {
  const items = entries
    .slice()
    .sort((a, b) => a.title.localeCompare(b.title) || a.outputId.localeCompare(b.outputId))
    .map((entry) => {
      const pdf = entry.pdf
        ? ` · <a href="${escapeHtml(entry.outputId)}/${escapeHtml(entry.pdf)}">PDF</a>`
        : "";
      return `      <li><a href="${escapeHtml(entry.outputId)}/index.html">${escapeHtml(
        entry.title
      )}</a>${pdf}</li>`;
    })
    .join("\n");
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Reports</title>
  <style>
    body { font-family: system-ui, sans-serif; margin: 2rem; max-width: 60rem; }
    h1 { margin-top: 0; }
    li { margin: 0.35rem 0; }
  </style>
</head>
<body>
  <h1>Reports</h1>
  <ul>
${items}
  </ul>
</body>
</html>
`;
}

export interface BuildAllConfig {
  root?: string;
  skip?: string[];
}

function joinPath(root: string, relative: string): string {
  const base = root.replace(/\/+$/, "");
  return `${base}/${relative.replace(/^\/+/, "")}`;
}

function withinSkipped(path: string, root: string, skip: string[]): boolean {
  if (skip.length === 0) {
    return false;
  }
  const relative = path.startsWith(root) ? path.slice(root.length) : path;
  const segments = relative.split("/").filter(Boolean);
  return segments.some((segment) => skip.includes(segment));
}

/**
 * Finds the reportsets under the configured build root, skipping the configured
 * folders (and the core scanner's own build/output folders). The nearest
 * project config is resolved by the caller and passed as `config`.
 */
export async function findReportsets(
  fs: ReportsetFs,
  workspaceRoot: string,
  config?: BuildAllConfig
): Promise<PathReportsetCandidate[]> {
  const root = config?.root
    ? joinPath(workspaceRoot.replace(/\\/g, "/"), config.root)
    : workspaceRoot.replace(/\\/g, "/");
  const candidates = await scanReportsetPathsCore(fs, root);
  const skip = config?.skip ?? [];
  return candidates.filter(
    (candidate) => !withinSkipped(candidate.rootPath, root, skip)
  );
}
