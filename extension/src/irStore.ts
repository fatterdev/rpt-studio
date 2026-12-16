import * as vscode from "vscode";
import { ProjectIR, IR_FILENAME, LEGACY_IR_FILENAME } from "./ir";
import { CoreFinding, migrateReport } from "./coreWasm";
import { displayPath } from "./userCopy";
import { redactForLog } from "./redaction";

export { IR_FILENAME, LEGACY_IR_FILENAME };

/** A loaded reportset: the v2 document plus the reader's migration findings. */
export interface LoadedIr {
  ir: ProjectIR;
  /** `true` when the input was a legacy `"0"`/`"1"` document. */
  migrated: boolean;
  warnings: CoreFinding[];
}

export function workspaceRoot(): vscode.Uri | undefined {
  return vscode.workspace.workspaceFolders?.[0]?.uri;
}

async function readText(file: vscode.Uri): Promise<string> {
  const bytes = await vscode.workspace.fs.readFile(file);
  return Buffer.from(bytes).toString("utf8");
}

/**
 * Reads and migrates one `.rpts` document through the Rust core: `"0"`/`"1"`
 * migrate in memory, `"2"` is validated, future versions are refused. The
 * original file stays untouched (legacy files are read-only sources; the
 * designer's save writes the canonical target).
 */
export async function loadIrFromDetailed(file: vscode.Uri): Promise<LoadedIr | undefined> {
  try {
    const result = migrateReport(await readText(file));
    if (result.migrated) {
      console.info(
        `rpt-studio: ${displayPath(file.fsPath, workspaceRoot()?.fsPath)} is a legacy document; migrated to schemaVersion 2 in memory`
      );
    }
    for (const warning of result.warnings) {
      console.warn(redactForLog(`rpt-studio: ${warning.code}: ${warning.message}`));
    }
    return { ir: result.ir, migrated: result.migrated, warnings: result.warnings };
  } catch (err) {
    console.warn(
      redactForLog(
        `rpt-studio: cannot read ${displayPath(file.fsPath, workspaceRoot()?.fsPath)}: ${
          err instanceof Error ? err.message : String(err)
        }`
      )
    );
    return undefined;
  }
}

export async function loadIrFrom(file: vscode.Uri): Promise<ProjectIR | undefined> {
  return (await loadIrFromDetailed(file))?.ir;
}

export async function fileExists(file: vscode.Uri): Promise<boolean> {
  return vscode.workspace.fs
    .stat(file)
    .then(
      () => true,
      () => false
    );
}

export async function loadIr(): Promise<ProjectIR | undefined> {
  const root = workspaceRoot();
  if (!root) {
    return undefined;
  }
  const current = await loadIrFrom(vscode.Uri.joinPath(root, IR_FILENAME));
  if (current) {
    return current;
  }
  // Pre-rename workspaces keep working; saving migrates to `.rpts`.
  return loadIrFrom(vscode.Uri.joinPath(root, LEGACY_IR_FILENAME));
}

// The canonical save text (`schemaVersion "2"`, serde key order, trailing
// newline) lives in `coreWasm` (the shared, vscode-free writer) and is
// re-exported here for compatibility: `writeReport` throws the validation
// findings when the draft is invalid.
export { canonicalIrText } from "./coreWasm";

// Saving goes through `reportset.saveReportset`: the canonical form is the
// file/container `.rpts` or the sealed `.rptz`, and the legacy
// `<folder>/report.rpts` path is never written again (rpts-v2 §2.1).
