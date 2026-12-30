// First-class batch runs (W3): a pure, vscode-free model for persistent batch
// jobs. A run lives under `<batchDir>/runs/<runId>/` with:
//   run.json       status, counts, startedAt/finishedAt (atomic temp+rename,
//                  written at start, throttled during the run and at the end)
//   entries.jsonl  one JSON line appended per processed file/exporter so an
//                  interruption leaves a readable partial run
// The module also owns deterministic collision-safe output stems, loss
// breakdown aggregation, incremental counters, the legacy
// batch-*-report.json projection and the explicit resume skip list.
import { createHash, randomBytes } from "node:crypto";
import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import * as path from "node:path";

export type BatchRunKind = "import" | "convert" | "export";
export type BatchRunStatus = "running" | "completed" | "cancelled" | "failed";

/** One loss aggregation bucket carried by an entry (per source file). */
export interface BatchLossCount {
  catalogId: string;
  status: string;
  count: number;
}

export interface BatchRunEntry {
  source: string;
  /** Stable source key (workspace-relative path when known) used for resume
   * and distinct-file aggregation when two sources share a basename. */
  sourcePath?: string;
  kind: BatchRunKind;
  importer?: string;
  exporter?: string;
  ok: boolean;
  skipped?: boolean;
  /** True when this row is a carried-forward completion from an earlier run
   * (explicit resume). Treated as completed by `resumeSkipList` so chained
   * resumes keep earlier progress. */
  resumed?: boolean;
  target?: string;
  error?: string;
  lossCount?: number;
  losses?: BatchLossCount[];
  elapsedMs?: number;
}

export interface BatchRunCounts {
  /** Distinct source files/projects, not exporter entries. */
  files: number;
  succeeded: number;
  skipped: number;
  failed: number;
  /** Raw entry rows (one per exporter for convert/export). */
  entries: number;
  /** Total losses across distinct sources. */
  losses: number;
}

export interface BatchRun {
  schemaVersion: 1;
  id: string;
  kind: BatchRunKind;
  status: BatchRunStatus;
  startedAt: string;
  finishedAt?: string;
  cancelled?: boolean;
  planned?: number;
  counts: BatchRunCounts;
}

export interface BatchRunError {
  source: string;
  kind: BatchRunKind;
  importer?: string;
  exporter?: string;
  error: string;
}

export interface BatchRunSummary extends BatchRunCounts {
  status: BatchRunStatus;
  startedAt: string;
  finishedAt?: string;
  cancelled?: boolean;
  /** Aggregated loss counts by catalogId + status, deterministic order. */
  lossCatalog: BatchLossCount[];
  errors: BatchRunError[];
  failedEntries: BatchRunEntry[];
  sourceKeys: string[];
}

export type BatchRunWarning = "run-json-unreadable";

export interface LoadedBatchRun {
  dir: string;
  id: string;
  run?: BatchRun;
  entries: BatchRunEntry[];
  summary: BatchRunSummary;
  /** Set when run.json was missing/corrupt and the run was synthesized from
   * entries.jsonl (resume still works; the UI shows a warning). */
  warning?: BatchRunWarning;
}

export interface BatchResumeState {
  /** Completed source keys (no failed entry and at least one completed entry). */
  sources: string[];
  /** Completed target paths from completed entries (including resumed rows). */
  targets: string[];
  /** Completed `(kind, source, exporter)` entry keys for partial resume. */
  entries: string[];
  /** Completed sources that came from legacy entries without sourcePath
   * (basename-only keys; only usable when the selected basename is unique). */
  legacySources: string[];
  /** Every source key seen in the previous run, including failed entries
   * (used to reuse an already-imported project IR on resume). */
  attemptedSources: string[];
}

export interface BatchSourceInput {
  key: string;
  name: string;
  path: string;
}

export interface BatchResumePlan {
  matchedSource: boolean;
  attemptedSource: boolean;
  completedExporters: string[];
  missingExporters: string[];
  allExportersCompleted: boolean;
  anyResumedEntry: boolean;
  reuseExistingIr: boolean;
}

