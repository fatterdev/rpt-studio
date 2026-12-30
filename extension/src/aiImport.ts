// AI-assisted import flow (v2-native).
//
// The legacy importer produces a v2 document plus a loss ledger. This module
// closes the loop: it presents the semantic view, the open losses, the
// runtime diagnostics and (optionally) the layout-parity result to an AI
// provider, applies the provider's v2 edits on a scratch copy, validates,
// renders and layout-checks every candidate, and keeps only improvements.
// Every accepted loss resolution is recorded as a normal `decisions[]` entry;
// the whole session is written as an auditable `ai-import-report.json`.
//
// The module is vscode-free: the extension host, the MCP server and the
// `ai-import` CLI all call the same orchestration. Provider calls are isolated
// behind `AiProvider`; `HeuristicAiProvider` is a deterministic offline solver
// for the common loss families, and `OpenAiCompatibleProvider` speaks the
// standard `/chat/completions` protocol (local llama.cpp/Strix or a remote
// gateway).
import { createHash } from "node:crypto";
import {
  CoreFinding,
  CoreHtmlRender,
  CoreLayoutSnapshot,
  CoreRuntimeDiagnostic,
  CoreValidationReport,
  canonicalIrText,
  compileExpr,
  migrateReport,
  recomputeGrid,
  renderLayout,
  renderToHtml,
  sampleData,
  semanticView,
  validateReport,
  writeReport,
} from "./coreWasm";
import {
  IrLossEntry,
  IrNode,
  ProjectIR,
  ROOT_NODE_ID,
  walkNodes,
} from "./ir";
import { importWasm } from "./importers/wasm";
import {
  LossEditOp,
  LossPatch,
  applyJsonPointerOps,
  findNodeAnywhere,
  getJsonPointer,
  lossLedgerMarkdown,
  resolveLossEntry,
} from "./lossLedger";
import { sha256OfBase64 } from "./reportsetCore";

export type LegacyImporterId =
  | "crystal"
  | "rdl"
  | "jrxml"
  | "birt"
  | "frx"
  | "mrt"
  | "repx";

export function importerForSource(sourceName: string): LegacyImporterId | undefined {
  const lower = sourceName.toLowerCase();
  if (lower.endsWith(".rpt")) return "crystal";
  if (lower.endsWith(".rdl")) return "rdl";
  if (lower.endsWith(".jrxml")) return "jrxml";
  if (lower.endsWith(".rptdesign")) return "birt";
  if (lower.endsWith(".frx")) return "frx";
  if (lower.endsWith(".mrt")) return "mrt";
  if (lower.endsWith(".repx")) return "repx";
  return undefined;
}

export interface LegacyImportResult {
  ir: ProjectIR;
  report?: unknown;
  diagnostics?: unknown[];
}

/** Runs one legacy importer through the vendored import wasm. */
export function importLegacy(
  importerId: LegacyImporterId,
  bytes: Uint8Array,
  sourceName: string
): LegacyImportResult {
  const wasm = importWasm();
  const raw =
    importerId === "crystal"
      ? wasm.import_report(bytes, sourceName)
      : importerId === "rdl"
        ? wasm.import_rdl(bytes, sourceName)
        : importerId === "jrxml"
          ? wasm.import_jrxml(bytes, sourceName)
          : importerId === "birt"
            ? wasm.import_birt(bytes, sourceName)
            : importerId === "frx"
              ? wasm.import_frx(bytes, sourceName)
              : importerId === "mrt"
                ? wasm.import_mrt(bytes, sourceName)
                : wasm.import_repx(bytes, sourceName);
  const parsed = JSON.parse(raw) as LegacyImportResult;
  // Normalize through the v2 reader/migrator so the orchestration always
  // holds the canonical in-memory shape.
  const migrated = migrateReport(JSON.stringify(parsed.ir));
  return { ...parsed, ir: migrated.ir };
}

/** The decoded source context (Crystal only): formula bodies, source object
 * geometry, subreport inventory. Returns undefined when the importer wasm
 * does not expose it or the source is not Crystal. */
export function readSourceContext(bytes: Uint8Array): unknown {
  const wasm = importWasm();
  if (typeof wasm.source_context !== "function") {
    return undefined;
  }
  try {
    return JSON.parse(wasm.source_context(bytes)) as unknown;
  } catch {
    return undefined;
  }
}

// ---------------------------------------------------------------------------
// Provider contract
// ---------------------------------------------------------------------------

export type AiRepairAction =
  | { kind: "resolveLoss"; occurrenceId: string; patch: LossPatch }
  | { kind: "mergePatch"; patch: Record<string, unknown> }
  | { kind: "setNodeNotes"; nodeId: string; notes: string }
  | { kind: "edit"; summary: string; ops: LossEditOp[] };

export interface AiRepairProposal {
  summary?: string;
  actions: AiRepairAction[];
  done?: boolean;
}

export interface LayoutCheckResult {
  score: number;
  verdict: string;
  missingTexts?: number;
  extraTexts?: number;
  movedTexts?: number;
  missingGeometry?: number;
  extraGeometry?: number;
  issues?: string[];
}

export interface AiRepairRequest {
  reportId: string;
  sourceName: string;
  round: number;
  maxRounds: number;
  layout: string;
  /** The live v2 document (never serialized into the model brief; the
   * heuristic provider and local validators read it directly). */
  document: ProjectIR;
  semanticView: unknown;
  definition?: string;
  openLosses: IrLossEntry[];
  validation: CoreValidationReport;
  render: {
    ok: boolean;
    warnings: CoreRuntimeDiagnostic[];
    errors: CoreRuntimeDiagnostic[];
  };
  layoutSummary: {
    pages: number;
    texts: number;
    geometry: number;
    warnings: number;
    errors: number;
  };
  sourceContext?: unknown;
  layoutCheck?: LayoutCheckResult;
  history: Array<{
    round: number;
    outcome: string;
    summary: string;
    actions: string[];
  }>;
}

