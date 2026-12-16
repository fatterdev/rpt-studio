import * as vscode from "vscode";
import { workspaceRoot } from "../irStore";
import { ProjectIR, walkNodes } from "../ir";
import {
  ReportsetCandidate,
  classifyReportsetUris,
  isWorkspaceRootReportset,
  loadReportset,
} from "../reportset";
import { redactForLog } from "../redaction";

// A reportset is any of the three canonical forms (file/container/sealed) or
// the read-only legacy layout — the scanner treats them as one id.
export interface ReportsetEntry extends ReportsetCandidate {
  ir?: ProjectIR;
  isWorkspaceRoot: boolean;
}

const IGNORE_GLOB = "**/{node_modules,target,vendor,dist,export,.git}/**";

export function isReportsetEntry(value: unknown): value is ReportsetEntry {
  return (
    !!value &&
    typeof value === "object" &&
    "form" in (value as Record<string, unknown>) &&
    "root" in (value as Record<string, unknown>)
  );
}

/** Scans and classifies without loading any IR (commands use this). */
export async function scanReportsetCandidates(): Promise<ReportsetCandidate[]> {
  const root = workspaceRoot();
  if (!root) {
    return [];
  }
  const [rpts, rptz, renamed] = await Promise.all([
    vscode.workspace.findFiles("**/*.rpts", IGNORE_GLOB, 400),
    vscode.workspace.findFiles("**/*.rptz", IGNORE_GLOB, 400),
    vscode.workspace.findFiles("**/*.rptstudio.json", IGNORE_GLOB, 200),
  ]);
  return classifyReportsetUris([...rpts, ...rptz, ...renamed], root);
}

export async function scanReportsets(): Promise<ReportsetEntry[]> {
  const root = workspaceRoot();
  if (!root) {
    return [];
  }
  const candidates = await scanReportsetCandidates();
  const entries: ReportsetEntry[] = [];
  for (const candidate of candidates) {
    const isRoot = isWorkspaceRootReportset(candidate, root);
    if (candidate.ambiguous || candidate.error) {
      // Ambiguity is loud and form errors are not silently demoted: no IR is
      // loaded until the user resolves the form.
      entries.push({ ...candidate, isWorkspaceRoot: isRoot });
      continue;
    }
    try {
      const loaded = await loadReportset(candidate);
      entries.push({ ...candidate, ir: loaded.ir, isWorkspaceRoot: isRoot });
    } catch (err) {
      console.warn(
        redactForLog(
          `rpt-studio: cannot read reportset ${candidate.id}: ${
            err instanceof Error ? err.message : String(err)
          }`
        )
      );
      entries.push({ ...candidate, isWorkspaceRoot: isRoot });
    }
  }
  return entries;
}

export function countNodes(ir: ProjectIR): number {
  let count = 0;
  walkNodes(ir, () => {
    count += 1;
  });
  return count;
}