export interface ImportTreeEntry<T> {
  name: string;
  path: T;
  type: number;
}

/** VS Code FileType bit values (kept here so the pure collector is testable). */
export const FILE_TYPE_FILE = 1;
export const FILE_TYPE_DIRECTORY = 2;
export const FILE_TYPE_SYMBOLIC_LINK = 64;

export const EMPTY_RUN_COUNTS: BatchRunCounts = {
  files: 0,
  succeeded: 0,
  skipped: 0,
  failed: 0,
  entries: 0,
  losses: 0,
};

export function emptyRunCounts(): BatchRunCounts {
  return { ...EMPTY_RUN_COUNTS };
}

/** Deterministic code-point comparator (never locale-dependent). */
export function compareCodePoints(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function defaultRunRandom(): string {
  return randomBytes(3).toString("hex");
}

/** Filesystem/URL-safe run id: timestamp prefix sorts chronologically. */
export function makeRunId(
  kind: BatchRunKind,
  now: Date = new Date(),
  random: string = defaultRunRandom()
): string {
  const stamp = now.toISOString().replace(/[:.]/g, "-");
  return `${stamp}-${kind}-${random}`;
}

/**
 * Creates a fresh unique run directory under `runsRoot` (non-recursive mkdir
 * on the run id so a collision retries instead of reusing another run).
 */
export function createRunDirSync(
  runsRoot: string,
  kind: BatchRunKind,
  now: Date = new Date(),
  random: () => string = defaultRunRandom
): { id: string; dir: string } {
  fs.mkdirSync(runsRoot, { recursive: true });
  for (let attempt = 0; attempt < 50; attempt += 1) {
    const id = makeRunId(kind, now, random());
    const dir = path.join(runsRoot, id);
    try {
      fs.mkdirSync(dir);
      return { id, dir };
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "EEXIST") {
        throw err;
      }
    }
  }
  throw new Error(`could not allocate a unique batch run directory under ${runsRoot}`);
}

export function runJsonText(run: BatchRun): string {
  return JSON.stringify(run, null, 2) + "\n";
}

export function entryJsonLine(entry: BatchRunEntry): string {
  return JSON.stringify(entry) + "\n";
}

export function parseRunJson(text: string): BatchRun | undefined {
  try {
    const value = JSON.parse(text) as Partial<BatchRun>;
    if (
      !value ||
      typeof value !== "object" ||
      typeof value.id !== "string" ||
      typeof value.kind !== "string" ||
      typeof value.status !== "string" ||
      typeof value.startedAt !== "string"
    ) {
      return undefined;
    }
    return value as BatchRun;
  } catch {
    return undefined;
  }
}

/**
 * Parses the incremental JSONL log. A crash mid-append can leave a truncated
 * last line: unparseable lines (in particular the trailing partial one) are
 * ignored so the partial run stays readable.
 */
export function parseEntriesJsonl(text: string): BatchRunEntry[] {
  const entries: BatchRunEntry[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) {
      continue;
    }
    try {
      const value = JSON.parse(line) as Partial<BatchRunEntry>;
      if (
        value &&
        typeof value === "object" &&
        typeof value.source === "string" &&
        typeof value.kind === "string" &&
        typeof value.ok === "boolean"
      ) {
        entries.push(value as BatchRunEntry);
      }
    } catch {
      // Truncated last line (interrupted append) or corrupt row: skip it.
    }
  }
  return entries;
}

/** Aggregates losses from an IR ledger into stable catalogId+status buckets. */
export function lossBreakdown(
  losses: ReadonlyArray<{ catalogId: string; status: string }> | undefined
): BatchLossCount[] {
  const buckets = new Map<string, BatchLossCount>();
  for (const loss of losses ?? []) {
    const key = `${loss.catalogId}\u0000${loss.status}`;
    const existing = buckets.get(key);
    if (existing) {
      existing.count += 1;
    } else {
      buckets.set(key, {
        catalogId: loss.catalogId,
        status: loss.status,
        count: 1,
      });
    }
  }
  return [...buckets.values()].sort(
    (a, b) =>
      compareCodePoints(a.catalogId, b.catalogId) ||
      compareCodePoints(a.status, b.status)
  );
}