export interface AiProvider {
  readonly name: string;
  readonly model?: string;
  readonly baseUrl?: string;
  propose(request: AiRepairRequest, signal?: AbortSignal): Promise<AiRepairProposal>;
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

export interface EvaluationSummary {
  validationErrors: number;
  validationWarnings: number;
  renderErrors: number;
  renderWarnings: number;
  openLosses: number;
  outOfScopeLosses: number;
  layoutPages: number;
  layoutTexts: number;
  layoutGeometry: number;
  layoutScore?: number;
  layoutVerdict?: string;
  cost: number;
}

interface Evaluation {
  validation: CoreValidationReport;
  render: CoreHtmlRender;
  layout?: CoreLayoutSnapshot;
  openLosses: IrLossEntry[];
  outOfScopeLosses: IrLossEntry[];
  layoutCheck?: LayoutCheckResult;
  summary: EvaluationSummary;
}

function safeSampleData(irJson: string): unknown {
  try {
    return sampleData(irJson);
  } catch {
    return {};
  }
}

function evaluateIr(ir: ProjectIR): Omit<Evaluation, "layoutCheck" | "summary"> {
  const text = JSON.stringify(ir);
  const validation = validateReport(text);
  const sample = safeSampleData(text);
  const dataJson = JSON.stringify(sample ?? {});
  let render: CoreHtmlRender;
  try {
    render = renderToHtml(text, dataJson, "{}");
  } catch (err) {
    render = {
      ok: false,
      html: "",
      warnings: [],
      errors: [
        {
          code: "ai.render",
          severity: "error",
          message: err instanceof Error ? err.message : String(err),
        },
      ],
    };
  }
  let layout: CoreLayoutSnapshot | undefined;
  try {
    layout = renderLayout(text, dataJson, "{}");
  } catch {
    layout = undefined;
  }
  const losses = ir.losses ?? [];
  return {
    validation,
    render,
    layout,
    openLosses: losses.filter((loss) => loss.status === "open"),
    outOfScopeLosses: losses.filter((loss) => loss.status !== "open"),
  };
}

function summarize(
  evaluated: Omit<Evaluation, "layoutCheck" | "summary">,
  layoutCheck?: LayoutCheckResult
): EvaluationSummary {
  let texts = 0;
  let geometry = 0;
  for (const page of evaluated.layout?.pages ?? []) {
    for (const op of page.ops) {
      if (op.kind === "text") texts += 1;
      else geometry += 1;
    }
  }
  const errors = evaluated.validation.errors.length;
  const renderErrors = evaluated.render.errors.length;
  const open = evaluated.openLosses.length;
  const warnings =
    evaluated.validation.warnings.length + evaluated.render.warnings.length;
  const layoutPenalty = layoutCheck ? Math.max(0, 1 - layoutCheck.score) : 0;
  const cost =
    errors * 1_000_000 +
    renderErrors * 200_000 +
    open * 10_000 +
    layoutPenalty * 5_000 +
    warnings * 5;
  return {
    validationErrors: errors,
    validationWarnings: evaluated.validation.warnings.length,
    renderErrors,
    renderWarnings: evaluated.render.warnings.length,
    openLosses: open,
    outOfScopeLosses: evaluated.outOfScopeLosses.length,
    layoutPages: evaluated.layout?.pages.length ?? 0,
    layoutTexts: texts,
    layoutGeometry: geometry,
    layoutScore: layoutCheck?.score,
    layoutVerdict: layoutCheck?.verdict,
    cost,
  };
}

async function evaluate(
  ir: ProjectIR,
  layoutCheck?: (ir: ProjectIR) => Promise<LayoutCheckResult | undefined> | LayoutCheckResult | undefined
): Promise<Evaluation> {
  const base = evaluateIr(ir);
  const check = layoutCheck ? await layoutCheck(ir) : undefined;
  return { ...base, layoutCheck: check, summary: summarize(base, check) };
}

// ---------------------------------------------------------------------------
// Action application
// ---------------------------------------------------------------------------

const PATCHABLE_TOP_LEVEL = new Set([
  "layout",
  "meta",
  "document",
  "pageSetup",
  "fields",
  "dataSources",
  "totals",
]);

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

/** RFC 7386 merge patch (the same semantics as the MCP patch tool). */
export function mergePatch(target: unknown, patch: unknown): unknown {
  if (!isPlainObject(patch)) {
    return structuredClone(patch);
  }
  const out: Record<string, unknown> = isPlainObject(target)
    ? structuredClone(target)
    : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) {
      delete out[key];
    } else {
      out[key] = mergePatch(out[key], value);
    }
  }
  return out;
}

function replaceRoot(target: Record<string, unknown>, next: Record<string, unknown>): void {
  for (const key of Object.keys(target)) {
    delete target[key];
  }
  Object.assign(target, next);
}

function validateActionShape(action: unknown): string | undefined {
  if (!isPlainObject(action)) {
    return "action is not an object";
  }
  switch (action.kind) {
    case "resolveLoss":
      if (typeof action.occurrenceId !== "string" || !isPlainObject(action.patch)) {
        return "resolveLoss needs occurrenceId and patch";
      }
      return undefined;
    case "mergePatch":
      if (!isPlainObject(action.patch)) {
        return "mergePatch needs a patch object";
      }
      return undefined;
    case "setNodeNotes":
      if (typeof action.nodeId !== "string" || typeof action.notes !== "string") {
        return "setNodeNotes needs nodeId and notes";
      }
      return undefined;
    case "edit":
      if (typeof action.summary !== "string" || !Array.isArray(action.ops)) {
        return "edit needs summary and ops";
      }
      return undefined;
    default:
      return `unknown action kind ${String(action.kind)}`;
  }
}

function compilePatchExpr(patch: LossPatch): void {
  if (patch.kind === "binding" || patch.kind === "filter" || patch.kind === "visibility") {
    const expr = patch.kind === "filter" ? patch.filter : patch.expr;
    if (!expr || expr.lang !== "rhai" || typeof expr.source !== "string" || !expr.source.trim()) {
      throw new Error(`${patch.kind} patch needs a non-empty rhai expression`);
    }
    compileExpr(expr.source);
  }
}

interface AppliedActions {
  resolved: Array<{
    occurrenceId: string;
    catalogId: string;
    sourceRef: string;
    patchKind: string;
    summary: string;
  }>;
  applied: string[];
}

