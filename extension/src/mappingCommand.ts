// W4 host integration: `rpt-studio.mapToDataModel` maps an imported report's
// legacy bindings onto a target neutral model (inline or imported from a file)
// and persists the mapping next to the project models.
//
// The engine itself lives in modelMapping.ts (pure, `vscode`-free). This module
// owns the host flow: target picker, summary/confirmation, one undoable edit
// and the `<model_dir>/<targetModelId>.mapping.json` write. The small pure
// helpers at the top are unit-tested without a VS Code host.
import * as vscode from "vscode";
import * as nodeFs from "node:fs/promises";
import * as path from "node:path";
import type { DesignerDocument } from "./designerDocument";
import type { IrDataModel, ProjectIR } from "./ir";
import { loadImportWasm } from "./importers/wasm";
import { tHost, type HostCopyKey } from "./hostCopy";
import {
  applyMapping,
  planMapping,
  serializeMapping,
  MappingError,
  type MappingPlan,
  type MappingRequest,
} from "./modelMapping";
import { findProject, isModelId, validateModelContract } from "./project/workspace";
import { projectRootPath } from "./reportsetPaths";
import { showError, showRecoveryError } from "./hostErrors";

// ── pure summary / persistence helpers ──────────────────────────────────────

export type MappingOutcome = "complete" | "partial" | "blocked";

export interface MappingPlanCounts {
  mappedTables: number;
  mappedFields: number;
  unmappedSources: number;
  unmappedFields: number;
  ambiguous: number;
  warnings: number;
  errors: number;
}

export type MappingTranslate = (
  key: HostCopyKey,
  params?: Record<string, string | number>
) => string;

/** The counts shown in every mapping summary and confirmation. */
export function mappingPlanCounts(plan: MappingPlan): MappingPlanCounts {
  return {
    mappedTables: plan.tables.length,
    mappedFields: plan.fields.length,
    unmappedSources: plan.unmappedSources.length,
    unmappedFields: plan.unmappedFields.length,
    ambiguous: plan.ambiguous.length,
    warnings: plan.warnings.length,
    errors: plan.errors.length,
  };
}

/** Blocking errors refuse the mapping; incomplete-but-valid plans may apply. */
export function mappingPlanOutcome(plan: MappingPlan): MappingOutcome {
  if (!plan.ok) {
    return "blocked";
  }
  return plan.complete ? "complete" : "partial";
}

/** Partial mappings are allowed; a plan with blocking errors is never applied. */
export function mappingPlanCanApply(plan: MappingPlan): boolean {
  return plan.ok;
}

function mappingErrorDetail(plan: MappingPlan): string {
  const shown = plan.errors.slice(0, 3).map((entry) => entry.message);
  const extra = plan.errors.length - shown.length;
  return extra > 0 ? `${shown.join("; ")} (+${extra})` : shown.join("; ");
}

/** The localized confirmation/error text for a plan (complete/partial/blocked). */
export function mappingSummaryText(
  plan: MappingPlan,
  translate: MappingTranslate = tHost
): string {
  const counts = mappingPlanCounts(plan);
  const outcome = mappingPlanOutcome(plan);
  if (outcome === "complete") {
    return translate("mapToDataModelSummaryComplete", { ...counts });
  }
  if (outcome === "partial") {
    return translate("mapToDataModelSummaryPartial", { ...counts });
  }
  return translate("mapToDataModelSummaryBlocked", {
    ...counts,
    detail: mappingErrorDetail(plan),
  });
}

/** A safe file stem/id matching `^[A-Za-z0-9_-]+$`. */
export function safeMappingId(preferred: string, fallback = "model"): string {
  const cleaned = preferred
    .trim()
    .replace(/[^A-Za-z0-9_-]+/g, "-")
    .replace(/^[-_]+|[-_]+$/g, "");
  return cleaned !== "" ? cleaned : fallback;
}

/** `targetModelId` for the persisted mapping: the source id or the model root. */
export function mappingModelId(targetSourceId: string, rootName: string): string {
  const fromSource = safeMappingId(targetSourceId, "");
  if (fromSource !== "") {
    return fromSource;
  }
  return safeMappingId(rootName, "model");
}

