import * as fs from "node:fs";
import * as nodePath from "node:path";
import * as vscode from "vscode";
import { workspaceRoot } from "../irStore";
import { ProjectIR, walkNodes } from "../ir";
import { migrateReport, unpackContainer } from "../coreWasm";
import {
  ReportsetCandidate,
  classifyReportsetUris,
  isWorkspaceRootReportset,
} from "../reportset";
import { redactForLog } from "../redaction";

// A reportset is any of the three canonical forms (file/container/sealed) or
// the read-only legacy layout — the scanner treats them as one id.
export interface ReportsetEntry extends ReportsetCandidate {
  ir?: ProjectIR;
  isWorkspaceRoot: boolean;
}

const IGNORE_GLOB = "**/{node_modules,target,vendor,dist,export,.git}/**";

/** Default per-pattern cap for workspace reportset discovery (was 400/200). */
export const DEFAULT_SCAN_LIMIT = 10000;
export const SCAN_LIMIT_ENV = "RPT_STUDIO_SCAN_LIMIT";

export type ScanResultKind = "rpts" | "rptz" | "renamed";

export interface ScanTruncation {
  kind: ScanResultKind;
  limit: number;
}

export interface ReportsetScanResult {
  candidates: ReportsetCandidate[];
  truncated: ScanTruncation[];
  notice?: string;
}

export function isReportsetEntry(value: unknown): value is ReportsetEntry {
  return (
    !!value &&
    typeof value === "object" &&
    "form" in (value as Record<string, unknown>) &&
    "root" in (value as Record<string, unknown>)
  );
}

/** Parses `RPT_STUDIO_SCAN_LIMIT`; invalid values fall back to the default. */
export function scanLimitFromEnv(env: NodeJS.ProcessEnv = process.env): number {
  const raw = env[SCAN_LIMIT_ENV];
  if (typeof raw === "string" && raw.trim() !== "") {
    const value = Number(raw.trim());
    if (Number.isFinite(value) && value > 0) {
      return Math.max(1, Math.floor(value));
    }
  }
  return DEFAULT_SCAN_LIMIT;
}

export function scanTruncationNotice(
  truncated: ReadonlyArray<ScanTruncation>
): string | undefined {
  if (truncated.length === 0) {
    return undefined;
  }
  const limits = truncated.map((entry) => `${entry.kind} ${entry.limit}`).join(", ");
  return (
    `rpt-studio: workspace reportset scan reached its result limit (${limits}); ` +
    `some reportsets are not listed. Set ${SCAN_LIMIT_ENV} to raise the limit.`
  );
}

let lastTruncationNotice: string | undefined;

/**
 * Scans and classifies without loading any IR (commands use this). Each
 * extension pattern gets the raised limit; reaching it is surfaced once with
 * an explicit warning and logged.
 */
export async function scanReportsetCandidatesDetailed(): Promise<ReportsetScanResult> {
  const root = workspaceRoot();
  if (!root) {
    return { candidates: [], truncated: [] };
  }
  const limit = scanLimitFromEnv();
  const [rpts, rptz, renamed] = await Promise.all([
    vscode.workspace.findFiles("**/*.rpts", IGNORE_GLOB, limit),
    vscode.workspace.findFiles("**/*.rptz", IGNORE_GLOB, limit),
    vscode.workspace.findFiles("**/*.rptstudio.json", IGNORE_GLOB, limit),
  ]);
  const truncated: ScanTruncation[] = [];
  if (rpts.length >= limit) {
    truncated.push({ kind: "rpts", limit });
  }
  if (rptz.length >= limit) {
    truncated.push({ kind: "rptz", limit });
  }
  if (renamed.length >= limit) {
    truncated.push({ kind: "renamed", limit });
  }
  const notice = scanTruncationNotice(truncated);
  if (notice) {
    console.warn(redactForLog(notice));
    if (lastTruncationNotice !== notice) {
      lastTruncationNotice = notice;
      try {
        void Promise.resolve(vscode.window?.showWarningMessage(notice)).catch(
          () => undefined
        );
      } catch {
        // The notice is still in the log; the UI warning is best-effort.
      }
    }
  }
  return {
    candidates: classifyReportsetUris([...rpts, ...rptz, ...renamed], root),
    truncated,
    ...(notice ? { notice } : {}),
  };
}

export async function scanReportsetCandidates(): Promise<ReportsetCandidate[]> {
  return (await scanReportsetCandidatesDetailed()).candidates;
}

/**
 * Synchronous IR read used by the lazy `ir` getter on tree entries. The tree
 * only needs the IR for the items it actually renders; deferring the parse
 * keeps `scanReportsets()` O(candidates) instead of loading every document.
 */
function loadReportsetIrSync(candidate: ReportsetCandidate): ProjectIR | undefined {
  try {
    if (candidate.form === "sealed") {
      if (!candidate.sealed) {
        throw new Error(`reportset "${candidate.id}" is sealed but has no .rptz path`);
      }
      const bytes = new Uint8Array(fs.readFileSync(candidate.sealed.fsPath));
      const entries = unpackContainer(bytes);
      const manifestEntry = entries.find((entry) => entry.name === "report.rpts");
      if (!manifestEntry) {
        throw new Error(`the .rptz for "${candidate.id}" has no report.rpts entry`);
      }
      const manifest = Buffer.from(manifestEntry.dataBase64, "base64").toString("utf8");
      return migrateReport(manifest).ir;
    }
    const manifestPath =
      candidate.manifest?.fsPath ??
      nodePath.join(candidate.root.fsPath, `${candidate.id}.rpts`);
    const text = fs.readFileSync(manifestPath, "utf8");
    return migrateReport(text).ir;
  } catch (err) {
    console.warn(
      redactForLog(
        `rpt-studio: cannot read reportset ${candidate.id}: ${
          err instanceof Error ? err.message : String(err)
        }`
      )
    );
    return undefined;
  }
}

function lazyReportsetEntry(
  candidate: ReportsetCandidate,
  root: vscode.Uri
): ReportsetEntry {
  const isRoot = isWorkspaceRootReportset(candidate, root);
  const entry: ReportsetEntry = { ...candidate, isWorkspaceRoot: isRoot };
  if (candidate.ambiguous || candidate.error) {
    // Ambiguity is loud and form errors are not silently demoted: no IR is
    // loaded until the user resolves the form.
    return entry;
  }
  let loaded = false;
  let ir: ProjectIR | undefined;
  Object.defineProperty(entry, "ir", {
    enumerable: true,
    configurable: true,
    get() {
      if (!loaded) {
        loaded = true;
        ir = loadReportsetIrSync(candidate);
      }
      return ir;
    },
  });
  return entry;
}

export async function scanReportsets(): Promise<ReportsetEntry[]> {
  const root = workspaceRoot();
  if (!root) {
    return [];
  }
  const candidates = await scanReportsetCandidates();
  return candidates.map((candidate) => lazyReportsetEntry(candidate, root));
}

export function countNodes(ir: ProjectIR): number {
  let count = 0;
  walkNodes(ir, () => {
    count += 1;
  });
  return count;
}