/** Applies proposed actions to a cloned IR; throws on the first invalid action. */
export function applyActions(
  ir: ProjectIR,
  actions: AiRepairAction[]
): { ir: ProjectIR; result: AppliedActions } {
  const scratch = structuredClone(ir) as ProjectIR;
  const result: AppliedActions = { resolved: [], applied: [] };
  for (const raw of actions) {
    const shapeError = validateActionShape(raw);
    if (shapeError) {
      throw new Error(shapeError);
    }
    const action = raw as AiRepairAction;
    switch (action.kind) {
      case "resolveLoss": {
        compilePatchExpr(action.patch);
        const entry = (scratch.losses ?? []).find(
          (loss) => loss.occurrenceId === action.occurrenceId
        );
        if (!entry) {
          throw new Error(`unknown loss occurrence ${action.occurrenceId}`);
        }
        const applied = resolveLossEntry(scratch, action.occurrenceId, action.patch);
        if (!applied.ok) {
          throw new Error(applied.error);
        }
        result.resolved.push({
          occurrenceId: entry.occurrenceId,
          catalogId: entry.catalogId,
          sourceRef: entry.sourceRef,
          patchKind: action.patch.kind,
          summary:
            action.patch.kind === "edit"
              ? action.patch.summary
              : `${action.patch.kind} patch`,
        });
        result.applied.push(`resolveLoss:${entry.catalogId}:${entry.sourceRef}`);
        break;
      }
      case "mergePatch": {
        for (const key of Object.keys(action.patch)) {
          if (!PATCHABLE_TOP_LEVEL.has(key)) {
            throw new Error(`mergePatch cannot edit top-level key ${JSON.stringify(key)}`);
          }
        }
        if ("schemaVersion" in action.patch) {
          throw new Error("mergePatch cannot edit schemaVersion");
        }
        const merged = mergePatch(scratch, action.patch);
        if (!isPlainObject(merged)) {
          throw new Error("mergePatch produced a non-object document");
        }
        replaceRoot(scratch as unknown as Record<string, unknown>, merged);
        result.applied.push(`mergePatch:${Object.keys(action.patch).join(",")}`);
        break;
      }
      case "setNodeNotes": {
        const node = findNodeAnywhere(scratch, action.nodeId);
        if (!node) {
          throw new Error(`unknown node ${action.nodeId}`);
        }
        if (action.notes.trim().length === 0) {
          delete node.notes;
        } else {
          node.notes = action.notes;
        }
        result.applied.push(`setNodeNotes:${action.nodeId}`);
        break;
      }
      case "edit": {
        if (action.summary.trim().length === 0) {
          throw new Error("edit needs a non-empty summary");
        }
        const edited = applyJsonPointerOps(scratch, action.ops);
        if (!edited.ok) {
          throw new Error(edited.error);
        }
        if (!isPlainObject(edited.value)) {
          throw new Error("edit produced a non-object document");
        }
        replaceRoot(scratch as unknown as Record<string, unknown>, edited.value);
        result.applied.push(`edit:${action.summary}`);
        break;
      }
    }
  }
  return { ir: scratch, result };
}

// ---------------------------------------------------------------------------
// Orchestration
// ---------------------------------------------------------------------------

export interface AiRepairRound {
  round: number;
  proposalSummary: string;
  actions: AiRepairAction[];
  outcome: "accepted" | "rejected" | "noop" | "error";
  reason?: string;
  findings?: CoreFinding[];
  before: EvaluationSummary;
  after?: EvaluationSummary;
  durationMs: number;
}

export interface AssistedImportReport {
  schemaVersion: 1;
  reportId: string;
  sourceName: string;
  importer: LegacyImporterId;
  provider: { name: string; model?: string; baseUrl?: string };
  startedAt: string;
  finishedAt: string;
  initial: EvaluationSummary;
  final: EvaluationSummary;
  rounds: AiRepairRound[];
  resolvedLosses: AppliedActions["resolved"];
  remainingOpenLosses: IrLossEntry[];
  remainingOutOfScopeLosses: number;
  acceptedActions: number;
}

export interface AssistedImportOptions {
  bytes: Uint8Array;
  sourceName: string;
  reportId: string;
  importerId?: LegacyImporterId;
  provider: AiProvider;
  maxRounds?: number;
  layoutCheck?: (
    ir: ProjectIR,
    round: number
  ) => Promise<LayoutCheckResult | undefined> | LayoutCheckResult | undefined;
  signal?: AbortSignal;
  log?: (event: string, data?: Record<string, unknown>) => void;
  now?: () => Date;
  /** Pre-imported document (the CLI path for an existing .rpts/.rptz). */
  initialIr?: ProjectIR;
  sourceContext?: unknown;
}

export interface AssistedImportResult {
  ir: ProjectIR;
  text: string;
  report: AssistedImportReport;
  ledger: string;
}

function definitionForBrief(ir: ProjectIR): string | undefined {
  try {
    const text = canonicalIrText(ir);
    return text.length <= 120_000 ? text : undefined;
  } catch {
    return undefined;
  }
}

function semanticViewForBrief(ir: ProjectIR, reportId: string): unknown {
  const text = JSON.stringify(ir);
  try {
    const depth4 = semanticView(text, reportId, "file", 4);
    if (JSON.stringify(depth4).length <= 120_000) {
      return depth4;
    }
    return semanticView(text, reportId, "file", 2);
  } catch {
    return { id: reportId, layout: ir.layout, meta: ir.meta };
  }
}

function layoutSummaryOf(evaluation: Evaluation): AiRepairRequest["layoutSummary"] {
  return {
    pages: evaluation.layout?.pages.length ?? 0,
    texts: evaluation.summary.layoutTexts,
    geometry: evaluation.summary.layoutGeometry,
    warnings: evaluation.layout?.warnings.length ?? 0,
    errors: evaluation.layout?.errors.length ?? 0,
  };
}

/** Runs the full assisted import: import -> propose -> validate/render/layout
 * gate -> keep improvements -> repeat. */