/** The source key used for distinct-file aggregation and resume matching. */
export function sourceKeyOf(entry: BatchRunEntry): string {
  return entry.sourcePath ?? entry.source;
}

export function resumeEntryKey(
  kind: string,
  source: string,
  exporter?: string
): string {
  return `${kind}\u0000${source}\u0000${exporter ?? ""}`;
}

/** A row counts as completed for resume when it succeeded and was not a
 * user-chosen skip (resumed carried-forward rows are completed). */
export function isCompletedEntry(entry: BatchRunEntry): boolean {
  return entry.ok && (!entry.skipped || entry.resumed === true);
}

const UNCATALOGUED_CATALOG_ID = "(uncategorized)";
const UNCATALOGUED_STATUS = "unknown";

function sumLosses(losses: BatchLossCount[] | undefined): number {
  return (losses ?? []).reduce((sum, loss) => sum + loss.count, 0);
}

/**
 * Incremental run counters: O(1) per appended entry, matching the totals
 * computed by `summarizeRun` (distinct files, per-source loss dedupe).
 */
export class BatchRunAccumulator {
  private readonly sources = new Map<
    string,
    {
      hasFailure: boolean;
      allSkipped: boolean;
      bestLosses?: BatchLossCount[];
      bestTotal: number;
      maxLossCount: number;
      category: "succeeded" | "skipped" | "failed";
      losses: number;
    }
  >();
  private entryCount = 0;
  private succeeded = 0;
  private skipped = 0;
  private failed = 0;
  private losses = 0;

  public add(entry: BatchRunEntry): void {
    this.entryCount += 1;
    const key = sourceKeyOf(entry);
    let source = this.sources.get(key);
    if (source) {
      this.subtract(source);
    } else {
      source = {
        hasFailure: false,
        allSkipped: true,
        bestLosses: undefined,
        bestTotal: -1,
        maxLossCount: 0,
        category: "skipped",
        losses: 0,
      };
    }
    if (!entry.ok) {
      source.hasFailure = true;
    }
    if (entry.skipped !== true) {
      source.allSkipped = false;
    }
    const total = sumLosses(entry.losses);
    if (entry.losses && entry.losses.length > 0 && total > source.bestTotal) {
      source.bestLosses = entry.losses;
      source.bestTotal = total;
    }
    source.maxLossCount = Math.max(source.maxLossCount, entry.lossCount ?? 0);
    source.losses = source.bestLosses ? source.bestTotal : source.maxLossCount;
    source.category = source.hasFailure
      ? "failed"
      : source.allSkipped
        ? "skipped"
        : "succeeded";
    this.sources.set(key, source);
    this.addContribution(source);
  }

  private subtract(source: {
    category: "succeeded" | "skipped" | "failed";
    losses: number;
  }): void {
    if (source.category === "succeeded") {
      this.succeeded -= 1;
    } else if (source.category === "skipped") {
      this.skipped -= 1;
    } else {
      this.failed -= 1;
    }
    this.losses -= source.losses;
  }

  private addContribution(source: {
    category: "succeeded" | "skipped" | "failed";
    losses: number;
  }): void {
    if (source.category === "succeeded") {
      this.succeeded += 1;
    } else if (source.category === "skipped") {
      this.skipped += 1;
    } else {
      this.failed += 1;
    }
    this.losses += source.losses;
  }

  public counts(): BatchRunCounts {
    return {
      files: this.sources.size,
      succeeded: this.succeeded,
      skipped: this.skipped,
      failed: this.failed,
      entries: this.entryCount,
      losses: this.losses,
    };
  }

  public static fromEntries(entries: ReadonlyArray<BatchRunEntry>): BatchRunAccumulator {
    const accumulator = new BatchRunAccumulator();
    for (const entry of entries) {
      accumulator.add(entry);
    }
    return accumulator;
  }
}

