// Recovery actions for host error notifications (PR10 / D018 support surface).
//
// Every host error must offer at least one action: open the folder, open the
// designer, import a data model, show the loss panel, show Problems, or run the
// diagnostics command. This module is pure and `vscode`-free so the onboarding
// gate (`scripts/test-onboarding.mjs`) can pin the mapping and both languages.
import { Catalog, Locale, resolveLocale, translator } from "./i18n";

export type RecoveryAction =
  | "openFolder"
  | "openDesigner"
  | "newReportset"
  | "importReport"
  | "importDataModel"
  | "showProblems"
  | "openLosses"
  | "runDiagnostics";

export const RECOVERY_LABELS = {
  openFolder: { en: "Open Folder…", it: "Apri cartella…" },
  openDesigner: { en: "Open Designer", it: "Apri designer" },
  newReportset: { en: "New Reportset", it: "Nuovo reportset" },
  importReport: { en: "Import a report…", it: "Importa un report…" },
  importDataModel: { en: "Import Data Model…", it: "Importa modello dati…" },
  showProblems: { en: "Show Problems", it: "Mostra problemi" },
  openLosses: { en: "Show Losses", it: "Mostra perdite" },
  runDiagnostics: { en: "Run Diagnostics", it: "Esegui diagnostica" },
} satisfies Catalog;

/**
 * The recovery action(s) for each host error key (`hostCopy.ts`).
 *
 * The mapping is explicit for every error the host shows; an unknown key still
 * gets the diagnostics action, so a new error can never ship without an action.
 * The onboarding gate also scans `extension/src` for raw
 * `showErrorMessage(tHost(...))` calls and fails when one bypasses this map.
 */
export const ERROR_RECOVERY: Record<string, RecoveryAction[]> = {
  // workspace / reportset gates
  openFolderFirst: ["openFolder"],
  noReportset: ["openDesigner", "importReport"],
  noReportsetPublish: ["openDesigner", "importReport"],
  reportsetNothingToConvert: ["openDesigner"],
  reportsetNothingToNormalize: ["openDesigner"],
  reportsetNothingForSampleData: ["openDesigner"],
  reportsetNoAmbiguity: ["openDesigner", "runDiagnostics"],
  reportsetReservedName: ["newReportset"],
  reportsetExists: ["newReportset"],
  reportsetSealedExists: ["newReportset"],
  reportsetNotPacked: ["runDiagnostics"],

  // opening / saving / converting
  errorPrefixed: ["runDiagnostics"],
  reportsetOpenFailed: ["runDiagnostics"],
  reportsetPackageFailed: ["runDiagnostics"],
  reportsetPackFailed: ["runDiagnostics"],
  reportsetUnpackFailed: ["runDiagnostics"],
  reportsetNormalizeFilesFailed: ["runDiagnostics"],
  reportsetNormalizeEmbeddedFailed: ["runDiagnostics"],
  reportsetEditSampleDataFailed: ["runDiagnostics"],
  reportsetSampleDataInvalid: ["runDiagnostics"],
  editorValidationFailed: ["showProblems", "runDiagnostics"],
  editorChangedOnDisk: ["runDiagnostics"],

  // import / export / runtime
  importFailed: ["importReport", "runDiagnostics"],
  exportFailed: ["showProblems", "runDiagnostics"],
  previewNoReport: ["openDesigner", "importReport"],
  runtimeNotBuilt: ["runDiagnostics"],
  runtimeBundleFailed: ["runDiagnostics"],

  // designer / fields
  designerNeedsReportset: ["newReportset"],
  designerOpenToInsertField: ["openDesigner"],
  designerOpenToBindField: ["openDesigner"],
  designerOpenToInsertModel: ["openDesigner"],
  designerOpenToSwitchView: ["openDesigner"],
  designerOpenToSave: ["openDesigner"],
  designerOpenToRevert: ["openDesigner"],
  designerOpenToInsertBlocks: ["openDesigner"],
  fieldNoneDeclared: ["importDataModel", "openDesigner"],
  fieldSelectBindable: ["openDesigner"],
  designerPaginationFailed: ["showProblems", "runDiagnostics"],

  // data model (D019)
  dataModelNoModel: ["importDataModel"],
  dataModelNoDocument: ["openDesigner"],
  dataModelEditFailed: ["importDataModel", "runDiagnostics"],
  modelImportFailed: ["importDataModel", "runDiagnostics"],
  modelImportUnsupported: ["importDataModel"],
  modelBindOutOfScope: ["openDesigner"],
  modelInsertRefused: ["importDataModel", "openDesigner"],
  modelImportNoDesigner: ["openDesigner"],
  modelSampleNoModel: ["importDataModel"],
  modelSampleNoDesigner: ["openDesigner"],
  modelSampleFailed: ["importDataModel", "runDiagnostics"],
  modelSampleSealed: ["runDiagnostics"],
  validateBindingsNoDocument: ["openDesigner"],

  // loss ledger
  importDoneWithLosses: ["openLosses"],
};

let locale: Locale = "en";

/** The host calls this once at activation with `vscode.env.language`. */
export function setErrorActionsLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

/** At least one action; `runDiagnostics` is the safe default. */
export function recoveryFor(key: string): RecoveryAction[] {
  const actions = ERROR_RECOVERY[key];
  return actions && actions.length > 0 ? actions : ["runDiagnostics"];
}

export function recoveryLabel(action: RecoveryAction): string {
  return translator(RECOVERY_LABELS, locale)(action);
}