export async function runAssistedImport(
  options: AssistedImportOptions
): Promise<AssistedImportResult> {
  const now = options.now ?? (() => new Date());
  const startedAt = now().toISOString();
  const maxRounds = Math.max(1, options.maxRounds ?? 4);
  const importerId = options.importerId ?? importerForSource(options.sourceName) ?? "crystal";
  const log = options.log ?? (() => undefined);

  let initialIr: ProjectIR;
  if (options.initialIr) {
    initialIr = structuredClone(options.initialIr) as ProjectIR;
  } else {
    const imported = importLegacy(importerId, options.bytes, options.sourceName);
    initialIr = imported.ir;
  }
  const sourceContext =
    options.sourceContext ??
    (importerId === "crystal" && !options.initialIr
      ? readSourceContext(options.bytes)
      : undefined);

  let current = structuredClone(initialIr) as ProjectIR;
  let currentEval = await evaluate(current, options.layoutCheck
    ? (ir) => options.layoutCheck!(ir, 0)
    : undefined);
  const initialSummary = currentEval.summary;

  const rounds: AiRepairRound[] = [];
  const resolvedLosses: AppliedActions["resolved"] = [];
  let acceptedActions = 0;

  const done = (evaluation: Evaluation): boolean =>
    evaluation.validation.errors.length === 0 &&
    evaluation.render.errors.length === 0 &&
    evaluation.openLosses.length === 0 &&
    (!evaluation.layoutCheck || evaluation.layoutCheck.score >= 0.98);

  for (let round = 1; round <= maxRounds && !done(currentEval); round += 1) {
    const request: AiRepairRequest = {
      reportId: options.reportId,
      sourceName: options.sourceName,
      round,
      maxRounds,
      layout: current.layout,
      document: current,
      semanticView: semanticViewForBrief(current, options.reportId),
      definition: definitionForBrief(current),
      openLosses: currentEval.openLosses,
      validation: currentEval.validation,
      render: {
        ok: currentEval.render.ok,
        warnings: currentEval.render.warnings,
        errors: currentEval.render.errors,
      },
      layoutSummary: layoutSummaryOf(currentEval),
      sourceContext,
      layoutCheck: currentEval.layoutCheck,
      history: rounds.map((entry) => ({
        round: entry.round,
        outcome: entry.outcome,
        summary: entry.proposalSummary,
        actions: entry.actions.map((action) => action.kind),
      })),
    };
    const roundStarted = Date.now();
    let proposal: AiRepairProposal;
    try {
      proposal = await options.provider.propose(request, options.signal);
    } catch (err) {
      rounds.push({
        round,
        proposalSummary: "",
        actions: [],
        outcome: "error",
        reason: err instanceof Error ? err.message : String(err),
        before: currentEval.summary,
        durationMs: Date.now() - roundStarted,
      });
      break;
    }
    const actions = Array.isArray(proposal.actions) ? proposal.actions : [];
    const proposalSummary = proposal.summary ?? "";
    if (actions.length === 0) {
      rounds.push({
        round,
        proposalSummary,
        actions: [],
        outcome: "noop",
        reason: "provider proposed no actions",
        before: currentEval.summary,
        durationMs: Date.now() - roundStarted,
      });
      // The document state did not change; asking again would only repeat the
      // same brief. Stop and report the remaining findings.
      break;
    }

    let candidateIr: ProjectIR;
    let applied: AppliedActions;
    try {
      const result = applyActions(current, actions);
      candidateIr = result.ir;
      applied = result.result;
      const validation = validateReport(JSON.stringify(candidateIr));
      if (validation.errors.length > 0) {
        rounds.push({
          round,
          proposalSummary,
          actions,
          outcome: "rejected",
          reason: "candidate failed validation",
          findings: validation.errors,
          before: currentEval.summary,
          durationMs: Date.now() - roundStarted,
        });
        continue;
      }
      const recomputed = recomputeGrid(JSON.stringify(candidateIr));
      candidateIr = recomputed.ir;
    } catch (err) {
      rounds.push({
        round,
        proposalSummary,
        actions,
        outcome: "rejected",
        reason: err instanceof Error ? err.message : String(err),
        before: currentEval.summary,
        durationMs: Date.now() - roundStarted,
      });
      continue;
    }

    let candidateEval: Evaluation;
    try {
      candidateEval = await evaluate(
        candidateIr,
        options.layoutCheck ? (ir) => options.layoutCheck!(ir, round) : undefined
      );
    } catch (err) {
      rounds.push({
        round,
        proposalSummary,
        actions,
        outcome: "rejected",
        reason: err instanceof Error ? err.message : String(err),
        before: currentEval.summary,
        durationMs: Date.now() - roundStarted,
      });
      continue;
    }

    const improved = candidateEval.summary.cost < currentEval.summary.cost;
    if (!improved) {
      rounds.push({
        round,
        proposalSummary,
        actions,
        outcome: "rejected",
        reason: "candidate did not improve the objective",
        findings: [
          {
            severity: "warning",
            code: "ai.noImprovement",
            message: `cost ${currentEval.summary.cost} -> ${candidateEval.summary.cost}`,
          },
        ],
        before: currentEval.summary,
        after: candidateEval.summary,
        durationMs: Date.now() - roundStarted,
      });
      continue;
    }

    // Accept: canonicalize the document, persist the ledger decisions.
    const canonicalText = writeReport(JSON.stringify(candidateIr));
    candidateIr = JSON.parse(canonicalText) as ProjectIR;
    // writeReport validates and re-serializes; keep the evaluated summary
    // (the document is semantically identical).
    rounds.push({
      round,
      proposalSummary,
      actions,
      outcome: "accepted",
      before: currentEval.summary,
      after: candidateEval.summary,
      durationMs: Date.now() - roundStarted,
    });
    resolvedLosses.push(...applied.resolved);
    acceptedActions += applied.applied.length;
    current = candidateIr;
    currentEval = candidateEval;
    log("ai.round.accepted", {
      round,
      cost: candidateEval.summary.cost,
      openLosses: candidateEval.summary.openLosses,
      layoutScore: candidateEval.layoutCheck?.score,
    });
    if (proposal.done && !done(currentEval)) {
      // Provider asked to stop; keep the best accepted state.
      break;
    }
  }

  // Final state: the last accepted state (which is also the best by cost).
  const finalIr = current;
  const finalEval = currentEval;
  const finalText = writeReport(JSON.stringify(finalIr));
  const canonicalIr = JSON.parse(finalText) as ProjectIR;
  const report: AssistedImportReport = {
    schemaVersion: 1,
    reportId: options.reportId,
    sourceName: options.sourceName,
    importer: importerId,
    provider: {
      name: options.provider.name,
      model: options.provider.model,
      baseUrl: options.provider.baseUrl,
    },
    startedAt,
    finishedAt: now().toISOString(),
    initial: initialSummary,
    final: finalEval.summary,
    rounds,
    resolvedLosses,
    remainingOpenLosses: finalEval.openLosses,
    remainingOutOfScopeLosses: finalEval.outOfScopeLosses.length,
    acceptedActions,
  };
  log("ai.finished", {
    reportId: options.reportId,
    rounds: rounds.length,
    openLosses: finalEval.openLosses.length,
    layoutScore: finalEval.layoutCheck?.score,
  });
  return {
    ir: canonicalIr,
    text: finalText,
    report,
    ledger: lossLedgerMarkdown(canonicalIr, sha256OfBase64),
  };
}