/**
 * Summarizes a run from its metadata and entry rows. Totals count distinct
 * source files (a convert source exported to N targets is one file), while
 * `entries` keeps the raw exporter row count. Losses are aggregated once per
 * source so repeated exporter entries do not double count them.
 */
export function summarizeRun(
  run: Partial<BatchRun> | undefined,
  entries: BatchRunEntry[]
): BatchRunSummary {
  const bySource = new Map<string, BatchRunEntry[]>();
  for (const entry of entries) {
    const key = sourceKeyOf(entry);
    const list = bySource.get(key);
    if (list) {
      list.push(entry);
    } else {
      bySource.set(key, [entry]);
    }
  }

  let succeeded = 0;
  let skipped = 0;
  let failed = 0;
  let losses = 0;
  const catalog = new Map<string, BatchLossCount>();

  const sourceKeys = [...bySource.keys()].sort(compareCodePoints);
  for (const sourceKey of sourceKeys) {
    const rows = bySource.get(sourceKey) ?? [];
    const hasFailure = rows.some((row) => !row.ok);
    const allSkipped = rows.length > 0 && rows.every((row) => row.skipped === true);
    if (hasFailure) {
      failed += 1;
    } else if (allSkipped) {
      skipped += 1;
    } else {
      succeeded += 1;
    }

    // Prefer the richest loss breakdown of the source (convert repeats the
    // same import ledger on every exporter row); fall back to lossCount for
    // legacy entries that predate the breakdown.
    let best: BatchLossCount[] | undefined;
    let bestTotal = -1;
    let maxLossCount = 0;
    for (const row of rows) {
      const total = sumLosses(row.losses);
      if (row.losses && row.losses.length > 0 && total > bestTotal) {
        best = row.losses;
        bestTotal = total;
      }
      maxLossCount = Math.max(maxLossCount, row.lossCount ?? 0);
    }
    if (best) {
      for (const loss of best) {
        const key = `${loss.catalogId}\u0000${loss.status}`;
        const existing = catalog.get(key);
        if (existing) {
          existing.count += loss.count;
        } else {
          catalog.set(key, { ...loss });
        }
      }
      losses += sumLosses(best);
    } else if (maxLossCount > 0) {
      const key = `${UNCATALOGUED_CATALOG_ID}\u0000${UNCATALOGUED_STATUS}`;
      const existing = catalog.get(key);
      if (existing) {
        existing.count += maxLossCount;
      } else {
        catalog.set(key, {
          catalogId: UNCATALOGUED_CATALOG_ID,
          status: UNCATALOGUED_STATUS,
          count: maxLossCount,
        });
      }
      losses += maxLossCount;
    }
  }

  const lossCatalog = [...catalog.values()].sort(
    (a, b) =>
      compareCodePoints(a.catalogId, b.catalogId) ||
      compareCodePoints(a.status, b.status)
  );

  const failedRows = entries.filter((entry) => !entry.ok);
  const failedEntries = [...failedRows].sort(
    (a, b) =>
      compareCodePoints(sourceKeyOf(a), sourceKeyOf(b)) ||
      compareCodePoints(a.exporter ?? "", b.exporter ?? "") ||
      compareCodePoints(a.kind, b.kind) ||
      compareCodePoints(a.error ?? "", b.error ?? "")
  );
  const errors: BatchRunError[] = failedEntries.map((entry) => ({
    source: entry.source,
    kind: entry.kind,
    ...(entry.importer ? { importer: entry.importer } : {}),
    ...(entry.exporter ? { exporter: entry.exporter } : {}),
    error: entry.error ?? "unknown error",
  }));

  return {
    status: run?.status ?? "failed",
    startedAt: run?.startedAt ?? "",
    ...(run?.finishedAt ? { finishedAt: run.finishedAt } : {}),
    ...(run?.cancelled ? { cancelled: true } : {}),
    files: bySource.size,
    succeeded,
    skipped,
    failed,
    entries: entries.length,
    losses,
    lossCatalog,
    errors,
    failedEntries,
    sourceKeys,
  };
}