export function mappingFileName(targetModelId: string): string {
  return `${safeMappingId(targetModelId, "model")}.mapping.json`;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

// ── data-model file helpers (shared with `rpt-studio.importDataModel`) ───────

/** The model format + data-source kind a picked file maps to (D019 / DM2). */
export function modelFormatFor(
  name: string,
  bytes: Uint8Array
): { format: string; kind: string } | undefined {
  const lower = name.toLowerCase();
  if (lower.endsWith(".schema.json")) {
    return { format: "json-schema", kind: "json" };
  }
  if (lower.endsWith(".dataset.json")) {
    return { format: "dataset", kind: "dataset" };
  }
  if (lower.endsWith(".xsd")) {
    return { format: "xsd", kind: "xsd" };
  }
  if (lower.endsWith(".xml")) {
    return { format: "xml", kind: "xml" };
  }
  if (lower.endsWith(".csv")) {
    return { format: "csv", kind: "csv" };
  }
  if (lower.endsWith(".tsv")) {
    return { format: "tsv", kind: "csv" };
  }
  if (!lower.endsWith(".json")) {
    return undefined;
  }
  // A plain .json is sniffed deterministically: a schema keyword set is a JSON
  // Schema, a table set is a dataset descriptor, anything else is a sample.
  const text = Buffer.from(bytes).toString("utf8").trim();
  try {
    const value = JSON.parse(text) as Record<string, unknown>;
    if (
      typeof value.$schema === "string" ||
      "properties" in value ||
      "definitions" in value ||
      "$defs" in value
    ) {
      return { format: "json-schema", kind: "json" };
    }
    if ("tables" in value || "columns" in value) {
      return { format: "dataset", kind: "dataset" };
    }
  } catch {
    // The importer reports the syntax error with its JSON pointer.
  }
  return { format: "json-sample", kind: "json" };
}

/** A data source id derived from the file name (`orders.schema.json` → `orders`). */
export function sourceIdFromName(name: string): string {
  const stem = name
    .replace(/\.(schema|dataset)\.json$/i, "")
    .replace(/\.(json|xsd|xml|csv|tsv)$/i, "");
  const id = stem.replace(/[^A-Za-z0-9_-]+/g, "-").replace(/^[-_]+|[-_]+$/g, "");
  return id !== "" ? id : "data";
}

/** The source the imported model lands in: replace an existing modelless source,
 * pick one, or mint a new id. */
export async function pickDataSourceId(
  ir: ProjectIR,
  defaultId: string
): Promise<string | undefined> {
  const sources = ir.dataSources ?? [];
  if (sources.length === 0) {
    return defaultId;
  }
  if (sources.length === 1 && !sources[0].model) {
    return sources[0].id;
  }
  type Item = vscode.QuickPickItem & { id?: string };
  const items: Item[] = sources.map((source) => ({
    label: source.id,
    description: `${source.kind}${source.model ? " · model" : ""}`,
    id: source.id,
  }));
  items.push({ label: tHost("modelImportNewSource") });
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: tHost("modelImportSourcePlaceholder"),
    matchOnDescription: true,
  });
  if (!picked) {
    return undefined;
  }
  if (picked.id) {
    return picked.id;
  }
  const raw = await vscode.window.showInputBox({
    prompt: tHost("modelImportSourcePrompt"),
    value: defaultId,
    validateInput: (value) => {
      const id = value.trim();
      if (!/^[A-Za-z0-9_-]+$/.test(id)) {
        return tHost("modelImportSourceInvalid");
      }
      if (sources.some((source) => source.id === id)) {
        return tHost("modelImportSourceExists");
      }
      return undefined;
    },
  });
  return raw?.trim() || undefined;
}

// ── persistence ─────────────────────────────────────────────────────────────

async function persistMapping(
  plan: MappingPlan,
  document: DesignerDocument
): Promise<void> {
  const root = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  if (!root) {
    return;
  }
  const ref = document.reportset;
  let project: ReturnType<typeof findProject>;
  try {
    project = findProject(
      projectRootPath({
        id: ref.id,
        form: ref.form,
        rootPath: ref.root.fsPath,
      }),
      root
    );
  } catch {
    project = undefined;
  }
  if (!project) {
    return;
  }
  if (!project.modelDir || !project.modelDirValid) {
    void vscode.window.showWarningMessage(
      tHost("mapToDataModelSaveFailed", {
        file: project.modelDirRelative,
        message: tHost("mapToDataModelModelDirInvalid"),
      })
    );
    return;
  }
  const file = path.join(project.modelDir, mappingFileName(plan.targetModelId));
  try {
    await nodeFs.mkdir(project.modelDir, { recursive: true });
    await nodeFs.writeFile(file, serializeMapping(plan), "utf8");
  } catch (err) {
    void vscode.window.showWarningMessage(
      tHost("mapToDataModelSaveFailed", { file, message: errorMessage(err) })
    );
  }
}

// ── command ─────────────────────────────────────────────────────────────────

type TargetPickItem = vscode.QuickPickItem & {
  sourceId?: string;
  model?: IrDataModel;
  importFile?: boolean;
};

/**
 * `rpt-studio.mapToDataModel`: pick an inline target model (or import a model
 * file), plan the auto-mapping, confirm the summary, apply it as one undoable
 * document edit and persist the mapping in the project model directory.
 */