// ---------------------------------------------------------------------------
// Deterministic offline provider (heuristic solver)
// ---------------------------------------------------------------------------

interface SourceFormula {
  name: string;
  text: string;
  syntax?: string;
  subreport?: string;
}

interface SourceObject {
  name: string;
  kind: string;
  area?: string;
  section?: string;
  subreport?: string;
  boundsMm?: { x: number; y: number; width: number; height: number };
  detail?: Record<string, unknown>;
}

interface SourceContextShape {
  formulas?: SourceFormula[];
  objects?: SourceObject[];
  subreports?: Array<{ name: string; hasBody?: boolean; objectCount?: number }>;
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function findNodeForLoss(ir: ProjectIR, entry: IrLossEntry): IrNode | undefined {
  for (const id of entry.nodeIds ?? []) {
    const node = findNodeAnywhere(ir, id);
    if (node) return node;
  }
  const suffix = entry.sourceRef.includes(": ")
    ? entry.sourceRef.slice(entry.sourceRef.lastIndexOf(": ") + 2)
    : entry.sourceRef;
  let match: IrNode | undefined;
  walkNodes(ir, (node) => {
    if (match) return;
    if (node.id === entry.sourceRef || node.id === suffix) {
      match = node;
      return;
    }
    if (entry.sourceRef.startsWith("subreport ") && node.id.endsWith(`-${suffix}`)) {
      match = node;
      return;
    }
    if (
      entry.payload &&
      (node.data?.fieldPath === entry.payload || node.totalId === entry.payload)
    ) {
      match = node;
    }
  });
  return match;
}

/** JSON pointer of a node inside the document tree (`/document/...`). */
export function findNodePointer(ir: ProjectIR, nodeId: string): string | undefined {
  const walk = (node: unknown, pointer: string): string | undefined => {
    if (!isPlainObject(node)) return undefined;
    if (node.id === nodeId) return pointer;
    const children = node.children;
    if (Array.isArray(children)) {
      for (let index = 0; index < children.length; index += 1) {
        const found = walk(children[index], `${pointer}/children/${index}`);
        if (found) return found;
      }
    }
    const table = node.table;
    if (isPlainObject(table) && Array.isArray(table.rows)) {
      for (let r = 0; r < table.rows.length; r += 1) {
        const row = table.rows[r];
        if (!isPlainObject(row) || !Array.isArray(row.cells)) continue;
        for (let c = 0; c < row.cells.length; c += 1) {
          const cell = row.cells[c];
          if (!isPlainObject(cell) || !Array.isArray(cell.children)) continue;
          for (let k = 0; k < cell.children.length; k += 1) {
            const found = walk(
              cell.children[k],
              `${pointer}/table/rows/${r}/cells/${c}/children/${k}`
            );
            if (found) return found;
          }
        }
      }
    }
    const repeat = node.repeat;
    if (isPlainObject(repeat) && Array.isArray(repeat.groups)) {
      for (let g = 0; g < repeat.groups.length; g += 1) {
        const group = repeat.groups[g];
        if (!isPlainObject(group)) continue;
        for (const band of ["header", "footer"]) {
          if (isPlainObject(group[band])) {
            const found = walk(group[band], `${pointer}/repeat/groups/${g}/${band}`);
            if (found) return found;
          }
        }
      }
    }
    return undefined;
  };
  return walk(ir.document, "/document");
}

function sectionPointerForArea(ir: ProjectIR, area: string | undefined): string {
  const root = "/document/children";
  if (!area) return root;
  const role = area.toLowerCase().includes("pageheader")
    ? "pageHeader"
    : area.toLowerCase().includes("pagefooter")
      ? "pageFooter"
      : area.toLowerCase().includes("reportheader")
        ? "reportHeader"
        : area.toLowerCase().includes("reportfooter")
          ? "reportFooter"
          : undefined;
  const children = Array.isArray(ir.document.children) ? ir.document.children : [];
  if (role) {
    const index = children.findIndex((node) => node.role === role);
    if (index >= 0) return `${root}/${index}/children`;
  }
  if (area.toLowerCase().includes("detail") || area.toLowerCase().includes("group")) {
    const index = children.findIndex((node) => node.kind === "repeat");
    if (index >= 0) return `${root}/${index}/children`;
  }
  return root;
}

/** A compact, deterministic Crystal->Rhai translator for the formula shapes
 * the importer leaves Open. Returns undefined when the shape is outside the
 * supported subset (the LLM provider handles the rest). */
export function translateCrystalFormula(source: string): string | undefined {
  const text = source.trim().replace(/;\s*$/, "").trim();

  // If IsNull({field}) Then Time(h, m, s) else formatta_ora({field})
  {
    const match = text.match(
      /^if\s+isnull\(\{([A-Za-z0-9_.]+)\}\)\s+then\s+time\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)\s+else\s+formatta_ora\(\{([A-Za-z0-9_.]+)\}\)$/i
    );
    if (match && match[1] === match[5]) {
      const hh = match[2].padStart(2, "0");
      const mm = match[3].padStart(2, "0");
      const ss = match[4].padStart(2, "0");
      return `if is_nil(field("${match[1]}")) { "${hh}:${mm}:${ss}" } else { format_value(field("${match[1]}"), "HH:mm") }`;
    }
  }

