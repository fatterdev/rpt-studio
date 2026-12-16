// Actionable host errors (PR10): every `showErrorMessage` goes through here so
// the notification always carries a recovery action (open the folder/designer,
// import a report or data model, show the loss panel, show Problems, run the
// diagnostics command). The command ids are strings: this module never imports
// `extension.ts`, so the designer editor can use it too.
import * as vscode from "vscode";
import { HOST_COPY, tHost } from "./hostCopy";
import {
  RecoveryAction,
  recoveryFor,
  recoveryLabel,
} from "./errorActions";

async function focusView(command: string): Promise<void> {
  try {
    await vscode.commands.executeCommand("workbench.view.extension.rptStudio");
    await vscode.commands.executeCommand(command);
  } catch {
    // The view may not be resolved yet; the notification action is still the
    // documented path and the workbench opened the container.
  }
}

async function pickImporter(): Promise<void> {
  const importers: Array<{ label: string; command: string }> = [
    { label: tHost("importFilterCrystal"), command: "rpt-studio.importCrystal" },
    { label: tHost("importFilterRdl"), command: "rpt-studio.importRdl" },
    { label: tHost("importFilterJrxml"), command: "rpt-studio.importJrxml" },
    { label: tHost("importFilterBirt"), command: "rpt-studio.importBirt" },
    { label: tHost("importFilterFrx"), command: "rpt-studio.importFrx" },
    { label: tHost("importFilterMrt"), command: "rpt-studio.importMrt" },
    { label: tHost("importFilterRepx"), command: "rpt-studio.importRepx" },
  ];
  const picked = await vscode.window.showQuickPick(importers, {
    placeHolder: tHost("actionImport"),
  });
  if (picked) {
    await vscode.commands.executeCommand(picked.command);
  }
}

/** Runs one recovery action; a failing command never masks the original error. */
export async function runRecovery(action: RecoveryAction): Promise<void> {
  try {
    switch (action) {
      case "openFolder":
        await vscode.commands.executeCommand("workbench.action.files.openFolder");
        break;
      case "openDesigner":
        await vscode.commands.executeCommand("rpt-studio.openDesigner");
        break;
      case "newReportset":
        await vscode.commands.executeCommand("rpt-studio.newReportset");
        break;
      case "importReport":
        await pickImporter();
        break;
      case "importDataModel":
        await vscode.commands.executeCommand("rpt-studio.importDataModel");
        break;
      case "showProblems":
        await focusView("rptStudio.problems.focus");
        break;
      case "openLosses":
        await focusView("rptStudio.losses.focus");
        break;
      case "runDiagnostics":
        await vscode.commands.executeCommand("rpt-studio.diagnostics");
        break;
    }
  } catch {
    // Recovery is best effort: the original error message already told the
    // user what failed, and a failed recovery command must not throw.
  }
}

/**
 * Shows a host error with its mapped recovery actions. Returns the chosen
 * label (undefined when dismissed) so callers can keep modal flows intact.
 */
export async function showError(
  key: keyof typeof HOST_COPY,
  params?: Record<string, string | number>,
  options?: vscode.MessageOptions
): Promise<string | undefined> {
  const actions = recoveryFor(key);
  const labels = actions.map((action) => recoveryLabel(action));
  const choice = await vscode.window.showErrorMessage(
    tHost(key, params),
    options ?? {},
    ...labels
  );
  const index = choice === undefined ? -1 : labels.indexOf(choice);
  if (index >= 0) {
    await runRecovery(actions[index]);
  }
  return choice;
}

/** A raw (already formatted) error with one explicit recovery action. */
export async function showRecoveryError(
  message: string,
  actions: RecoveryAction[] = ["runDiagnostics"]
): Promise<string | undefined> {
  const labels = actions.map((action) => recoveryLabel(action));
  const choice = await vscode.window.showErrorMessage(message, ...labels);
  const index = choice === undefined ? -1 : labels.indexOf(choice);
  if (index >= 0) {
    await runRecovery(actions[index]);
  }
  return choice;
}

/** The warning counterpart of `showError`: the same mapped recovery actions. */
export async function showWarning(
  key: keyof typeof HOST_COPY,
  params?: Record<string, string | number>,
  options?: vscode.MessageOptions
): Promise<string | undefined> {
  const actions = recoveryFor(key);
  const labels = actions.map((action) => recoveryLabel(action));
  const choice = await vscode.window.showWarningMessage(
    tHost(key, params),
    options ?? {},
    ...labels
  );
  const index = choice === undefined ? -1 : labels.indexOf(choice);
  if (index >= 0) {
    await runRecovery(actions[index]);
  }
  return choice;
}
