import * as vscode from "vscode";
import { fileExists } from "../irStore";

const KEY = "rptStudio.workingReportset";

/**
 * The working reportset URI: the manifest (`.rpts`) or the sealed `.rptz` —
 * never a directory (docs/formats/rpts-v2.md §2.1). Older workspaces stored a
 * folder; that value resolves to the canonical form inside it when present.
 */
export async function workingReportset(
  context: vscode.ExtensionContext
): Promise<vscode.Uri | undefined> {
  const value = context.workspaceState.get<string>(KEY);
  if (!value) {
    return undefined;
  }
  const stored = vscode.Uri.parse(value);
  if (/\.(rpts|rptz|rptstudio\.json)$/i.test(stored.path)) {
    return stored;
  }
  // Backward compatibility: a directory from the folder-based working set.
  const name = stored.path.split("/").pop() ?? "";
  const candidates = [
    vscode.Uri.joinPath(stored, `${name}.rpts`),
    vscode.Uri.joinPath(stored, "report.rpts"),
    vscode.Uri.joinPath(stored, `${name}.rptz`),
    vscode.Uri.joinPath(stored, "report.rptstudio.json"),
  ];
  for (const candidate of candidates) {
    if (await fileExists(candidate)) {
      return candidate;
    }
  }
  return undefined;
}

/** Stores the manifest or sealed URI under the same key. */
export function setWorkingReportset(
  context: vscode.ExtensionContext,
  uri: vscode.Uri | undefined
): Thenable<void> {
  return context.workspaceState.update(KEY, uri?.toString());
}

/**
 * Compatibility shim: the reportset's project folder (the manifest parent for
 * the file/legacy forms, the container folder for the container form, the
 * `.rptz` parent for the sealed form).
 */
export async function workingDir(
  context: vscode.ExtensionContext
): Promise<vscode.Uri | undefined> {
  const uri = await workingReportset(context);
  if (!uri) {
    return undefined;
  }
  const value = context.workspaceState.get<string>(KEY);
  const stored = value ? vscode.Uri.parse(value) : undefined;
  // A stored directory from an old workspace keeps returning that directory.
  if (stored && !/\.(rpts|rptz|rptstudio\.json)$/i.test(stored.path)) {
    return stored;
  }
  return vscode.Uri.joinPath(uri, "..");
}

export async function setWorkingContextKeys(
  context: vscode.ExtensionContext,
  hasReportsets: boolean
): Promise<void> {
  await vscode.commands.executeCommand(
    "setContext",
    "rptStudio.hasReportsets",
    hasReportsets
  );
  await vscode.commands.executeCommand(
    "setContext",
    "rptStudio.hasWorkingReportset",
    !!(await workingReportset(context))
  );
}