  // if {field} = True then Chr(a) else Chr(b)
  {
    const match = text.match(
      /^if\s+\{([A-Za-z0-9_.]+)\}\s*=\s*(true|false)\s+then\s+chr\(\s*(\d+)\s*\)\s+else\s+chr\(\s*(\d+)\s*\)$/i
    );
    if (match) {
      const truthy = match[2].toLowerCase() === "true";
      return `if field("${match[1]}") == ${truthy ? "true" : "false"} { chr(${match[3]}) } else { chr(${match[4]}) }`;
    }
  }

  // If IsNull({field}) Then "" else {field}
  {
    const match = text.match(
      /^if\s+isnull\(\{([A-Za-z0-9_.]+)\}\)\s+then\s+""\s+else\s+\{([A-Za-z0-9_.]+)\}$/i
    );
    if (match && match[1] === match[2]) {
      return `if is_nil(field("${match[1]}")) { "" } else { field("${match[1]}") }`;
    }
  }

  // orarioMinore([...]) / orarioMaggiore([...]) over formatted time expressions.
  {
    const match = text.match(/^(orariominore|orariomaggiore)\s*\(([\s\S]*)\)$/i);
    if (match) {
      const body = match[2].trim();
      if (!body.startsWith("[") || !body.endsWith("]")) return undefined;
      const items = splitTopLevel(body.slice(1, -1));
      if (!items || items.length === 0) return undefined;
      const translated = items.map(translateTimeExpression);
      if (translated.some((item) => item === undefined)) return undefined;
      const pickMin = match[1].toLowerCase() === "orariominore";
      const list = translated.join(", ");
      return [
        `let __times = [${list}];`,
        `let __best = "";`,
        `for __t in __times {`,
        `  if __t != "" {`,
        `    if __best == "" || __t ${pickMin ? "<" : ">"} __best { __best = __t; }`,
        `  }`,
        `}`,
        `__best`,
      ].join(" ");
    }
  }

  return undefined;
}

function translateTimeExpression(raw: string): string | undefined {
  const text = raw.trim();
  {
    const match = text.match(
      /^formatta_ora\(\s*if\s+isnull\(\{([A-Za-z0-9_.]+)\}\)\s+then\s+""\s+else\s+\{([A-Za-z0-9_.]+)\}\s*\)$/i
    );
    if (match && match[1] === match[2]) {
      return `if is_nil(field("${match[1]}")) { "" } else { format_value(field("${match[1]}"), "HH:mm") }`;
    }
  }
  {
    const match = text.match(/^formatta_ora\(\s*\{([A-Za-z0-9_.]+)\}\s*\)$/i);
    if (match) {
      return `format_value(field("${match[1]}"), "HH:mm")`;
    }
  }
  if (/^""$/.test(text) || /^"[^"]*"$/.test(text)) {
    return text;
  }
  return undefined;
}