export async function mapToDataModelCommand(
  context: vscode.ExtensionContext,
  document: DesignerDocument | undefined
): Promise<void> {
  if (!document) {
    const choice = await vscode.window.showWarningMessage(
      tHost("mapToDataModelNoDesigner"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  const ir = document.ir;
  const items: TargetPickItem[] = [];
  for (const source of ir.dataSources ?? []) {
    if (!source.model) {
      continue;
    }
    items.push({
      label: source.id,
      description: `${source.kind} · ${source.model.root.name}`,
      detail: source.description,
      sourceId: source.id,
      model: source.model,
    });
  }
  items.push({
    label: tHost("mapToDataModelImportOption"),
    description: tHost("mapToDataModelImportDescription"),
    importFile: true,
  });
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: tHost("mapToDataModelPickTarget"),
    matchOnDescription: true,
  });
  if (!picked) {
    return;
  }

  let targetSourceId: string;
  let targetModel: IrDataModel;
  let targetSourceKind: string | undefined;
  if (picked.importFile) {
    const pick = await vscode.window.showOpenDialog({
      canSelectMany: false,
      filters: {
        [tHost("modelImportFilter")]: ["json", "xsd", "xml", "csv", "tsv"],
      },
      openLabel: tHost("actionImport"),
    });
    const file = pick?.[0];
    if (!file) {
      return;
    }
    const name = file.path.split("/").pop() ?? "model.json";
    let bytes: Uint8Array;
    try {
      bytes = new Uint8Array(await vscode.workspace.fs.readFile(file));
    } catch (err) {
      void showError("modelImportFailed", { message: errorMessage(err) });
      return;
    }
    const format = modelFormatFor(name, bytes);
    if (!format) {
      void showError("modelImportUnsupported", { name });
      return;
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(
        loadImportWasm(context.extensionUri).import_data_model(format.format, bytes)
      ) as unknown;
    } catch (err) {
      void showError("modelImportFailed", { message: errorMessage(err) });
      return;
    }
    const contract = validateModelContract(parsed);
    if (!contract.model) {
      void showError("mapToDataModelFailed", {
        message: contract.issues
          .map((issue) => `${issue.path || "/"}: ${issue.message}`)
          .join("; "),
      });
      return;
    }
    targetModel = contract.model;
    const id = await pickDataSourceId(ir, sourceIdFromName(name));
    if (!id) {
      return;
    }
    targetSourceId = id;
    targetSourceKind = format.kind;
  } else {
    if (!picked.sourceId || !picked.model) {
      return;
    }
    targetSourceId = picked.sourceId;
    targetModel = picked.model;
  }

  if (!isModelId(targetSourceId)) {
    void vscode.window.showWarningMessage(
      tHost("mapToDataModelInvalidSource", { id: targetSourceId })
    );
    return;
  }

  const request: MappingRequest = {
    ir,
    targetSourceId,
    targetModel,
    targetModelId: mappingModelId(targetSourceId, targetModel.root.name),
    ...(targetSourceKind ? { targetSourceKind } : {}),
  };
  let plan: MappingPlan;
  try {
    plan = planMapping(ir, request);
  } catch (err) {
    void showError("mapToDataModelFailed", { message: errorMessage(err) });
    return;
  }

  const outcome = mappingPlanOutcome(plan);
  const summary = mappingSummaryText(plan, tHost);
  if (!mappingPlanCanApply(plan)) {
    void showRecoveryError(summary, ["runDiagnostics"]);
    return;
  }
  if (outcome === "complete") {
    const apply = tHost("actionApplyMapping");
    const choice = await vscode.window.showInformationMessage(
      summary,
      { modal: true },
      apply,
      tHost("actionCancel")
    );
    if (choice !== apply) {
      return;
    }
  } else {
    const apply = tHost("actionApplyPartialMapping");
    const choice = await vscode.window.showWarningMessage(
      summary,
      { modal: true },
      apply,
      tHost("actionCancel")
    );
    if (choice !== apply) {
      return;
    }
  }

  let mappedIr: ProjectIR;
  try {
    mappedIr = applyMapping(ir, plan);
  } catch (err) {
    const message =
      err instanceof MappingError && err.diagnostics.length > 0
        ? err.diagnostics.map((entry) => entry.message).join("; ")
        : errorMessage(err);
    void showError("mapToDataModelFailed", { message });
    return;
  }
  document.applyEdit(ir, mappedIr, tHost("undoMapToDataModel"));
  await persistMapping(plan, document);

  const counts = mappingPlanCounts(plan);
  const done = tHost("mapToDataModelDone", {
    source: plan.targetSourceId,
    ...counts,
  });
  if (outcome === "partial" || counts.warnings > 0) {
    void vscode.window.showWarningMessage(done);
  } else {
    void vscode.window.showInformationMessage(done);
  }
}
