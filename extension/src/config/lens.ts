// CodeLens for the project config and reportset files (D020 / WP36). The pure
// `configLensItems` is testable without a host; the provider wraps it in
// `vscode.CodeLens`. Commands that do not exist yet are never offered: the
// Build-all lens lands with WP38.
import * as vscode from "vscode";
import { tHost } from "../hostCopy";

export type LensKind = "config" | "reportset";

export interface ConfigLensItem {
  title: string;
  command: string;
  arguments?: unknown[];
}

/**
 * The lens set for one file kind. `target` is the reportset candidate passed
 * to the open/preview/export commands (undefined = the active/working set).
 */
export function configLensItems(
  kind: LensKind,
  target?: unknown
): ConfigLensItem[] {
  if (kind === "config") {
    return [
      { title: tHost("lensNewReportset"), command: "rpt-studio.newReportset" },
      { title: tHost("lensOpenBundle"), command: "rpt-studio.openBundleFolder" },
    ];
  }
  return [
    {
      title: tHost("lensOpenDesigner"),
      command: "rpt-studio.openDesigner",
      ...(target !== undefined ? { arguments: [target] } : {}),
    },
    {
      title: tHost("lensPreview"),
      command: "rpt-studio.previewPaged",
      ...(target !== undefined ? { arguments: [target] } : {}),
    },
    {
      title: tHost("lensExport"),
      command: "rpt-studio.exportAs",
      ...(target !== undefined ? { arguments: [target] } : {}),
    },
    { title: tHost("lensBundle"), command: "rpt-studio.bundleRuntime" },
  ];
}

/** The candidate a reportset lens passes to the commands (one id per file). */
export function reportsetLensTarget(uri: vscode.Uri): unknown {
  const folder = vscode.workspace.getWorkspaceFolder(uri);
  if (!folder) {
    return undefined;
  }
  // Lazy import avoids a cycle at module load: the classifier is the single
  // path rule (reportset.ts does not import this module).
  const { classifyReportsetUris } = require("../reportset") as typeof import("../reportset");
  const candidates = classifyReportsetUris([uri], folder.uri);
  return candidates.length === 1 ? candidates[0] : undefined;
}

export class ConfigLensProvider implements vscode.CodeLensProvider {
  constructor(private readonly kind: LensKind) {}

  public provideCodeLenses(
    document: vscode.TextDocument
  ): vscode.CodeLens[] {
    const target =
      this.kind === "reportset" ? reportsetLensTarget(document.uri) : undefined;
    const range = new vscode.Range(0, 0, 0, 0);
    return configLensItems(this.kind, target).map(
      (item) =>
        new vscode.CodeLens(range, {
          title: item.title,
          command: item.command,
          arguments: item.arguments,
        })
    );
  }
}