/** Returns a run copy with its persisted counts refreshed from the entries. */
export function withRunCounts(run: BatchRun, entries: BatchRunEntry[]): BatchRun {
  const summary = summarizeRun(run, entries);
  return {
    ...run,
    counts: {
      files: summary.files,
      succeeded: summary.succeeded,
      skipped: summary.skipped,
      failed: summary.failed,
      entries: summary.entries,
      losses: summary.losses,
    },
  };
}

/** Final status rule: cancelled wins; any failed source marks the run failed
 * (even with successes) so the user can resume the failed part. */
export function finalRunStatus(
  cancelled: boolean,
  counts: BatchRunCounts
): BatchRunStatus {
  if (cancelled) {
    return "cancelled";
  }
  if (counts.failed > 0) {
    return "failed";
  }
  return "completed";
}

/** Compatibility projection for the legacy `batch-*-report.json` files. */
export interface LegacyBatchReport {
  startedAt: string;
  finishedAt: string;
  cancelled?: boolean;
  entries: BatchRunEntry[];
}

export function legacyBatchReport(
  run: Partial<BatchRun> | undefined,
  entries: BatchRunEntry[]
): LegacyBatchReport {
  const cancelled = run?.cancelled === true || run?.status === "cancelled";
  return {
    startedAt: run?.startedAt ?? "",
    finishedAt: run?.finishedAt ?? "",
    ...(cancelled ? { cancelled: true } : {}),
    entries: entries.map((entry) => ({ ...entry })),
  };
}

// ── collision-safe output stems ─────────────────────────────────────────────

function normalizePathKey(value: string): string {
  return value.replace(/\\/g, "/").replace(/\/+/g, "/");
}

export function shortHash(value: string, length = 8): string {
  return createHash("sha256")
    .update(normalizePathKey(value))
    .digest("hex")
    .slice(0, length);
}

/** Existing batch stem rule: the basename without extension, `report` reserved. */
export function baseOutputStem(name: string): string {
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  return stem === "report" ? "report-import" : stem;
}

export function disambiguatedStem(base: string, sourcePath: string): string {
  return `${base}-${shortHash(sourcePath, 8)}`;
}

/**
 * Assigns one output folder stem per selected source. A stem that occurs once
 * keeps the historical `<batchDir>/<stem>/<stem>.rpts` layout; duplicate
 * basenames (case-insensitive, as on Windows/macOS) get a deterministic
 * `-<hash8>` of the source path so they never overwrite each other or prompt
 * mid-run.
 */
export function assignOutputStems(
  sources: ReadonlyArray<BatchSourceInput>
): Record<string, string> {
  const counts = new Map<string, number>();
  const bases = new Map<string, string>();
  for (const source of sources) {
    const base = baseOutputStem(source.name);
    bases.set(source.key, base);
    const folded = base.toLowerCase();
    counts.set(folded, (counts.get(folded) ?? 0) + 1);
  }
  const used = new Set<string>();
  const result: Record<string, string> = {};
  // Unique stems keep their historical names (reserve them first so a hashed
  // duplicate can never steal one).
  for (const source of sources) {
    const base = bases.get(source.key) as string;
    if ((counts.get(base.toLowerCase()) ?? 0) === 1) {
      result[source.key] = base;
      used.add(base.toLowerCase());
    }
  }
  for (const source of sources) {
    const base = bases.get(source.key) as string;
    if ((counts.get(base.toLowerCase()) ?? 0) <= 1) {
      continue;
    }
    let candidate = disambiguatedStem(base, source.path);
    let attempt = 1;
    while (used.has(candidate.toLowerCase())) {
      candidate = `${base}-${shortHash(`${source.path}#${attempt}`, 8)}`;
      attempt += 1;
    }
    used.add(candidate.toLowerCase());
    result[source.key] = candidate;
  }
  return result;
}

// ── resume helpers ──────────────────────────────────────────────────────────

/**
 * Completed source/target/entry keys from a previous run. Explicit opt-in
 * only: a rerun skips these only when the user chooses to resume; user-chosen
 * skipped rows and failed entries are never treated as completed. Rows carried
 * forward from an earlier resume (`resumed: true`) count as completed so
 * chained resumes keep earlier progress.
 */