function splitTopLevel(text: string): string[] | undefined {
  const parts: string[] = [];
  let depth = 0;
  let inString = false;
  let start = 0;
  for (let index = 0; index < text.length; index += 1) {
    const ch = text[index];
    if (ch === '"') {
      inString = !inString;
      continue;
    }
    if (inString) continue;
    if (ch === "(" || ch === "[") depth += 1;
    else if (ch === ")" || ch === "]") depth -= 1;
    else if (ch === "," && depth === 0) {
      parts.push(text.slice(start, index).trim());
      start = index + 1;
    }
    if (depth < 0) return undefined;
  }
  const tail = text.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

/** Builds the deterministic proposal for one repair request. The orchestration
 * calls this with the live document; exported for tests. */
export function buildHeuristicProposal(
  ir: ProjectIR,
  request: AiRepairRequest
): AiRepairProposal {
  const context = (request.sourceContext ?? {}) as SourceContextShape;
  const formulas = context.formulas ?? [];
  const objects = context.objects ?? [];
  const actions: AiRepairAction[] = [];
  const usedIds = new Set<string>();
  walkNodes(ir, (node) => usedIds.add(node.id));

  for (const entry of request.openLosses) {
    if (entry.catalogId === "loss.formula.text-first-field") {
      const node = findNodeForLoss(ir, entry);
      if (!node || node.kind !== "field" || node.totalId !== undefined) continue;
      const formulaName = entry.payload ?? node.data?.fieldPath ?? "";
      const formula = formulas.find(
        (candidate) =>
          candidate.name === formulaName ||
          candidate.name === `@${formulaName}` ||
          `@${candidate.name}` === formulaName
      );
      if (!formula) continue;
      const script = translateCrystalFormula(formula.text);
      if (!script) continue;
      try {
        compileExpr(script);
      } catch {
        continue;
      }
      actions.push({
        kind: "resolveLoss",
        occurrenceId: entry.occurrenceId,
        patch: { kind: "binding", nodeId: node.id, expr: { lang: "rhai", source: script } },
      });
      continue;
    }

    if (entry.catalogId === "loss.kind.subreport") {
      const needle = `[subreport: ${entry.sourceRef}]`;
      let placeholder: IrNode | undefined;
      walkNodes(ir, (node) => {
        if (!placeholder && node.kind === "text" && (node.text ?? "").includes(needle)) {
          placeholder = node;
        }
      });
      if (!placeholder) continue;
      const pointer = findNodePointer(ir, placeholder.id);
      if (!pointer) continue;
      const notes = `Subreport ${entry.sourceRef} has no body content in the source; the placeholder is kept intentionally (resolved by assisted import).`;
      actions.push({
        kind: "resolveLoss",
        occurrenceId: entry.occurrenceId,
        patch: {
          kind: "edit",
          summary: `Annotate the empty-subreport placeholder for ${entry.sourceRef}`,
          ops: [
            { op: "set", path: `${pointer}/notes`, value: notes },
            { op: "set", path: `${pointer}/label`, value: `Empty subreport placeholder: ${entry.sourceRef}` },
          ],
        },
      });
      continue;
    }

    if (entry.catalogId === "loss.kind.image") {
      const node = findNodeForLoss(ir, entry);
      if (node) {
        const pointer = findNodePointer(ir, node.id);
        if (!pointer) continue;
        const notes = `Picture ${entry.sourceRef} carries a payload the runtime cannot embed (${entry.message ?? "unsupported payload"}); the placement is kept and annotated by assisted import.`;
        actions.push({
          kind: "resolveLoss",
          occurrenceId: entry.occurrenceId,
          patch: {
            kind: "edit",
            summary: `Annotate the unsupported picture placement ${entry.sourceRef}`,
            ops: [{ op: "set", path: `${pointer}/notes`, value: notes }],
          },
        });
        continue;
      }
      // The importer dropped the picture entirely: add a positioned placeholder
      // at the source geometry so the layout keeps the original footprint.
      if (ir.layout !== "positioned") continue;
      const source = objects.find(
        (candidate) => candidate.name === entry.sourceRef && !candidate.subreport
      );
      if (!source?.boundsMm) continue;
      let id = `ai-image-${entry.sourceRef}`.replace(/[^A-Za-z0-9_-]/g, "-");
      while (usedIds.has(id)) id = `${id}-2`;
      usedIds.add(id);
      const parent = sectionPointerForArea(ir, source.area);
      const frame = {
        x: round3(source.boundsMm.x),
        y: round3(source.boundsMm.y),
        width: round3(Math.max(1, source.boundsMm.width)),
        height: round3(Math.max(1, source.boundsMm.height)),
      };
      const placeholder: IrNode = {
        id,
        kind: "text",
        label: `Unsupported picture placeholder: ${entry.sourceRef}`,
        notes: `Picture ${entry.sourceRef} carries a payload the runtime cannot embed (${entry.message ?? "unsupported payload"}); a placeholder keeps the source footprint (resolved by assisted import).`,
        text: `[image: ${entry.sourceRef}]`,
        styleHints: { fontSize: 7, color: "#666666", vAlign: "middle" },
        frame,
      };
      actions.push({
        kind: "resolveLoss",
        occurrenceId: entry.occurrenceId,
        patch: {
          kind: "edit",
          summary: `Add a placeholder at the source frame for ${entry.sourceRef}`,
          ops: [{ op: "add", path: `${parent}/-`, value: placeholder }],
        },
      });
      continue;
    }
  }

  return {
    actions,
    summary:
      actions.length > 0
        ? `Deterministic repairs for ${actions.length} open loss(es)`
        : "No deterministic repair applies",
  };
}

// ---------------------------------------------------------------------------
// OpenAI-compatible provider
// ---------------------------------------------------------------------------

export interface OpenAiProviderOptions {
  baseUrl?: string;
  model?: string;
  apiKey?: string;
  temperature?: number;
  timeoutMs?: number;
  fetchImpl?: typeof fetch;
}

const SYSTEM_PROMPT = `You are the repair agent of rpt-studio's AI-assisted legacy import.
You receive a schemaVersion "2" report document (semantic view, optionally the full definition), its open losses, validation findings, runtime diagnostics, decoded source context and (optionally) a layout-parity result against the original Crystal report.

Return ONLY a JSON object: {"summary": string, "actions": Action[], "done"?: boolean}.

Action shapes:
1. {"kind":"resolveLoss","occurrenceId":string,"patch":Patch}
   Patch kinds (capability patches):
   - {"kind":"binding","nodeId":string,"expr":{"lang":"rhai","source":string}}
   - {"kind":"filter","nodeId":string,"filter":{"lang":"rhai","source":string}}
   - {"kind":"visibility","nodeId":string,"expr":{"lang":"rhai","source":string}}
   - {"kind":"format","fieldPath":string,"format":{"kind":"number|date|boolean","pattern":string}}
   - {"kind":"style","nodeId":string,"styleHints":{...}}
   - {"kind":"chart","nodeId":string,"chart":{...}}
   - {"kind":"crosstab","nodeId":string,"crosstab":{...}}
   - {"kind":"barcode","nodeId":string,"symbology":"code128|code39|ean13|qr"}
   - {"kind":"param","fieldPath":string,"prompt"?:string,"default"?:scalar,"multi"?:boolean}
   - {"kind":"groupKey","nodeId":string,"groupId":string,"keyPath":string,"sortDir"?:"asc"|"desc"}
   - {"kind":"edit","summary":string,"ops":[{"op":"set|add|remove","path":"/json/pointer","value"?:any}]}
     Use edit for losses with no capability patch (e.g. loss.kind.image, loss.kind.subreport): make a real,
     minimal document change that resolves the construct (annotate the node, add a positioned placeholder,
     replace an unsupported element) and list the exact JSON-pointer edits.
2. {"kind":"mergePatch","patch":{...}} - RFC 7386 merge patch over top-level keys layout/meta/document/pageSetup/fields/dataSources/totals.
3. {"kind":"setNodeNotes","nodeId":string,"notes":string}

Rules:
- Never delete a loss row directly; every removal must go through resolveLoss with a real patch.
- Never touch outOfScope losses (they are expected host-owned boundaries).
- Rhai expressions are sandboxed: field("path"), param("name"), format_value(value, pattern), is_nil(x), chr(n), arithmetic/comparison/if/let/for. Scripts must compile.
- Keep positioned frames in millimetres at 3 decimals; keep semantic node ids stable; add "notes" for guidance that should survive round-trips.
- Prefer the smallest edit that removes the loss or fixes the finding. Return {"actions":[]} when nothing safe applies.`;

function extractJsonObject(text: string): unknown {
  const trimmed = text.trim();
  const unfenced = trimmed
    .replace(/^```(?:json)?\s*/i, "")
    .replace(/\s*```$/i, "")
    .trim();
  try {
    return JSON.parse(unfenced) as unknown;
  } catch {
    const start = unfenced.indexOf("{");
    const end = unfenced.lastIndexOf("}");
    if (start >= 0 && end > start) {
      return JSON.parse(unfenced.slice(start, end + 1)) as unknown;
    }
    throw new Error("provider response is not JSON");
  }
}

function parseProposal(value: unknown): AiRepairProposal {
  if (!isPlainObject(value)) {
    throw new Error("provider response must be a JSON object");
  }
  const actions = Array.isArray(value.actions) ? value.actions : [];
  return {
    summary: typeof value.summary === "string" ? value.summary : undefined,
    actions: actions as AiRepairAction[],
    done: value.done === true,
  };
}

export class OpenAiCompatibleProvider implements AiProvider {
  readonly name = "openai-compatible";
  readonly model: string;
  readonly baseUrl: string;
  private readonly apiKey?: string;
  private readonly temperature: number;
  private readonly timeoutMs: number;
  private readonly fetchImpl: typeof fetch;

  constructor(options: OpenAiProviderOptions = {}) {
    this.baseUrl = (
      options.baseUrl ??
      process.env.RPT_STUDIO_AI_BASE_URL ??
      "http://127.0.0.1:8080/v1"
    ).replace(/\/+$/, "");
    this.model = options.model ?? process.env.RPT_STUDIO_AI_MODEL ?? "qwen3.8-27b";
    this.apiKey = options.apiKey ?? process.env.RPT_STUDIO_AI_API_KEY;
    this.temperature = options.temperature ?? 0;
    this.timeoutMs = options.timeoutMs ?? 120_000;
    this.fetchImpl = options.fetchImpl ?? fetch;
  }

  async propose(request: AiRepairRequest, signal?: AbortSignal): Promise<AiRepairProposal> {
    const brief = {
      reportId: request.reportId,
      sourceName: request.sourceName,
      round: request.round,
      maxRounds: request.maxRounds,
      layout: request.layout,
      semanticView: request.semanticView,
      definition: request.definition,
      openLosses: request.openLosses,
      validation: request.validation,
      render: request.render,
      layoutSummary: request.layoutSummary,
      sourceContext: request.sourceContext,
      layoutCheck: request.layoutCheck,
      history: request.history,
    };
    const messages = [
      { role: "system", content: SYSTEM_PROMPT },
      { role: "user", content: JSON.stringify(brief) },
    ];
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), this.timeoutMs);
    const onAbort = () => controller.abort();
    signal?.addEventListener("abort", onAbort, { once: true });
    try {
      const call = async (withResponseFormat: boolean): Promise<Response> => {
        const body: Record<string, unknown> = {
          model: this.model,
          temperature: this.temperature,
          messages,
        };
        if (withResponseFormat) {
          body.response_format = { type: "json_object" };
        }
        return this.fetchImpl(`${this.baseUrl}/chat/completions`, {
          method: "POST",
          headers: {
            "content-type": "application/json",
            ...(this.apiKey ? { authorization: `Bearer ${this.apiKey}` } : {}),
          },
          body: JSON.stringify(body),
          signal: controller.signal,
        });
      };
      let response = await call(true);
      if (!response.ok && (response.status === 400 || response.status === 422)) {
        // Some OpenAI-compatible servers reject response_format: retry once
        // without it (the prompt already asks for a JSON object).
        response = await call(false);
      }
      if (!response.ok) {
        const text = await response.text().catch(() => "");
        throw new Error(
          `provider HTTP ${response.status}${text ? `: ${text.slice(0, 300)}` : ""}`
        );
      }
      const payload = (await response.json()) as {
        choices?: Array<{ message?: { content?: string | Array<{ text?: string }> } }>;
      };
      const content = payload.choices?.[0]?.message?.content;
      const text =
        typeof content === "string"
          ? content
          : Array.isArray(content)
            ? content.map((part) => part.text ?? "").join("")
            : "";
      if (!text.trim()) {
        throw new Error("provider returned an empty response");
      }
      return parseProposal(extractJsonObject(text));
    } finally {
      clearTimeout(timeout);
      signal?.removeEventListener("abort", onAbort);
    }
  }
}