export function resumeSkipList(entries: BatchRunEntry[]): BatchResumeState {
  const bySource = new Map<string, BatchRunEntry[]>();
  for (const entry of entries) {
    const key = sourceKeyOf(entry);
    const list = bySource.get(key);
    if (list) {
      list.push(entry);
    } else {
      bySource.set(key, [entry]);
    }
  }
  const sources: string[] = [];
  const legacySources: string[] = [];
  const attemptedSources: string[] = [];
  const targets = new Set<string>();
  const entryKeys = new Set<string>();
  for (const [sourceKey, rows] of bySource) {
    attemptedSources.push(sourceKey);
    const hasFailure = rows.some((row) => !row.ok);
    const hasSuccess = rows.some((row) => isCompletedEntry(row));
    if (!hasFailure && hasSuccess) {
      sources.push(sourceKey);
      if (rows.every((row) => !row.sourcePath)) {
        legacySources.push(sourceKey);
      }
    }
    for (const row of rows) {
      if (isCompletedEntry(row)) {
        if (row.target) {
          targets.add(row.target);
        }
        entryKeys.add(resumeEntryKey(row.kind, sourceKey, row.exporter));
      }
    }
  }
  return {
    sources: sources.sort(compareCodePoints),
    targets: [...targets].sort(compareCodePoints),
    entries: [...entryKeys].sort(compareCodePoints),
    legacySources: legacySources.sort(compareCodePoints),
    attemptedSources: attemptedSources.sort(compareCodePoints),
  };
}

/**
 * Resume decision for one selected source. Matches by `sourcePath`/source key
 * first; basename-only legacy entries are only consulted when the selected
 * basename is unique (never skips a different same-named file).
 */
export function planSourceResume(
  resume: BatchResumeState | undefined,
  kind: BatchRunKind,
  sourceKey: string,
  sourceName: string,
  selectedExporters: ReadonlyArray<string>,
  legacyBasenameUnique = false
): BatchResumePlan {
  if (!resume) {
    return {
      matchedSource: false,
      attemptedSource: false,
      completedExporters: [],
      missingExporters: [...selectedExporters],
      allExportersCompleted: false,
      anyResumedEntry: false,
      reuseExistingIr: false,
    };
  }
  const candidateKeys = [sourceKey];
  if (
    legacyBasenameUnique &&
    sourceName !== sourceKey &&
    resume.legacySources.includes(sourceName)
  ) {
    candidateKeys.push(sourceName);
  }
  const attempted = resume.attemptedSources ?? [];
  const matchedSource = candidateKeys.some((key) => resume.sources.includes(key));
  const attemptedSource = candidateKeys.some((key) => attempted.includes(key));
  const completedExporters = selectedExporters.filter((exporter) =>
    candidateKeys.some((key) =>
      resume.entries.includes(resumeEntryKey(kind, key, exporter))
    )
  );
  const missingExporters = selectedExporters.filter(
    (exporter) => !completedExporters.includes(exporter)
  );
  const anyResumedEntry = completedExporters.length > 0;
  return {
    matchedSource,
    attemptedSource,
    completedExporters,
    missingExporters,
    allExportersCompleted:
      selectedExporters.length > 0 && missingExporters.length === 0,
    anyResumedEntry,
    reuseExistingIr: anyResumedEntry || matchedSource,
  };
}

// ── import folder traversal (pure, symlink-safe) ────────────────────────────

/**
 * Recursively collects files with allowed extensions from a directory tree.
 * Symbolic links (files or directories) are skipped to avoid loops/outside
 * recursion; entries are visited in code-point order for deterministic output.
 */