/** Deterministic offline solver: resolves the formula/image/subreport loss
 * families with real IR edits, no network. */
export function createHeuristicProvider(): AiProvider {
  return {
    name: "heuristic",
    async propose(request: AiRepairRequest): Promise<AiRepairProposal> {
      return buildHeuristicProposal(request.document, request);
    },
  };
}

/** A provider wrapper that first applies the deterministic heuristic solver,
 * then delegates remaining rounds to a model provider. */
export class HeuristicThenModelProvider implements AiProvider {
  readonly name: string;
  readonly model?: string;
  readonly baseUrl?: string;
  private readonly modelProvider: AiProvider;
  private heuristicRounds: number;
  private readonly maxHeuristicRounds: number;

  constructor(modelProvider: AiProvider, maxHeuristicRounds = 2) {
    this.modelProvider = modelProvider;
    this.name = `heuristic+${modelProvider.name}`;
    this.model = modelProvider.model;
    this.baseUrl = modelProvider.baseUrl;
    this.maxHeuristicRounds = maxHeuristicRounds;
    this.heuristicRounds = 0;
  }

  async propose(request: AiRepairRequest, signal?: AbortSignal): Promise<AiRepairProposal> {
    if (this.heuristicRounds < this.maxHeuristicRounds) {
      const proposal = buildHeuristicProposal(request.document, request);
      if (proposal.actions.length > 0) {
        this.heuristicRounds += 1;
        return proposal;
      }
    }
    return this.modelProvider.propose(request, signal);
  }
}

/** Builds the default provider from options/env: local Strix / OpenAI
 * compatible endpoint when `RPT_STUDIO_AI_PROVIDER=openai`, heuristic
 * otherwise (or when `provider === "heuristic"`). */
export function providerFromEnv(
  kind?: string,
  options: OpenAiProviderOptions = {}
): AiProvider {
  const selected = (
    kind ??
    process.env.RPT_STUDIO_AI_PROVIDER ??
    "heuristic"
  ).toLowerCase();
  if (selected === "openai" || selected === "openai-compatible" || selected === "llm") {
    return new OpenAiCompatibleProvider(options);
  }
  return createHeuristicProvider();
}

// ---------------------------------------------------------------------------
// Loss / decision helpers used by the CLI and tests
// ---------------------------------------------------------------------------

/** Computes the sha256 of an embedded asset payload (base64) for the ledger. */
export function ledgerFor(ir: ProjectIR): string {
  return lossLedgerMarkdown(ir, sha256OfBase64);
}

export function sha256Hex(text: string): string {
  return createHash("sha256").update(text, "utf8").digest("hex");
}

export { ROOT_NODE_ID, getJsonPointer };