export async function collectImportFilesTree<T>(
  root: T,
  readDirectory: (dir: T) => Promise<ImportTreeEntry<T>[]>,
  allowedExtensions: ReadonlySet<string>
): Promise<T[]> {
  const files: T[] = [];
  const walk = async (dir: T): Promise<void> => {
    const entries = [...(await readDirectory(dir))].sort((a, b) =>
      compareCodePoints(a.name, b.name)
    );
    for (const entry of entries) {
      if ((entry.type & FILE_TYPE_SYMBOLIC_LINK) !== 0) {
        continue;
      }
      if ((entry.type & FILE_TYPE_DIRECTORY) !== 0) {
        if (
          entry.name === "node_modules" ||
          entry.name === ".git" ||
          entry.name.startsWith(".")
        ) {
          continue;
        }
        await walk(entry.path);
      } else if ((entry.type & FILE_TYPE_FILE) !== 0) {
        const dot = entry.name.lastIndexOf(".");
        const ext = dot >= 0 ? entry.name.slice(dot + 1).toLowerCase() : "";
        if (allowedExtensions.has(ext)) {
          files.push(entry.path);
        }
      }
    }
  };
  await walk(root);
  return files;
}

// ── run directory persistence (node fs, still vscode-free) ──────────────────

export function runJsonPath(dir: string): string {
  return path.join(dir, "run.json");
}

export function entriesJsonlPath(dir: string): string {
  return path.join(dir, "entries.jsonl");
}

export function ensureRunDir(dir: string): void {
  fs.mkdirSync(dir, { recursive: true });
}

function tempSibling(target: string): string {
  return `${target}.${process.pid}.${Date.now().toString(36)}.${Math.random()
    .toString(16)
    .slice(2, 10)}.tmp`;
}

/** Atomic run.json write (temp file + rename) so a crash cannot truncate the
 * live run metadata. */
export function writeRunJsonFile(dir: string, run: BatchRun): void {
  ensureRunDir(dir);
  const target = runJsonPath(dir);
  const tmp = tempSibling(target);
  fs.writeFileSync(tmp, runJsonText(run), "utf8");
  try {
    try {
      fs.renameSync(tmp, target);
    } catch (err) {
      const code = (err as NodeJS.ErrnoException).code;
      if (code === "EEXIST" || code === "EPERM") {
        fs.rmSync(target, { force: true });
        fs.renameSync(tmp, target);
      } else {
        throw err;
      }
    }
  } catch (err) {
    try {
      fs.rmSync(tmp, { force: true });
    } catch {
      // best-effort cleanup
    }
    throw err;
  }
}

/** Async variant used by the extension host batch commands. */
export async function writeRunJsonFileAsync(
  dir: string,
  run: BatchRun
): Promise<void> {
  await fsp.mkdir(dir, { recursive: true });
  const target = runJsonPath(dir);
  const tmp = tempSibling(target);
  await fsp.writeFile(tmp, runJsonText(run), "utf8");
  try {
    try {
      await fsp.rename(tmp, target);
    } catch (err) {
      const code = (err as NodeJS.ErrnoException).code;
      if (code === "EEXIST" || code === "EPERM") {
        await fsp.rm(target, { force: true });
        await fsp.rename(tmp, target);
      } else {
        throw err;
      }
    }
  } catch (err) {
    try {
      await fsp.rm(tmp, { force: true });
    } catch {
      // best-effort cleanup
    }
    throw err;
  }
}

function needsNewlineSeparatorSync(file: string): boolean {
  try {
    const stat = fs.statSync(file);
    if (stat.size === 0) {
      return false;
    }
    const fd = fs.openSync(file, "r");
    try {
      const buf = Buffer.alloc(1);
      fs.readSync(fd, buf, 0, 1, stat.size - 1);
      return buf[0] !== 0x0a;
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    return false;
  }
}

async function needsNewlineSeparatorAsync(file: string): Promise<boolean> {
  try {
    const stat = await fsp.stat(file);
    if (stat.size === 0) {
      return false;
    }
    const handle = await fsp.open(file, "r");
    try {
      const buf = Buffer.alloc(1);
      await handle.read(buf, 0, 1, stat.size - 1);
      return buf[0] !== 0x0a;
    } finally {
      await handle.close();
    }
  } catch {
    return false;
  }
}

/**
 * Appends one entry line. If a crash left a truncated tail without a trailing
 * newline, a separator newline is inserted first so the new entry never merges
 * with the partial JSON object; the truncated line is then ignored by the
 * parser.
 */
export function appendEntryFile(dir: string, entry: BatchRunEntry): void {
  ensureRunDir(dir);
  const file = entriesJsonlPath(dir);
  const separator = needsNewlineSeparatorSync(file) ? "\n" : "";
  fs.appendFileSync(file, separator + entryJsonLine(entry), "utf8");
}

/** Async variant used by the extension host batch commands. */
export async function appendEntryFileAsync(
  dir: string,
  entry: BatchRunEntry
): Promise<void> {
  await fsp.mkdir(dir, { recursive: true });
  const file = entriesJsonlPath(dir);
  const separator = (await needsNewlineSeparatorAsync(file)) ? "\n" : "";
  await fsp.appendFile(file, separator + entryJsonLine(entry), "utf8");
}

function inferRunKind(id: string, entries: BatchRunEntry[]): BatchRunKind {
  const first = entries.find(
    (entry) =>
      entry.kind === "import" ||
      entry.kind === "export" ||
      entry.kind === "convert"
  );
  if (first) {
    return first.kind;
  }
  const match = /-(import|export|convert)-/.exec(id);
  return match ? (match[1] as BatchRunKind) : "import";
}

function synthesizeRunFromEntries(id: string, entries: BatchRunEntry[]): BatchRun {
  return {
    schemaVersion: 1,
    id,
    kind: inferRunKind(id, entries),
    status: "failed",
    startedAt: "",
    counts: BatchRunAccumulator.fromEntries(entries).counts(),
  };
}

export function readRunDir(dir: string): LoadedBatchRun {
  let run: BatchRun | undefined;
  let entries: BatchRunEntry[] = [];
  let runFilePresent = false;
  let entriesFilePresent = false;
  try {
    const text = fs.readFileSync(runJsonPath(dir), "utf8");
    runFilePresent = true;
    run = parseRunJson(text);
  } catch {
    run = undefined;
  }
  try {
    entriesFilePresent = true;
    entries = parseEntriesJsonl(fs.readFileSync(entriesJsonlPath(dir), "utf8"));
  } catch {
    entries = [];
  }
  const id = run?.id ?? path.basename(dir);
  let warning: BatchRunWarning | undefined;
  if (!run && (runFilePresent || entriesFilePresent)) {
    // Corrupt/missing run.json: keep the run readable and resumable from the
    // incremental entries log, and surface a warning.
    run = synthesizeRunFromEntries(id, entries);
    warning = "run-json-unreadable";
  }
  return {
    dir,
    id,
    run,
    entries,
    summary: summarizeRun(run, entries),
    ...(warning ? { warning } : {}),
  };
}

/** Subdirectories under `<batchDir>/runs` that carry a run, newest name first. */
export function listRunDirs(runsRoot: string): string[] {
  let names: string[] = [];
  try {
    names = fs
      .readdirSync(runsRoot, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => entry.name)
      .filter((name) => {
        const dir = path.join(runsRoot, name);
        return (
          fs.existsSync(runJsonPath(dir)) ||
          fs.existsSync(entriesJsonlPath(dir))
        );
      });
  } catch {
    return [];
  }
  return names.sort((a, b) => compareCodePoints(b, a));
}

export function compareRunsByRecency(
  a: LoadedBatchRun,
  b: LoadedBatchRun
): number {
  return (
    compareCodePoints(b.run?.startedAt ?? "", a.run?.startedAt ?? "") ||
    compareCodePoints(b.id, a.id)
  );
}

/** Lists readable run directories under `<batchDir>/runs`, newest first. */
export function listRuns(runsRoot: string): LoadedBatchRun[] {
  return listRunDirs(runsRoot)
    .map((name) => readRunDir(path.join(runsRoot, name)))
    .sort(compareRunsByRecency);
}

export function resumeFromDir(dir: string): BatchResumeState {
  return resumeSkipList(readRunDir(dir).entries);
}
