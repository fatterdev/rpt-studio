// W4 — pure, `vscode`-free mapping/rebind engine.
//
// Rebind an imported report IR whose bindings point at legacy flat data sources
// (for example Crystal command tables `sp_Azienda_Dettagli`,
// `sp_NoloVeicolo_Dettaglio`, ...) to a target neutral model (for example an
// XSD DataSet `DataSetDeckReport` with nested table arrays). The engine is
// deterministic and side-effect free: `planMapping` inspects the IR and the
// target model, `applyMapping` returns a new IR copy.
//
// Design decisions (documented so the host/wizard can rely on them):
//  - Target paths are always canonical: every model segment is spelled with the
//    exact declared case of the target model. Explicit mapping values (tableMap
//    / fieldMap) may be supplied with a different case and are canonicalized;
//    ambiguity during case-insensitive target resolution is refused.
//  - The plan's `tableMap` / `fieldMap` are canonical resolved maps:
//      tableMap: legacyTableKey -> absolute target table model path
//      fieldMap: legacyFieldKey -> absolute target leaf model path
//    Legacy table keys are the source id for a root table and
//    `${sourceId}.${pathBelowRoot}` for a nested legacy array table.
//    Legacy field keys are `${legacyTableKey}.${columnPath}` (so for a flat
//    source the canonical key is `sourceId.Column`, matching `modelPath`).
//  - `MappingRequest.tableMap` keys may use the source id, legacy root name or
//    legacy table model path; `fieldMap` keys may use the canonical field key,
//    the legacy `modelPath` or a legacy binding path. Values may be absolute
//    target model paths (starting at the target root) or relative to the mapped
//    target table (fieldMap) / target root (tableMap).
//  - Auto-match: tables match by normalized name (trim + lowercase + remove
//    separators); fields match within a mapped table by case-insensitive
//    declared name (full column path first, then leaf name; normalized names
//    as a unique fallback). More than one candidate is reported in `ambiguous`
//    and left unmapped — never guessed.
//  - Type compatibility: the legacy field type is the `fields[].type` entry
//    when present, else the legacy model leaf kind (string/mixed -> string).
//    A target `mixed` leaf accepts anything, as does a legacy `mixed` leaf.
//    A mismatch is a warning and, by default, a refusal (an error that blocks
//    `applyMapping`); set `MappingRequest.allowTypeMismatch` to keep it as a
//    warning and apply the mapping anyway.
//  - Binding paths in the rewritten IR are scope-correct for the case-sensitive
//    runtime: outside repeats they are absolute target model paths
//    (`DataSetDeckReport.Table.Column`, D022 first-row semantics); inside a
//    repeat whose legacy table maps to the target table they are alias-relative
//    (`repeatAlias.Column`), because the runtime resolves the loop alias first
//    and an absolute path inside a repeat would read the first row only. The
//    alias itself is preserved from the legacy repeat (only the column and
//    collection segments use declared target case). Definition paths (totals,
//    crosstab/chart/gauge/sparkline/map, groups) use the matching repeat alias
//    when a repeat over that table exists, else the absolute target path.
//    `fields[].modelPath` is always the absolute target leaf path.
//  - Expressions: `field("...")` / `field('...')` string literals in every
//    `IrExpr` are rewritten with the same scope rules; other script text is
//    untouched.
//  - `dataSources`: on apply the target source is updated in place when
//    `targetSourceId` already exists (kind/description/query preserved) or
//    created from `targetSourceKind`/`targetSourceDescription` defaults. Legacy
//    table sources with no remaining unmapped reference are removed; legacy
//    sources still referenced by an unmapped/ambiguous binding are retained so
//    a partial mapping stays coherent. On a complete mapping all legacy table
//    sources are removed and replaced by the target source. `losses` and
//    `decisions` are copied verbatim.
//  - Persistence: `serializeMapping(planOrSaved)` writes
//    `{version:1,targetSourceId,targetModelId?,tableMap,fieldMap}` (canonical
//    absolute values, deterministic key order); `parseMapping` validates it;
//    `applySavedMapping` re-plans and applies it against a target model (given
//    explicitly or read from an already attached target source).
import type {
  IrDataModel,
  IrDataSource,
  IrExpr,
  IrField,
  IrFieldType,
  IrModelKind,
  IrModelNode,
  IrNode,
  ProjectIR,
} from "./ir";

// ── public types ─────────────────────────────────────────────────────────────

export interface MappingRequest {
  ir: ProjectIR;
  targetSourceId: string;
  targetModel: IrDataModel;
  /** Legacy table key/name/path -> target table model path or root-relative name. */
  tableMap?: Record<string, string>;
  /** Legacy field key/modelPath/binding path -> target leaf model path or table-relative column. */
  fieldMap?: Record<string, string>;
  /** Optional id stored in the persisted mapping; defaults to the target root name. */
  targetModelId?: string;
  /** Target source kind when `targetSourceId` is not already a data source. */
  targetSourceKind?: string;
  /** Target source description when `targetSourceId` is not already a data source. */
  targetSourceDescription?: string;
  /** Keep type-mismatched mappings as warnings instead of refusing them. */
  allowTypeMismatch?: boolean;
}

export interface MappingDiagnostic {
  code: string;
  severity: "warning" | "error";
  message: string;
  tableKey?: string;
  fieldKey?: string;
  path?: string;
}

export interface MappedTable {
  legacyTableKey: string;
  sourceId: string;
  rootName: string;
  legacyModelPath: string;
  targetTablePath: string;
  targetTableName: string;
  targetKind: "array" | "object";
  via: "explicit" | "auto";
}

export interface MappedField {
  legacyFieldKey: string;
  legacyTableKey: string;
  sourceId: string;
  legacyColumnPath: string;
  legacyModelPath: string;
  legacyKind: IrModelKind;
  legacyType: IrFieldType | null;
  targetTablePath: string;
  targetColumnPath: string;
  targetModelPath: string;
  targetKind: IrModelKind;
  via: "explicit" | "auto";
  typeCompatible: boolean;
}

export interface UnmappedSource {
  legacyTableKey: string;
  sourceId: string;
  rootName: string;
  legacyModelPath: string;
  reason: "no-match" | "ambiguous" | "invalid-target" | "not-mapped";
  candidates: string[];
}

export interface UnmappedField {
  legacyFieldKey: string;
  legacyTableKey: string;
  sourceId: string;
  legacyColumnPath: string;
  legacyModelPath: string;
  reason:
    | "no-match"
    | "ambiguous"
    | "table-unmapped"
    | "invalid-target"
    | "type-mismatch"
    | "not-mapped";
  candidates: string[];
}

export interface MappingAmbiguity {
  kind: "table" | "field";
  legacyKey: string;
  candidates: string[];
  message: string;
}

export interface LegacyColumnDescriptor {
  columnPath: string;
  modelPath: string;
  kind: IrModelKind;
  fieldType?: IrFieldType;
}

export interface LegacyTableDescriptor {
  tableKey: string;
  sourceId: string;
  rootName: string;
  modelPath: string;
  kind: "array" | "object";
  hasModel: boolean;
  columns: LegacyColumnDescriptor[];
}

export interface LegacyModelDescriptor {
  sourceId: string;
  rootName: string;
  model: IrDataModel;
}

export interface MappingPlan {
  targetSourceId: string;
  targetModelId: string;
  targetModel: IrDataModel;
  /** True when there are no blocking errors (unmapped/ambiguous may still exist). */
  ok: boolean;
  /** True when every legacy table and field is mapped with no ambiguity or error. */
  complete: boolean;
  tables: MappedTable[];
  fields: MappedField[];
  /** Canonical legacy table key -> exact absolute target table model path. */
  tableMap: Record<string, string>;
  /** Canonical legacy field key -> exact absolute target leaf model path. */
  fieldMap: Record<string, string>;
  unmappedSources: UnmappedSource[];
  unmappedFields: UnmappedField[];
  ambiguous: MappingAmbiguity[];
  warnings: MappingDiagnostic[];
  errors: MappingDiagnostic[];
  /** Legacy model/tables embedded so `applyMapping(ir, plan)` is self-contained. */
  legacyModels: LegacyModelDescriptor[];
  legacyTables: LegacyTableDescriptor[];
  targetSourceKind: string;
  targetSourceDescription: string;
  /** Legacy source ids removed / retained on apply (targetSourceId excluded). */
  removedLegacySourceIds: string[];
  retainedLegacySourceIds: string[];
}

export interface SavedMapping {
  version: 1;
  targetSourceId: string;
  targetModelId?: string;
  tableMap: Record<string, string>;
  fieldMap: Record<string, string>;
}

export interface MappingResult {
  ok: boolean;
  complete: boolean;
  plan: MappingPlan;
  /** Present when the plan had no blocking errors and `applyMapping` succeeded. */
  ir?: ProjectIR;
  errors: MappingDiagnostic[];
  warnings: MappingDiagnostic[];
}

export class MappingError extends Error {
  readonly code: string;
  readonly diagnostics: MappingDiagnostic[];

  constructor(code: string, message: string, diagnostics: MappingDiagnostic[] = []) {
    super(message);
    this.name = "MappingError";
    this.code = code;
    this.diagnostics = diagnostics;
  }
}

// ── small shared helpers ─────────────────────────────────────────────────────

export function normalizeMappingName(value: string): string {
  return value.trim().toLowerCase().replace(/[^a-z0-9]/g, "");
}

function lowerTrim(value: string): string {
  return value.trim().toLowerCase();
}

function splitPath(raw: string): string[] {
  const trimmed = raw.trim();
  if (!trimmed) {
    return [];
  }
  return trimmed
    .split(".")
    .map((segment) => segment.trim())
    .filter((segment) => segment.length > 0);
}

function isLeafKind(kind: IrModelKind): boolean {
  return (
    kind === "string" ||
    kind === "number" ||
    kind === "date" ||
    kind === "boolean" ||
    kind === "mixed"
  );
}

function modelFieldTypeOfKind(kind: IrModelKind): IrFieldType {
  switch (kind) {
    case "number":
      return "number";
    case "date":
      return "date";
    case "boolean":
      return "boolean";
    default:
      return "string";
  }
}

function cloneJson<T>(value: T): T {
  return structuredClone(value);
}

function sortedRecord(source: Record<string, string>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const key of Object.keys(source).sort()) {
    out[key] = source[key];
  }
  return out;
}

// ── target model traversal ───────────────────────────────────────────────────

export interface ResolvedTargetPath {
  node: IrModelNode;
  modelPath: string;
}

function targetChildrenFor(current: IrModelNode): IrModelNode[] | undefined {
  if (current.kind === "object") {
    return current.children ?? [];
  }
  if (current.kind === "array") {
    return current.item?.kind === "object" ? current.item.children ?? [] : undefined;
  }
  return undefined;
}

/** Exact, case-sensitive resolution against a target model (the engine rule). */
export function resolveTargetModelPath(
  model: IrDataModel,
  path: string
): ResolvedTargetPath | undefined {
  const segments = path.trim().split(".");
  if (segments.length === 0 || segments[0] !== model.root.name) {
    return undefined;
  }
  let current = model.root;
  const canonical: string[] = [model.root.name];
  for (const segment of segments.slice(1)) {
    if (!segment) {
      return undefined;
    }
    const children = targetChildrenFor(current);
    if (!children) {
      return undefined;
    }
    const child = children.find((entry) => entry.name === segment);
    if (!child) {
      return undefined;
    }
    canonical.push(child.name);
    current = child;
  }
  return { node: current, modelPath: canonical.join(".") };
}

type TargetResolution =
  | { ok: true; node: IrModelNode; modelPath: string }
  | { ok: false; reason: "not-found" | "ambiguous"; candidates: string[] };

function resolveTargetPathLoose(model: IrDataModel, rawPath: string): TargetResolution {
  const segments = splitPath(rawPath);
  if (segments.length === 0) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  const rootName = model.root.name;
  if (segments[0] !== rootName && lowerTrim(segments[0]) !== lowerTrim(rootName)) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  let current = model.root;
  const canonical: string[] = [rootName];
  for (let index = 1; index < segments.length; index += 1) {
    const segment = segments[index];
    const children = targetChildrenFor(current);
    if (!children) {
      return { ok: false, reason: "not-found", candidates: [] };
    }
    let child = children.find((entry) => entry.name === segment);
    if (!child) {
      const ci = children.filter((entry) => lowerTrim(entry.name) === lowerTrim(segment));
      if (ci.length === 0) {
        return { ok: false, reason: "not-found", candidates: [] };
      }
      if (ci.length > 1) {
        return {
          ok: false,
          reason: "ambiguous",
          candidates: ci.map((entry) => [...canonical, entry.name].join(".")),
        };
      }
      child = ci[0];
    }
    canonical.push(child.name);
    current = child;
  }
  return { ok: true, node: current, modelPath: canonical.join(".") };
}

interface TargetColumnInfo {
  columnPath: string;
  modelPath: string;
  name: string;
  kind: IrModelKind;
  node: IrModelNode;
}

interface TargetTableInfo {
  path: string;
  name: string;
  kind: "array" | "object";
  node: IrModelNode;
  columns: TargetColumnInfo[];
}

function collectTargetTables(model: IrDataModel): TargetTableInfo[] {
  const tables: TargetTableInfo[] = [];
  const seen = new Set<string>();

  const collectColumns = (table: TargetTableInfo, objectNode: IrModelNode): void => {
    const walk = (obj: IrModelNode, prefix: string): void => {
      for (const child of obj.children ?? []) {
        const rel = prefix ? `${prefix}.${child.name}` : child.name;
        const childPath = `${table.path}.${rel}`;
        if (isLeafKind(child.kind)) {
          table.columns.push({
            columnPath: rel,
            modelPath: childPath,
            name: child.name,
            kind: child.kind,
            node: child,
          });
        } else if (child.kind === "object") {
          collectNode(child, childPath, "object");
          walk(child, rel);
        } else if (child.kind === "array") {
          collectNode(child, childPath, "array");
        }
      }
    };
    walk(objectNode, "");
  };

  const collectNode = (
    node: IrModelNode,
    path: string,
    kind: "array" | "object" | "rootObject"
  ): void => {
    if (node.kind === "array") {
      if (seen.has(path)) {
        return;
      }
      seen.add(path);
      const table: TargetTableInfo = {
        path,
        name: node.name,
        kind: "array",
        node,
        columns: [],
      };
      tables.push(table);
      if (node.item?.kind === "object") {
        collectColumns(table, node.item);
      }
      return;
    }
    if (node.kind === "object") {
      if (kind === "rootObject") {
        for (const child of node.children ?? []) {
          if (child.kind === "array" || child.kind === "object") {
            collectNode(child, `${path}.${child.name}`, child.kind);
          }
        }
        return;
      }
      if (seen.has(path)) {
        return;
      }
      seen.add(path);
      const table: TargetTableInfo = {
        path,
        name: node.name,
        kind: "object",
        node,
        columns: [],
      };
      tables.push(table);
      collectColumns(table, node);
    }
  };

  const root = model.root;
  if (root.kind === "array") {
    collectNode(root, root.name, "array");
  } else if (root.kind === "object") {
    collectNode(root, root.name, "rootObject");
  }
  return tables;
}

/** Relative leaf column path under a target table, or undefined when the leaf
 * is not a plain column of that table (crosses a nested array, etc.). */
function columnRelativeToTable(
  model: IrDataModel,
  tablePath: string,
  leafPath: string
): string | undefined {
  if (!leafPath.startsWith(`${tablePath}.`)) {
    return undefined;
  }
  const tableResolved = resolveTargetModelPath(model, tablePath);
  if (!tableResolved) {
    return undefined;
  }
  const relSegments = leafPath.slice(tablePath.length + 1).split(".");
  if (relSegments.length === 0 || relSegments.some((segment) => !segment)) {
    return undefined;
  }
  let current = tableResolved.node;
  for (let index = 0; index < relSegments.length; index += 1) {
    const segment = relSegments[index];
    if (current.kind === "array") {
      if (current.item?.kind !== "object") {
        return undefined;
      }
      current = current.item;
    }
    if (current.kind !== "object") {
      return undefined;
    }
    const child = (current.children ?? []).find((entry) => entry.name === segment);
    if (!child) {
      return undefined;
    }
    if (index < relSegments.length - 1 && child.kind === "array") {
      return undefined;
    }
    current = child;
  }
  return isLeafKind(current.kind) ? relSegments.join(".") : undefined;
}

// ── legacy model context ─────────────────────────────────────────────────────

interface LegacyModelInfo {
  sourceId: string;
  rootName: string;
  model: IrDataModel;
}

interface LegacyColumnInternal extends LegacyColumnDescriptor {
  node?: IrModelNode;
}

interface LegacyTableInternal {
  tableKey: string;
  sourceId: string;
  rootName: string;
  modelPath: string;
  kind: "array" | "object";
  hasModel: boolean;
  columns: LegacyColumnInternal[];
  node?: IrModelNode;
}

interface LegacyCtx {
  modelList: LegacyModelInfo[];
  modelsById: Map<string, LegacyModelInfo>;
  tables: LegacyTableInternal[];
  tableByKey: Map<string, LegacyTableInternal>;
  tableBySourceModelPath: Map<string, LegacyTableInternal>;
}

type LegacyResolveResult =
  | {
      kind: "field";
      tableKey: string;
      sourceId: string;
      columnPath: string;
      modelPath: string;
      fieldKey: string;
      nodeKind: IrModelKind;
      known: boolean;
    }
  | {
      kind: "table";
      tableKey: string;
      sourceId: string;
      modelPath: string;
      tableKind: "array" | "object";
    }
  | { kind: "object"; tableKey: string; sourceId: string; modelPath: string }
  | { kind: "target"; path: string }
  | { kind: "nonModel" }
  | {
      kind: "unknown";
      reason: "unknown-source" | "unknown-field" | "ambiguous";
      message: string;
      tableKey?: string;
      sourceId?: string;
      columnPath?: string;
      candidates?: string[];
    };

interface LegacyResolveOptions {
  scopes?: { alias: string; tableKey: string }[];
  globalAliases?: Map<string, string[]>;
  rowTableKey?: string;
  sourceId?: string;
  targetRootName?: string;
  targetSourceId?: string;
}

function addLegacyTable(ctx: LegacyCtx, table: LegacyTableInternal): LegacyTableInternal {
  const existing = ctx.tableByKey.get(table.tableKey);
  if (existing) {
    if (!existing.node && table.node) {
      existing.node = table.node;
    }
    if (table.columns.length > 0) {
      for (const column of table.columns) {
        if (!existing.columns.some((entry) => entry.columnPath === column.columnPath)) {
          existing.columns.push(column);
        }
      }
    }
    if (table.hasModel) {
      existing.hasModel = true;
    }
    ctx.tableBySourceModelPath.set(`${existing.sourceId}\u0000${existing.modelPath}`, existing);
    return existing;
  }
  ctx.tables.push(table);
  ctx.tableByKey.set(table.tableKey, table);
  ctx.tableBySourceModelPath.set(`${table.sourceId}\u0000${table.modelPath}`, table);
  return table;
}

function collectLegacyColumns(
  objectNode: IrModelNode,
  tableModelPath: string,
  prefix: string,
  columns: LegacyColumnInternal[],
  nestedArrays: { node: IrModelNode; modelPath: string }[]
): void {
  for (const child of objectNode.children ?? []) {
    const rel = prefix ? `${prefix}.${child.name}` : child.name;
    const childPath = `${tableModelPath}.${rel}`;
    if (isLeafKind(child.kind)) {
      columns.push({
        columnPath: rel,
        modelPath: childPath,
        kind: child.kind,
        node: child,
      });
    } else if (child.kind === "object") {
      collectLegacyColumns(child, tableModelPath, rel, columns, nestedArrays);
    } else if (child.kind === "array") {
      nestedArrays.push({ node: child, modelPath: childPath });
    }
  }
}

function addArrayLegacyTable(
  ctx: LegacyCtx,
  sourceId: string,
  rootName: string,
  tableKey: string,
  modelPath: string,
  node: IrModelNode
): void {
  const existing = ctx.tableByKey.get(tableKey);
  const table =
    existing ??
    addLegacyTable(ctx, {
      tableKey,
      sourceId,
      rootName,
      modelPath,
      kind: "array",
      hasModel: true,
      columns: [],
      node,
    });
  table.node = node;
  table.hasModel = true;
  if (node.item?.kind === "object") {
    const nested: { node: IrModelNode; modelPath: string }[] = [];
    const columns: LegacyColumnInternal[] = [];
    collectLegacyColumns(node.item, modelPath, "", columns, nested);
    for (const column of columns) {
      if (!table.columns.some((entry) => entry.columnPath === column.columnPath)) {
        table.columns.push(column);
      }
    }
    for (const child of nested) {
      const suffix = child.modelPath.startsWith(`${rootName}.`)
        ? child.modelPath.slice(rootName.length + 1)
        : child.modelPath;
      addArrayLegacyTable(
        ctx,
        sourceId,
        rootName,
        `${sourceId}.${suffix}`,
        child.modelPath,
        child.node
      );
    }
  }
}

function extractLegacyFromModel(
  ctx: LegacyCtx,
  sourceId: string,
  rootName: string,
  model: IrDataModel
): void {
  const root = model.root;
  if (root.kind === "array") {
    addArrayLegacyTable(ctx, sourceId, rootName, sourceId, root.name, root);
    return;
  }
  if (root.kind === "object") {
    const columns: LegacyColumnInternal[] = [];
    const nested: { node: IrModelNode; modelPath: string }[] = [];
    collectLegacyColumns(root, root.name, "", columns, nested);
    if (columns.length > 0 || nested.length === 0) {
      addLegacyTable(ctx, {
        tableKey: sourceId,
        sourceId,
        rootName,
        modelPath: root.name,
        kind: "object",
        hasModel: true,
        columns,
        node: root,
      });
    }
    for (const child of nested) {
      const suffix = child.modelPath.startsWith(`${rootName}.`)
        ? child.modelPath.slice(rootName.length + 1)
        : child.modelPath;
      addArrayLegacyTable(
        ctx,
        sourceId,
        rootName,
        `${sourceId}.${suffix}`,
        child.modelPath,
        child.node
      );
    }
    return;
  }
  // Root scalar: a single-column table.
  addLegacyTable(ctx, {
    tableKey: sourceId,
    sourceId,
    rootName,
    modelPath: root.name,
    kind: "object",
    hasModel: true,
    columns: [
      {
        columnPath: root.name,
        modelPath: root.name,
        kind: root.kind,
        node: root,
      },
    ],
    node: root,
  });
}

function buildLegacyCtx(
  ir: ProjectIR,
  targetSourceId: string,
  targetModel: IrDataModel
): LegacyCtx {
  const ctx: LegacyCtx = {
    modelList: [],
    modelsById: new Map(),
    tables: [],
    tableByKey: new Map(),
    tableBySourceModelPath: new Map(),
  };
  for (const source of ir.dataSources ?? []) {
    if (source.id === targetSourceId) {
      continue;
    }
    if (source.model) {
      const info: LegacyModelInfo = {
        sourceId: source.id,
        rootName: source.model.root.name,
        model: source.model,
      };
      ctx.modelList.push(info);
      ctx.modelsById.set(source.id, info);
      extractLegacyFromModel(ctx, source.id, source.model.root.name, source.model);
    } else {
      addLegacyTable(ctx, {
        tableKey: source.id,
        sourceId: source.id,
        rootName: source.id,
        modelPath: source.id,
        kind: "object",
        hasModel: false,
        columns: [],
      });
    }
  }
  // Roots referenced only by fields[].modelPath (no matching data source).
  for (const field of ir.fields ?? []) {
    if (!field.sourceId && !field.modelPath) {
      continue;
    }
    const rootHead = field.modelPath ? splitPath(field.modelPath)[0] : undefined;
    const sourceId = field.sourceId ?? rootHead;
    if (!sourceId) {
      continue;
    }
    const existing = ctx.modelsById.get(sourceId);
    if (existing) {
      if (rootHead && lowerTrim(rootHead) === lowerTrim(existing.rootName)) {
        continue;
      }
    }
    if (ctx.tableByKey.has(sourceId)) {
      continue;
    }
    if (rootHead) {
      const matchesSource = ctx.modelList.some(
        (entry) =>
          lowerTrim(entry.rootName) === lowerTrim(rootHead) ||
          lowerTrim(entry.sourceId) === lowerTrim(sourceId)
      );
      if (matchesSource) {
        continue;
      }
    }
    const rootName = rootHead ?? sourceId;
    addLegacyTable(ctx, {
      tableKey: sourceId,
      sourceId,
      rootName,
      modelPath: rootName,
      kind: "array",
      hasModel: false,
      columns: [],
    });
  }
  void targetModel;
  return ctx;
}

function fieldResultFromColumn(
  table: LegacyTableInternal,
  column: LegacyColumnInternal
): LegacyResolveResult {
  return {
    kind: "field",
    tableKey: table.tableKey,
    sourceId: table.sourceId,
    columnPath: column.columnPath,
    modelPath: column.modelPath,
    fieldKey: `${table.tableKey}.${column.columnPath}`,
    nodeKind: column.kind,
    known: true,
  };
}

function resolveFromTable(
  ctx: LegacyCtx,
  table: LegacyTableInternal,
  relSegments: string[]
): LegacyResolveResult {
  const segs = relSegments.filter((segment) => segment.length > 0);
  if (segs.length === 0) {
    return {
      kind: "table",
      tableKey: table.tableKey,
      sourceId: table.sourceId,
      modelPath: table.modelPath,
      tableKind: table.kind,
    };
  }
  if (!table.hasModel || !table.node) {
    const joined = segs.join(".");
    const exact = table.columns.find((column) => column.columnPath === joined);
    if (exact) {
      return fieldResultFromColumn(table, exact);
    }
    const ci = table.columns.filter(
      (column) => lowerTrim(column.columnPath) === lowerTrim(joined)
    );
    if (ci.length === 1) {
      return fieldResultFromColumn(table, ci[0]);
    }
    if (ci.length > 1) {
      return {
        kind: "unknown",
        reason: "ambiguous",
        tableKey: table.tableKey,
        sourceId: table.sourceId,
        columnPath: joined,
        candidates: ci.map((column) => column.modelPath),
        message: `legacy field "${joined}" is ambiguous in ${table.sourceId}`,
      };
    }
    if (segs.length === 1) {
      const leafMatches = table.columns.filter(
        (column) =>
          lowerTrim(column.columnPath.split(".").pop() ?? "") === lowerTrim(segs[0])
      );
      if (leafMatches.length === 1) {
        return fieldResultFromColumn(table, leafMatches[0]);
      }
      if (leafMatches.length > 1) {
        return {
          kind: "unknown",
          reason: "ambiguous",
          tableKey: table.tableKey,
          sourceId: table.sourceId,
          columnPath: joined,
          candidates: leafMatches.map((column) => column.modelPath),
          message: `legacy field "${joined}" is ambiguous in ${table.sourceId}`,
        };
      }
    }
    return {
      kind: "unknown",
      reason: "unknown-field",
      tableKey: table.tableKey,
      sourceId: table.sourceId,
      columnPath: joined,
      message: `legacy field "${joined}" does not exist in ${table.sourceId}`,
    };
  }

  let current: IrModelNode = table.node;
  let currentTable = table;
  let canonicalPath = table.modelPath;
  let columnSegs: string[] = [];
  let index = 0;

  const unknownField = (detail: string): LegacyResolveResult => ({
    kind: "unknown",
    reason: "unknown-field",
    tableKey: currentTable.tableKey,
    sourceId: currentTable.sourceId,
    columnPath: segs.slice(index).join("."),
    message: `legacy path "${table.modelPath}.${segs.join(".")}": ${detail}`,
  });

  while (index < segs.length) {
    const seg = segs[index];
    if (current.kind === "array") {
      if (/^\d+$/.test(seg)) {
        if (!current.item) {
          return unknownField("array has no item");
        }
        current = current.item;
        index += 1;
        continue;
      }
      if (current.item?.kind === "object") {
        current = current.item;
        continue;
      }
      return unknownField("array item is not an object");
    }
    if (current.kind !== "object") {
      return unknownField("segment has no children");
    }
    const children = current.children ?? [];
    let child = children.find((entry) => entry.name === seg);
    if (!child) {
      const ci = children.filter((entry) => lowerTrim(entry.name) === lowerTrim(seg));
      if (ci.length === 0) {
        return unknownField(`segment "${seg}" not found`);
      }
      if (ci.length > 1) {
        return {
          kind: "unknown",
          reason: "ambiguous",
          tableKey: currentTable.tableKey,
          sourceId: currentTable.sourceId,
          columnPath: segs.slice(index).join("."),
          candidates: ci.map((entry) => `${canonicalPath}.${entry.name}`),
          message: `legacy segment "${seg}" is ambiguous`,
        };
      }
      child = ci[0];
    }
    canonicalPath = `${canonicalPath}.${child.name}`;
    if (child.kind === "array") {
      const nested = ctx.tableBySourceModelPath.get(
        `${currentTable.sourceId}\u0000${canonicalPath}`
      );
      if (nested) {
        currentTable = nested;
        columnSegs = [];
      } else {
        const suffix = canonicalPath.startsWith(`${currentTable.rootName}.`)
          ? canonicalPath.slice(currentTable.rootName.length + 1)
          : canonicalPath;
        const key = `${currentTable.sourceId}.${suffix}`;
        currentTable = addLegacyTable(ctx, {
          tableKey: key,
          sourceId: currentTable.sourceId,
          rootName: currentTable.rootName,
          modelPath: canonicalPath,
          kind: "array",
          hasModel: true,
          columns: [],
          node: child,
        });
        columnSegs = [];
      }
      current = child;
      index += 1;
      continue;
    }
    if (child.kind === "object") {
      columnSegs.push(child.name);
      current = child;
      index += 1;
      continue;
    }
    // leaf
    columnSegs.push(child.name);
    current = child;
    index += 1;
    if (index < segs.length) {
      return unknownField("leaf has no further segments");
    }
    break;
  }

  if (isLeafKind(current.kind)) {
    const columnPath = columnSegs.join(".");
    return {
      kind: "field",
      tableKey: currentTable.tableKey,
      sourceId: currentTable.sourceId,
      columnPath,
      modelPath: canonicalPath,
      fieldKey: `${currentTable.tableKey}.${columnPath}`,
      nodeKind: current.kind,
      known: currentTable.columns.some((entry) => entry.columnPath === columnPath),
    };
  }
  if (current.kind === "array") {
    return {
      kind: "table",
      tableKey: currentTable.tableKey,
      sourceId: currentTable.sourceId,
      modelPath: canonicalPath,
      tableKind: "array",
    };
  }
  if (current.kind === "object") {
    return {
      kind: "object",
      tableKey: currentTable.tableKey,
      sourceId: currentTable.sourceId,
      modelPath: canonicalPath,
    };
  }
  return unknownField("unsupported legacy node kind");
}

function resolveInSource(
  ctx: LegacyCtx,
  source: LegacyModelInfo,
  segs: string[]
): LegacyResolveResult {
  if (segs.length === 0) {
    return {
      kind: "unknown",
      reason: "unknown-field",
      sourceId: source.sourceId,
      message: "empty legacy path",
    };
  }
  const rootName = source.rootName;
  let effective: string[];
  if (segs[0] === rootName || lowerTrim(segs[0]) === lowerTrim(rootName)) {
    effective = segs;
  } else if (
    segs[0] === source.sourceId ||
    lowerTrim(segs[0]) === lowerTrim(source.sourceId)
  ) {
    effective = [rootName, ...segs.slice(1)];
  } else {
    effective = [rootName, ...segs];
  }
  const tables = ctx.tables.filter(
    (table) => table.sourceId === source.sourceId && table.hasModel
  );
  let best: LegacyTableInternal | undefined;
  let bestLen = 0;
  for (const table of tables) {
    const tableSegs = splitPath(table.modelPath);
    if (tableSegs.length > effective.length) {
      continue;
    }
    let matches = true;
    for (let index = 0; index < tableSegs.length; index += 1) {
      if (lowerTrim(tableSegs[index]) !== lowerTrim(effective[index])) {
        matches = false;
        break;
      }
    }
    if (matches && tableSegs.length > bestLen) {
      best = table;
      bestLen = tableSegs.length;
    }
  }
  if (!best) {
    return {
      kind: "unknown",
      reason: "unknown-source",
      sourceId: source.sourceId,
      message: `legacy path "${segs.join(".")}" does not match a table of ${source.sourceId}`,
    };
  }
  return resolveFromTable(ctx, best, effective.slice(bestLen));
}

function resolveLegacyPath(
  ctx: LegacyCtx,
  rawPath: string,
  options: LegacyResolveOptions = {}
): LegacyResolveResult {
  const trimmed = rawPath.trim();
  if (!trimmed) {
    return { kind: "nonModel" };
  }
  const segs = splitPath(trimmed);
  if (segs.length === 0) {
    return { kind: "nonModel" };
  }
  const head = segs[0];

  if (options.targetRootName && head === options.targetRootName) {
    return { kind: "target", path: trimmed };
  }
  if (options.targetSourceId && head === options.targetSourceId) {
    return { kind: "target", path: trimmed };
  }

  // Enclosing repeat aliases (innermost first, exact then unique case-insensitive).
  if (options.scopes && options.scopes.length > 0) {
    for (let index = options.scopes.length - 1; index >= 0; index -= 1) {
      const scope = options.scopes[index];
      if (scope.alias && scope.alias === head) {
        const table = ctx.tableByKey.get(scope.tableKey);
        if (table) {
          return resolveFromTable(ctx, table, segs.slice(1));
        }
      }
    }
    const ciScopes = options.scopes.filter(
      (scope) => scope.alias && lowerTrim(scope.alias) === lowerTrim(head)
    );
    const uniqueTables = [...new Set(ciScopes.map((scope) => scope.tableKey))];
    if (uniqueTables.length === 1) {
      const table = ctx.tableByKey.get(uniqueTables[0]);
      if (table) {
        return resolveFromTable(ctx, table, segs.slice(1));
      }
    }
    if (uniqueTables.length > 1) {
      return {
        kind: "unknown",
        reason: "ambiguous",
        candidates: uniqueTables,
        message: `scope alias "${head}" is ambiguous`,
      };
    }
  }

  // Explicit source id hint (fields[] entries with sourceId/modelPath).
  if (options.sourceId) {
    const source = ctx.modelsById.get(options.sourceId);
    if (source) {
      const result = resolveInSource(ctx, source, segs);
      if (result.kind !== "unknown" || result.reason === "ambiguous") {
        return result;
      }
    } else {
      const table =
        ctx.tableByKey.get(options.sourceId) ??
        ctx.tables.find((entry) => entry.sourceId === options.sourceId);
      if (table) {
        const rest =
          head === table.tableKey ||
          head === table.sourceId ||
          lowerTrim(head) === lowerTrim(table.rootName) ||
          lowerTrim(head) === lowerTrim(table.sourceId)
            ? segs.slice(1)
            : segs;
        return resolveFromTable(ctx, table, rest);
      }
    }
  }

  // Global repeat aliases (sibling/page-header bindings).
  if (options.globalAliases) {
    const exact = options.globalAliases.get(head);
    if (exact && exact.length > 0) {
      const unique = [...new Set(exact)];
      if (unique.length > 1) {
        return {
          kind: "unknown",
          reason: "ambiguous",
          candidates: unique,
          message: `repeat alias "${head}" maps to multiple legacy tables`,
        };
      }
      const table = ctx.tableByKey.get(unique[0]);
      if (table) {
        return resolveFromTable(ctx, table, segs.slice(1));
      }
    } else {
      const ciKeys: string[] = [];
      for (const [alias, keys] of options.globalAliases) {
        if (lowerTrim(alias) === lowerTrim(head)) {
          ciKeys.push(...keys);
        }
      }
      const unique = [...new Set(ciKeys)];
      if (unique.length === 1) {
        const table = ctx.tableByKey.get(unique[0]);
        if (table) {
          return resolveFromTable(ctx, table, segs.slice(1));
        }
      }
      if (unique.length > 1) {
        return {
          kind: "unknown",
          reason: "ambiguous",
          candidates: unique,
          message: `repeat alias "${head}" is ambiguous`,
        };
      }
    }
  }

  // Direct legacy source root / source id match (exact, then unique CI).
  const directSources = ctx.modelList.filter(
    (source) => source.sourceId === head || source.rootName === head
  );
  const uniqueDirectSources = [
    ...new Map(directSources.map((source) => [source.sourceId, source])).values(),
  ];
  if (uniqueDirectSources.length === 1) {
    return resolveInSource(ctx, uniqueDirectSources[0], segs);
  }
  if (uniqueDirectSources.length > 1) {
    return {
      kind: "unknown",
      reason: "ambiguous",
      candidates: uniqueDirectSources.map((source) => source.sourceId),
      message: `legacy source root "${head}" is ambiguous`,
    };
  }
  const ciSources = ctx.modelList.filter(
    (source) =>
      lowerTrim(source.sourceId) === lowerTrim(head) ||
      lowerTrim(source.rootName) === lowerTrim(head)
  );
  const uniqueCiSources = [
    ...new Map(ciSources.map((source) => [source.sourceId, source])).values(),
  ];
  if (uniqueCiSources.length === 1) {
    return resolveInSource(ctx, uniqueCiSources[0], segs);
  }
  if (uniqueCiSources.length > 1) {
    return {
      kind: "unknown",
      reason: "ambiguous",
      candidates: uniqueCiSources.map((source) => source.sourceId),
      message: `legacy source root "${head}" is ambiguous`,
    };
  }

  // Model-less / pseudo legacy tables by key, source id or root name.
  const pseudoExact = ctx.tables.filter(
    (table) =>
      !table.hasModel &&
      (table.tableKey === head ||
        table.sourceId === head ||
        table.rootName === head)
  );
  const uniquePseudoExact = [
    ...new Map(pseudoExact.map((table) => [table.tableKey, table])).values(),
  ];
  if (uniquePseudoExact.length === 1) {
    const table = uniquePseudoExact[0];
    const rest =
      head === table.tableKey ||
      head === table.sourceId ||
      lowerTrim(head) === lowerTrim(table.rootName)
        ? segs.slice(1)
        : segs;
    return resolveFromTable(ctx, table, rest);
  }
  if (uniquePseudoExact.length > 1) {
    return {
      kind: "unknown",
      reason: "ambiguous",
      candidates: uniquePseudoExact.map((table) => table.tableKey),
      message: `legacy table "${head}" is ambiguous`,
    };
  }
  const pseudoCi = ctx.tables.filter(
    (table) =>
      !table.hasModel &&
      (lowerTrim(table.tableKey) === lowerTrim(head) ||
        lowerTrim(table.sourceId) === lowerTrim(head) ||
        lowerTrim(table.rootName) === lowerTrim(head))
  );
  const uniquePseudoCi = [
    ...new Map(pseudoCi.map((table) => [table.tableKey, table])).values(),
  ];
  if (uniquePseudoCi.length === 1) {
    const table = uniquePseudoCi[0];
    const rest =
      lowerTrim(head) === lowerTrim(table.tableKey) ||
      lowerTrim(head) === lowerTrim(table.sourceId) ||
      lowerTrim(head) === lowerTrim(table.rootName)
        ? segs.slice(1)
        : segs;
    return resolveFromTable(ctx, table, rest);
  }
  if (uniquePseudoCi.length > 1) {
    return {
      kind: "unknown",
      reason: "ambiguous",
      candidates: uniquePseudoCi.map((table) => table.tableKey),
      message: `legacy table "${head}" is ambiguous`,
    };
  }

  // Row-relative fallback (bare column paths inside a repeat / row def).
  if (options.rowTableKey) {
    const table = ctx.tableByKey.get(options.rowTableKey);
    if (table) {
      const result = resolveFromTable(ctx, table, segs);
      if (result.kind !== "unknown" || result.reason === "ambiguous") {
        return result;
      }
    }
  }

  if (trimmed.startsWith("?") || trimmed.startsWith("@")) {
    return { kind: "nonModel" };
  }
  return {
    kind: "unknown",
    reason: "unknown-source",
    message: `path "${trimmed}" does not resolve to a legacy source`,
  };
}

// ── expression field() rewriting / scanning ───────────────────────────────────

const EXPR_FIELD_RE = /\bfield\(\s*(?:"([^"]*)"|'([^']*)')\s*\)/g;

function exprFieldPaths(source: string): string[] {
  const out: string[] = [];
  for (const match of source.matchAll(EXPR_FIELD_RE)) {
    out.push(match[1] !== undefined ? match[1] : match[2] ?? "");
  }
  return out;
}

function rewriteExprFieldPaths(
  source: string,
  rewrite: (path: string) => string | undefined
): string {
  return source.replace(EXPR_FIELD_RE, (match, doubleQuoted?: string, singleQuoted?: string) => {
    const path = doubleQuoted !== undefined ? doubleQuoted : singleQuoted ?? "";
    const next = rewrite(path);
    if (next === undefined || next === path) {
      return match;
    }
    const quote = doubleQuoted !== undefined ? '"' : "'";
    return `field(${quote}${next}${quote})`;
  });
}

// ── repeat collection / reference collection ────────────────────────────────

interface RepeatInfo {
  nodeId: string;
  alias: string;
  legacyTableKey?: string;
}

interface WalkContext {
  targetRootName: string;
  targetSourceId: string;
  ctx: LegacyCtx;
  globalAliases: Map<string, string[]>;
}

function collectRepeatInfos(
  ir: ProjectIR,
  ctx: LegacyCtx,
  targetRootName: string,
  targetSourceId: string
): { repeats: RepeatInfo[]; globalAliases: Map<string, string[]> } {
  const repeats: RepeatInfo[] = [];
  const globalAliases = new Map<string, string[]>();
  const addAlias = (alias: string, tableKey: string): void => {
    if (!alias) {
      return;
    }
    const existing = globalAliases.get(alias) ?? [];
    if (!existing.includes(tableKey)) {
      existing.push(tableKey);
      globalAliases.set(alias, existing);
    }
  };
  const walk = (node: IrNode, scopes: { alias: string; tableKey: string }[]): void => {
    let childScopes = scopes;
    if (node.repeat) {
      const resolved = resolveLegacyPath(ctx, node.repeat.collectionPath, {
        scopes,
        targetRootName,
        targetSourceId,
      });
      const tableKey = resolved.kind === "table" ? resolved.tableKey : undefined;
      const info: RepeatInfo = {
        nodeId: node.id,
        alias: node.repeat.alias,
        legacyTableKey: tableKey,
      };
      repeats.push(info);
      if (node.repeat.alias && tableKey) {
        childScopes = [...scopes, { alias: node.repeat.alias, tableKey }];
        addAlias(node.repeat.alias, tableKey);
      }
    }
    for (const child of node.children ?? []) {
      walk(child, childScopes);
    }
    if (node.table) {
      for (const row of node.table.rows) {
        for (const cell of row.cells) {
          for (const child of cell.children) {
            walk(child, childScopes);
          }
        }
      }
    }
    for (const group of node.repeat?.groups ?? []) {
      for (const band of [group.header, group.footer]) {
        if (band) {
          walk(band, childScopes);
        }
      }
    }
  };
  walk(ir.document, []);
  return { repeats, globalAliases };
}

interface CollectedRef {
  rawPath: string;
  result: LegacyResolveResult;
  context: string;
  sourceHint?: string;
}

interface CollectedRefs {
  fieldRefs: CollectedRef[];
  tableRefs: CollectedRef[];
  fieldTypes: Map<string, IrFieldType>;
  unknownPaths: { path: string; message: string; sourceId?: string }[];
  primaryRowTableKey?: string;
}

function addDiscoveredColumn(
  ctx: LegacyCtx,
  result: Extract<LegacyResolveResult, { kind: "field" }>,
  fieldType?: IrFieldType
): void {
  const table = ctx.tableByKey.get(result.tableKey);
  if (!table) {
    return;
  }
  let column = table.columns.find((entry) => entry.columnPath === result.columnPath);
  if (!column) {
    column = {
      columnPath: result.columnPath,
      modelPath: result.modelPath,
      kind: result.nodeKind,
    };
    table.columns.push(column);
  }
  if (fieldType && column.fieldType === undefined) {
    column.fieldType = fieldType;
  }
}

function collectIrReferences(
  ir: ProjectIR,
  walk: WalkContext,
  repeatInfos: RepeatInfo[]
): CollectedRefs {
  const fieldRefs: CollectedRef[] = [];
  const tableRefs: CollectedRef[] = [];
  const fieldTypes = new Map<string, IrFieldType>();
  const unknownPaths: { path: string; message: string; sourceId?: string }[] = [];

  const recordField = (
    rawPath: string,
    options: LegacyResolveOptions,
    context: string,
    sourceHint?: string
  ): LegacyResolveResult => {
    const result = resolveLegacyPath(walk.ctx, rawPath, {
      globalAliases: walk.globalAliases,
      targetRootName: walk.targetRootName,
      targetSourceId: walk.targetSourceId,
      ...options,
    });
    fieldRefs.push({ rawPath, result, context, sourceHint });
    if (result.kind === "field") {
      addDiscoveredColumn(walk.ctx, result);
    } else if (result.kind === "unknown") {
      unknownPaths.push({
        path: rawPath,
        message: result.message,
        sourceId: result.sourceId ?? sourceHint,
      });
    }
    return result;
  };

  const recordTable = (
    rawPath: string,
    options: LegacyResolveOptions,
    context: string
  ): LegacyResolveResult => {
    const result = resolveLegacyPath(walk.ctx, rawPath, {
      globalAliases: walk.globalAliases,
      targetRootName: walk.targetRootName,
      targetSourceId: walk.targetSourceId,
      ...options,
    });
    tableRefs.push({ rawPath, result, context });
    if (result.kind === "unknown") {
      unknownPaths.push({ path: rawPath, message: result.message, sourceId: result.sourceId });
    }
    return result;
  };

  const recordExpr = (
    expr: IrExpr | null | undefined,
    options: LegacyResolveOptions,
    context: string
  ): void => {
    if (!expr) {
      return;
    }
    for (const path of exprFieldPaths(expr.source)) {
      recordField(path, options, context);
    }
  };

  const primaryRowTableKey = repeatInfos.find((entry) => entry.legacyTableKey)
    ?.legacyTableKey;

  const walkNode = (
    node: IrNode,
    scopes: { alias: string; tableKey: string }[]
  ): void => {
    const rowTableKey = scopes.length > 0 ? scopes[scopes.length - 1].tableKey : undefined;
    if (node.data?.fieldPath) {
      recordField(node.data.fieldPath, { scopes, rowTableKey }, "node.fieldPath");
    }
    recordExpr(node.data?.expr, { scopes, rowTableKey }, "node.expr");
    if (node.condition?.fieldPath) {
      recordField(node.condition.fieldPath, { scopes, rowTableKey }, "condition.fieldPath");
    }
    if (node.runs) {
      for (const run of node.runs) {
        if (run.fieldPath) {
          recordField(run.fieldPath, { scopes, rowTableKey }, "run.fieldPath");
        }
        recordExpr(run.expr, { scopes, rowTableKey }, "run.expr");
      }
    }
    if (node.image?.path) {
      recordField(node.image.path, { scopes, rowTableKey }, "image.path");
    }
    if (node.hideWhen) {
      recordExpr(node.hideWhen, { scopes, rowTableKey }, "hideWhen");
    }
    for (const rule of node.styleWhen ?? []) {
      recordExpr(rule.condition, { scopes, rowTableKey }, "styleWhen");
    }
    if (node.crosstab) {
      const def = node.crosstab;
      const rowTableKey = primaryRowTableKey;
      for (const path of [def.rowKeyPath, def.colKeyPath, def.measurePath]) {
        if (path) {
          recordField(path, { rowTableKey }, "crosstab");
        }
      }
      for (const level of [...(def.rowKeys ?? []), ...(def.colKeys ?? [])]) {
        recordField(level, { rowTableKey }, "crosstab");
      }
    }
    if (node.chart && !node.chart.empty) {
      const def = node.chart;
      recordField(def.categoryPath, { rowTableKey: primaryRowTableKey }, "chart");
      for (const series of def.series) {
        recordField(series.path, { rowTableKey: primaryRowTableKey }, "chart");
      }
    }
    if (node.gauge) {
      recordField(node.gauge.valuePath, { scopes, rowTableKey }, "gauge");
    }
    if (node.sparkline) {
      recordField(node.sparkline.categoryPath, { rowTableKey: primaryRowTableKey }, "sparkline");
      recordField(node.sparkline.valuePath, { rowTableKey: primaryRowTableKey }, "sparkline");
    }
    if (node.map) {
      recordTable(
        node.map.regionsPath,
        { scopes, rowTableKey },
        "map.regionsPath"
      );
      recordField(node.map.namePath, { rowTableKey: primaryRowTableKey }, "map");
      recordField(node.map.valuePath, { rowTableKey: primaryRowTableKey }, "map");
      recordField(node.map.geometryPath, { rowTableKey: primaryRowTableKey }, "map");
    }

    let childScopes = scopes;
    if (node.repeat) {
      const resolved = resolveLegacyPath(walk.ctx, node.repeat.collectionPath, {
        scopes,
        globalAliases: walk.globalAliases,
        targetRootName: walk.targetRootName,
        targetSourceId: walk.targetSourceId,
      });
      tableRefs.push({
        rawPath: node.repeat.collectionPath,
        result: resolved,
        context: "repeat.collectionPath",
      });
      if (resolved.kind === "unknown") {
        unknownPaths.push({
          path: node.repeat.collectionPath,
          message: resolved.message,
          sourceId: resolved.sourceId,
        });
      }
      recordExpr(node.repeat.filter, { scopes, rowTableKey }, "repeat.filter");
      const tableKey = resolved.kind === "table" ? resolved.tableKey : undefined;
      if (node.repeat.alias && tableKey) {
        childScopes = [...scopes, { alias: node.repeat.alias, tableKey }];
      }
      for (const group of node.repeat.groups ?? []) {
        recordField(
          group.keyPath,
          { scopes: childScopes, rowTableKey: tableKey },
          "group.keyPath"
        );
        for (const band of [group.header, group.footer]) {
          if (band) {
            walkNode(band, childScopes);
          }
        }
      }
    }
    for (const child of node.children ?? []) {
      walkNode(child, childScopes);
    }
    if (node.table) {
      for (const row of node.table.rows) {
        for (const cell of row.cells) {
          for (const child of cell.children) {
            walkNode(child, childScopes);
          }
        }
      }
    }
  };
  walkNode(ir.document, []);

  for (const total of ir.totals ?? []) {
    if (total.fieldPath) {
      recordField(
        total.fieldPath,
        { rowTableKey: primaryRowTableKey },
        "total.fieldPath"
      );
    }
    if (total.resetOn) {
      recordField(
        total.resetOn,
        { rowTableKey: primaryRowTableKey },
        "total.resetOn"
      );
    }
  }
  for (const variable of ir.variables ?? []) {
    recordExpr(variable.expr, { rowTableKey: primaryRowTableKey }, "variable.expr");
    if (variable.resetOn) {
      recordField(
        variable.resetOn,
        { rowTableKey: primaryRowTableKey },
        "variable.resetOn"
      );
    }
  }

  // fields[] entries: canonical legacy type source and any discovered columns.
  for (const field of ir.fields ?? []) {
    if (!field.sourceId && !field.modelPath) {
      continue;
    }
    let result: LegacyResolveResult;
    if (field.sourceId && field.modelPath) {
      result = resolveLegacyPath(walk.ctx, field.modelPath, {
        sourceId: field.sourceId,
        globalAliases: walk.globalAliases,
        targetRootName: walk.targetRootName,
        targetSourceId: walk.targetSourceId,
      });
      if (result.kind === "unknown") {
        const fallback = resolveLegacyPath(walk.ctx, field.modelPath, {
          globalAliases: walk.globalAliases,
          targetRootName: walk.targetRootName,
          targetSourceId: walk.targetSourceId,
        });
        if (fallback.kind !== "unknown") {
          result = fallback;
        }
      }
    } else if (field.modelPath) {
      result = resolveLegacyPath(walk.ctx, field.modelPath, {
        globalAliases: walk.globalAliases,
        targetRootName: walk.targetRootName,
        targetSourceId: walk.targetSourceId,
      });
    } else {
      result = resolveLegacyPath(walk.ctx, field.path, {
        sourceId: field.sourceId,
        globalAliases: walk.globalAliases,
        targetRootName: walk.targetRootName,
        targetSourceId: walk.targetSourceId,
      });
      if (result.kind === "unknown" && field.sourceId) {
        const table =
          walk.ctx.tableByKey.get(field.sourceId) ??
          walk.ctx.tables.find((entry) => entry.sourceId === field.sourceId);
        if (table) {
          const segs = splitPath(field.path);
          const head = segs[0];
          const rest =
            head === table.tableKey ||
            head === table.sourceId ||
            lowerTrim(head) === lowerTrim(table.rootName)
              ? segs.slice(1)
              : segs;
          const fallback = resolveFromTable(walk.ctx, table, rest);
          if (fallback.kind !== "unknown") {
            result = fallback;
          }
        }
      }
    }
    fieldRefs.push({
      rawPath: field.modelPath ?? field.path,
      result,
      context: "fields",
      sourceHint: field.sourceId,
    });
    if (result.kind === "field") {
      addDiscoveredColumn(walk.ctx, result, field.type);
      if (!fieldTypes.has(result.fieldKey)) {
        fieldTypes.set(result.fieldKey, field.type);
      }
    } else if (result.kind === "unknown") {
      unknownPaths.push({
        path: field.modelPath ?? field.path,
        message: result.message,
        sourceId: result.sourceId ?? field.sourceId,
      });
    }
  }

  return {
    fieldRefs,
    tableRefs,
    fieldTypes,
    unknownPaths,
    primaryRowTableKey,
  };
}

// ── planning ─────────────────────────────────────────────────────────────────

interface ExplicitTableEntry {
  tableKey: string;
  key: string;
  value: string;
}

function resolveTargetTableValue(
  targetModel: IrDataModel,
  targetTables: TargetTableInfo[],
  value: string
): { ok: true; table: TargetTableInfo } | { ok: false; reason: "not-found" | "ambiguous" | "not-collection"; candidates: string[] } {
  const trimmed = value.trim();
  if (!trimmed) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  const rootName = targetModel.root.name;
  const first = splitPath(trimmed)[0] ?? "";
  const candidates = new Set<string>();
  const tryPath = (path: string): TargetResolution => resolveTargetPathLoose(targetModel, path);
  const resolutions: ResolvedTargetPath[] = [];
  if (lowerTrim(first) === lowerTrim(rootName)) {
    const res = tryPath(trimmed);
    if (res.ok) {
      resolutions.push({ node: res.node, modelPath: res.modelPath });
    } else if (res.reason === "ambiguous") {
      return { ok: false, reason: "ambiguous", candidates: res.candidates };
    }
  } else {
    const relative = tryPath(`${rootName}.${trimmed}`);
    if (relative.ok) {
      resolutions.push({ node: relative.node, modelPath: relative.modelPath });
    } else if (relative.reason === "ambiguous") {
      return { ok: false, reason: "ambiguous", candidates: relative.candidates };
    }
    if (resolutions.length === 0) {
      const asRoot = tryPath(`${rootName}.${trimmed}`);
      if (asRoot.ok) {
        resolutions.push({ node: asRoot.node, modelPath: asRoot.modelPath });
      } else if (asRoot.reason === "ambiguous") {
        return { ok: false, reason: "ambiguous", candidates: asRoot.candidates };
      }
    }
  }
  if (resolutions.length === 0) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  const resolved = resolutions[0];
  if (resolved.node.kind !== "array" && resolved.node.kind !== "object") {
    return { ok: false, reason: "not-collection", candidates: [] };
  }
  const table = targetTables.find((entry) => entry.path === resolved.modelPath);
  if (!table) {
    candidates.add(resolved.modelPath);
    return { ok: false, reason: "not-collection", candidates: [...candidates] };
  }
  return { ok: true, table };
}

interface ExplicitFieldEntry {
  fieldKey: string;
  key: string;
  value: string;
}

function resolveTargetFieldValue(
  targetModel: IrDataModel,
  targetTables: TargetTableInfo[],
  value: string,
  mappedTablePath: string | undefined
): { ok: true; modelPath: string; kind: IrModelKind; tablePath?: string; columnPath: string }
  | { ok: false; reason: "not-found" | "ambiguous" | "not-leaf"; candidates: string[] } {
  const trimmed = value.trim();
  if (!trimmed) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  const rootName = targetModel.root.name;
  const first = splitPath(trimmed)[0] ?? "";
  const attempts: string[] = [];
  if (lowerTrim(first) === lowerTrim(rootName)) {
    attempts.push(trimmed);
  } else {
    if (mappedTablePath) {
      attempts.push(`${mappedTablePath}.${trimmed}`);
    }
    attempts.push(`${rootName}.${trimmed}`);
  }
  const resolvedList: ResolvedTargetPath[] = [];
  for (const attempt of attempts) {
    const res = resolveTargetPathLoose(targetModel, attempt);
    if (res.ok) {
      if (!resolvedList.some((entry) => entry.modelPath === res.modelPath)) {
        resolvedList.push({ node: res.node, modelPath: res.modelPath });
      }
    } else if (res.reason === "ambiguous") {
      return { ok: false, reason: "ambiguous", candidates: res.candidates };
    }
  }
  if (resolvedList.length === 0) {
    return { ok: false, reason: "not-found", candidates: [] };
  }
  if (resolvedList.length > 1) {
    // Prefer the mapped table interpretation when it resolves; else refuse.
    const underTable = mappedTablePath
      ? resolvedList.find((entry) => entry.modelPath.startsWith(`${mappedTablePath}.`))
      : undefined;
    if (!underTable) {
      return {
        ok: false,
        reason: "ambiguous",
        candidates: resolvedList.map((entry) => entry.modelPath),
      };
    }
    resolvedList.splice(0, resolvedList.length, underTable);
  }
  const resolved = resolvedList[0];
  if (!isLeafKind(resolved.node.kind)) {
    return { ok: false, reason: "not-leaf", candidates: [resolved.modelPath] };
  }
  // Find the owning target table for informational targetTablePath/columnPath.
  let owner = mappedTablePath;
  if (!owner || !resolved.modelPath.startsWith(`${owner}.`)) {
    const containing = targetTables
      .filter((table) => resolved.modelPath.startsWith(`${table.path}.`))
      .sort((a, b) => b.path.length - a.path.length)[0];
    owner = containing?.path;
  }
  let columnPath = "";
  if (owner) {
    columnPath =
      columnRelativeToTable(targetModel, owner, resolved.modelPath) ??
      resolved.modelPath.slice(owner.length + 1);
  } else {
    columnPath = resolved.modelPath;
  }
  return {
    ok: true,
    modelPath: resolved.modelPath,
    kind: resolved.node.kind,
    tablePath: owner,
    columnPath,
  };
}

function typeCompatible(
  legacyType: IrFieldType | null,
  legacyKind: IrModelKind,
  targetKind: IrModelKind
): boolean {
  if (targetKind === "mixed") {
    return true;
  }
  if (legacyType === null && legacyKind === "mixed") {
    return true;
  }
  const expected = legacyType ?? modelFieldTypeOfKind(legacyKind);
  return expected === targetKind;
}

export function planMapping(ir: ProjectIR, request: MappingRequest): MappingPlan {
  const targetModel = request.targetModel;
  const targetRootName = targetModel.root.name;
  const targetSourceId = request.targetSourceId;
  const warnings: MappingDiagnostic[] = [];
  const errors: MappingDiagnostic[] = [];
  const ambiguous: MappingAmbiguity[] = [];
  const addWarning = (diag: MappingDiagnostic): void => {
    warnings.push(diag);
  };
  const addError = (diag: MappingDiagnostic): void => {
    errors.push(diag);
  };

  if (!targetSourceId || !targetSourceId.trim()) {
    addError({
      code: "request.targetSourceId",
      severity: "error",
      message: "targetSourceId must not be empty",
    });
  }
  if (!targetModel || !targetModel.root || !targetModel.root.name) {
    addError({
      code: "request.targetModel",
      severity: "error",
      message: "targetModel must carry a root node",
    });
  }

  const ctx = buildLegacyCtx(ir, targetSourceId, targetModel);
  const { repeats, globalAliases } = collectRepeatInfos(
    ir,
    ctx,
    targetRootName,
    targetSourceId
  );
  const walk: WalkContext = {
    targetRootName,
    targetSourceId,
    ctx,
    globalAliases,
  };
  const refs = collectIrReferences(ir, walk, repeats);
  // Discovered columns may have been added while collecting references; field
  // types are attached before auto-matching.
  for (const table of ctx.tables) {
    for (const column of table.columns) {
      const fieldKey = `${table.tableKey}.${column.columnPath}`;
      const declared = refs.fieldTypes.get(fieldKey);
      if (declared && column.fieldType === undefined) {
        column.fieldType = declared;
      }
    }
  }

  const targetTables = collectTargetTables(targetModel);
  const targetTableByPath = new Map(targetTables.map((table) => [table.path, table]));

  // ── table mapping ──────────────────────────────────────────────────────────
  const mappedTables = new Map<string, MappedTable>();
  const tableUnmappedReason = new Map<string, UnmappedSource["reason"]>();
  const tableUnmappedCandidates = new Map<string, string[]>();

  // Pre-index explicit tableMap entries by legacy table key.
  const tableCandidates = new Map<string, Set<string>>();
  for (const table of ctx.tables) {
    const keys = new Set<string>([
      table.tableKey,
      table.sourceId,
      table.rootName,
      table.modelPath,
    ]);
    tableCandidates.set(table.tableKey, keys);
  }
  const resolveTableMapKey = (
    key: string
  ): { ok: true; tableKey: string } | { ok: false; reason: "unknown" | "ambiguous"; candidates: string[] } => {
    const trimmed = key.trim();
    if (!trimmed) {
      return { ok: false, reason: "unknown", candidates: [] };
    }
    const exact: string[] = [];
    for (const [tableKey, keys] of tableCandidates) {
      if (keys.has(trimmed)) {
        exact.push(tableKey);
      }
    }
    if (exact.length === 1) {
      return { ok: true, tableKey: exact[0] };
    }
    if (exact.length > 1) {
      return { ok: false, reason: "ambiguous", candidates: exact };
    }
    const resolved = resolveLegacyPath(ctx, trimmed, {
      globalAliases,
      targetRootName,
      targetSourceId,
    });
    if (resolved.kind === "table") {
      return { ok: true, tableKey: resolved.tableKey };
    }
    if (resolved.kind === "field") {
      return { ok: true, tableKey: resolved.tableKey };
    }
    const ci: string[] = [];
    for (const [tableKey, keys] of tableCandidates) {
      if ([...keys].some((entry) => lowerTrim(entry) === lowerTrim(trimmed))) {
        ci.push(tableKey);
      }
    }
    if (ci.length === 1) {
      return { ok: true, tableKey: ci[0] };
    }
    if (ci.length > 1) {
      return { ok: false, reason: "ambiguous", candidates: ci };
    }
    return { ok: false, reason: "unknown", candidates: [] };
  };

  const explicitTableByTableKey = new Map<string, ExplicitTableEntry>();
  for (const [key, value] of Object.entries(request.tableMap ?? {})) {
    const resolvedKey = resolveTableMapKey(key);
    if (!resolvedKey.ok) {
      if (resolvedKey.reason === "ambiguous") {
        const message = `tableMap key "${key}" matches multiple legacy tables`;
        ambiguous.push({
          kind: "table",
          legacyKey: key,
          candidates: resolvedKey.candidates,
          message,
        });
        addWarning({
          code: "tableMap.ambiguousKey",
          severity: "warning",
          message,
          path: key,
        });
      } else {
        addWarning({
          code: "tableMap.unknownKey",
          severity: "warning",
          message: `tableMap key "${key}" matches no legacy table`,
          path: key,
        });
      }
      continue;
    }
    const existing = explicitTableByTableKey.get(resolvedKey.tableKey);
    if (existing && existing.value !== value) {
      addError({
        code: "tableMap.conflict",
        severity: "error",
        message: `tableMap defines conflicting targets for legacy table "${resolvedKey.tableKey}"`,
        tableKey: resolvedKey.tableKey,
      });
      continue;
    }
    if (!existing) {
      explicitTableByTableKey.set(resolvedKey.tableKey, {
        tableKey: resolvedKey.tableKey,
        key,
        value,
      });
    }
  }

  const legacyTableNames = (table: LegacyTableInternal): string[] => {
    const names = new Set<string>([table.sourceId, table.rootName, table.tableKey]);
    const last = table.modelPath.split(".").pop();
    if (last) {
      names.add(last);
    }
    return [...names];
  };

  for (const table of ctx.tables) {
    const explicit = explicitTableByTableKey.get(table.tableKey);
    if (explicit) {
      const resolved = resolveTargetTableValue(targetModel, targetTables, explicit.value);
      if (!resolved.ok) {
        const message =
          resolved.reason === "ambiguous"
            ? `target table "${explicit.value}" is ambiguous`
            : resolved.reason === "not-collection"
              ? `target table "${explicit.value}" is not a collection`
              : `target table "${explicit.value}" does not resolve in the target model`;
        addError({
          code:
            resolved.reason === "ambiguous"
              ? "table.targetAmbiguous"
              : resolved.reason === "not-collection"
                ? "table.targetNotCollection"
                : "table.targetUnknown",
          severity: "error",
          message,
          tableKey: table.tableKey,
        });
        if (resolved.reason === "ambiguous") {
          ambiguous.push({
            kind: "table",
            legacyKey: table.tableKey,
            candidates: resolved.candidates,
            message,
          });
        }
        tableUnmappedReason.set(table.tableKey, "invalid-target");
        tableUnmappedCandidates.set(table.tableKey, resolved.candidates);
        continue;
      }
      const mapped: MappedTable = {
        legacyTableKey: table.tableKey,
        sourceId: table.sourceId,
        rootName: table.rootName,
        legacyModelPath: table.modelPath,
        targetTablePath: resolved.table.path,
        targetTableName: resolved.table.name,
        targetKind: resolved.table.kind,
        via: "explicit",
      };
      mappedTables.set(table.tableKey, mapped);
      continue;
    }
    // Auto-match by normalized declared names.
    const legacyNormalized = new Set(legacyTableNames(table).map(normalizeMappingName));
    const matches = targetTables.filter((candidate) =>
      legacyNormalized.has(normalizeMappingName(candidate.name))
    );
    const uniqueMatches = [
      ...new Map(matches.map((candidate) => [candidate.path, candidate])).values(),
    ];
    if (uniqueMatches.length === 0) {
      tableUnmappedReason.set(table.tableKey, "no-match");
      tableUnmappedCandidates.set(table.tableKey, []);
      continue;
    }
    if (uniqueMatches.length > 1) {
      const candidates = uniqueMatches.map((candidate) => candidate.path);
      const message = `legacy table "${table.tableKey}" matches multiple target tables`;
      ambiguous.push({
        kind: "table",
        legacyKey: table.tableKey,
        candidates,
        message,
      });
      addWarning({
        code: "table.ambiguous",
        severity: "warning",
        message,
        tableKey: table.tableKey,
      });
      tableUnmappedReason.set(table.tableKey, "ambiguous");
      tableUnmappedCandidates.set(table.tableKey, candidates);
      continue;
    }
    const candidate = uniqueMatches[0];
    mappedTables.set(table.tableKey, {
      legacyTableKey: table.tableKey,
      sourceId: table.sourceId,
      rootName: table.rootName,
      legacyModelPath: table.modelPath,
      targetTablePath: candidate.path,
      targetTableName: candidate.name,
      targetKind: candidate.kind,
      via: "auto",
    });
  }

  // Repeat target kind check.
  for (const repeat of repeats) {
    if (!repeat.legacyTableKey) {
      continue;
    }
    const mapped = mappedTables.get(repeat.legacyTableKey);
    if (mapped && mapped.targetKind !== "array") {
      addError({
        code: "table.repeatTargetNotArray",
        severity: "error",
        message: `repeat "${repeat.nodeId}" maps legacy table "${repeat.legacyTableKey}" to a target ${mapped.targetKind}; a repeat needs an array`,
        tableKey: repeat.legacyTableKey,
      });
    }
  }

  // ── field mapping ──────────────────────────────────────────────────────────
  const allLegacyFields: {
    table: LegacyTableInternal;
    column: LegacyColumnInternal;
    fieldKey: string;
    legacyType: IrFieldType | null;
  }[] = [];
  for (const table of ctx.tables) {
    for (const column of table.columns) {
      const fieldKey = `${table.tableKey}.${column.columnPath}`;
      const declared = refs.fieldTypes.get(fieldKey);
      allLegacyFields.push({
        table,
        column,
        fieldKey,
        legacyType: declared ?? column.fieldType ?? null,
      });
    }
  }
  const fieldByKey = new Map(allLegacyFields.map((entry) => [entry.fieldKey, entry]));

  const fieldCandidates = new Map<string, Set<string>>();
  for (const entry of allLegacyFields) {
    const candidates = new Set<string>([
      entry.fieldKey,
      entry.column.modelPath,
      entry.table.modelPath + "." + entry.column.columnPath,
    ]);
    fieldCandidates.set(entry.fieldKey, candidates);
  }
  const resolveFieldMapKey = (
    key: string
  ): { ok: true; fieldKey: string } | { ok: false; reason: "unknown" | "ambiguous"; candidates: string[] } => {
    const trimmed = key.trim();
    if (!trimmed) {
      return { ok: false, reason: "unknown", candidates: [] };
    }
    const exact: string[] = [];
    for (const [fieldKey, candidates] of fieldCandidates) {
      if (candidates.has(trimmed)) {
        exact.push(fieldKey);
      }
    }
    if (exact.length === 1) {
      return { ok: true, fieldKey: exact[0] };
    }
    if (exact.length > 1) {
      return { ok: false, reason: "ambiguous", candidates: exact };
    }
    const resolved = resolveLegacyPath(ctx, trimmed, {
      globalAliases,
      targetRootName,
      targetSourceId,
    });
    if (resolved.kind === "field") {
      return { ok: true, fieldKey: resolved.fieldKey };
    }
    const ci: string[] = [];
    for (const [fieldKey, candidates] of fieldCandidates) {
      if ([...candidates].some((entry) => lowerTrim(entry) === lowerTrim(trimmed))) {
        ci.push(fieldKey);
      }
    }
    if (ci.length === 1) {
      return { ok: true, fieldKey: ci[0] };
    }
    if (ci.length > 1) {
      return { ok: false, reason: "ambiguous", candidates: ci };
    }
    return { ok: false, reason: "unknown", candidates: [] };
  };

  const explicitFieldByKey = new Map<string, ExplicitFieldEntry>();
  for (const [key, value] of Object.entries(request.fieldMap ?? {})) {
    const resolvedKey = resolveFieldMapKey(key);
    if (!resolvedKey.ok) {
      if (resolvedKey.reason === "ambiguous") {
        const message = `fieldMap key "${key}" matches multiple legacy fields`;
        ambiguous.push({
          kind: "field",
          legacyKey: key,
          candidates: resolvedKey.candidates,
          message,
        });
        addWarning({
          code: "fieldMap.ambiguousKey",
          severity: "warning",
          message,
          path: key,
        });
      } else {
        addWarning({
          code: "fieldMap.unknownKey",
          severity: "warning",
          message: `fieldMap key "${key}" matches no legacy field`,
          path: key,
        });
      }
      continue;
    }
    if (!fieldByKey.has(resolvedKey.fieldKey)) {
      // Explicit key resolved to a discovered field not yet listed: add it.
      const tableKey = resolvedKey.fieldKey.slice(0, resolvedKey.fieldKey.lastIndexOf("."));
      const columnPath = resolvedKey.fieldKey.slice(resolvedKey.fieldKey.lastIndexOf(".") + 1);
      const table = ctx.tableByKey.get(tableKey);
      if (table) {
        const column: LegacyColumnInternal = {
          columnPath,
          modelPath: `${table.modelPath}.${columnPath}`,
          kind: "mixed",
        };
        table.columns.push(column);
        const entry = {
          table,
          column,
          fieldKey: resolvedKey.fieldKey,
          legacyType: null as IrFieldType | null,
        };
        allLegacyFields.push(entry);
        fieldByKey.set(entry.fieldKey, entry);
        fieldCandidates.set(entry.fieldKey, new Set([entry.fieldKey, column.modelPath]));
      }
    }
    const existing = explicitFieldByKey.get(resolvedKey.fieldKey);
    if (existing && existing.value !== value) {
      addError({
        code: "fieldMap.conflict",
        severity: "error",
        message: `fieldMap defines conflicting targets for legacy field "${resolvedKey.fieldKey}"`,
        fieldKey: resolvedKey.fieldKey,
      });
      continue;
    }
    if (!existing) {
      explicitFieldByKey.set(resolvedKey.fieldKey, {
        fieldKey: resolvedKey.fieldKey,
        key,
        value,
      });
    }
  }

  const mappedFields = new Map<string, MappedField>();
  const fieldUnmappedReason = new Map<string, UnmappedField["reason"]>();
  const fieldUnmappedCandidates = new Map<string, string[]>();

  const applyFieldMapping = (
    entry: (typeof allLegacyFields)[number],
    targetModelPath: string,
    targetKind: IrModelKind,
    targetTablePath: string | undefined,
    targetColumnPath: string,
    via: "explicit" | "auto",
    explicitValue?: string
  ): void => {
    const legacyType = entry.legacyType;
    const compatible = typeCompatible(legacyType, entry.column.kind, targetKind);
    if (!compatible) {
      const message = `legacy field "${entry.fieldKey}" (${legacyType ?? entry.column.kind}) is not compatible with target leaf "${targetModelPath}" (${targetKind})`;
      addWarning({
        code: "field.typeMismatch",
        severity: "warning",
        message,
        fieldKey: entry.fieldKey,
      });
      if (!request.allowTypeMismatch) {
        addError({
          code: "field.typeMismatch",
          severity: "error",
          message,
          fieldKey: entry.fieldKey,
        });
        fieldUnmappedReason.set(entry.fieldKey, "type-mismatch");
        fieldUnmappedCandidates.set(entry.fieldKey, [targetModelPath]);
        return;
      }
    }
    const mapped: MappedField = {
      legacyFieldKey: entry.fieldKey,
      legacyTableKey: entry.table.tableKey,
      sourceId: entry.table.sourceId,
      legacyColumnPath: entry.column.columnPath,
      legacyModelPath: entry.column.modelPath,
      legacyKind: entry.column.kind,
      legacyType,
      targetTablePath: targetTablePath ?? "",
      targetColumnPath,
      targetModelPath,
      targetKind,
      via,
      typeCompatible: compatible,
    };
    mappedFields.set(entry.fieldKey, mapped);
    void explicitValue;
  };

  for (const entry of allLegacyFields) {
    const explicit = explicitFieldByKey.get(entry.fieldKey);
    const mappedTable = mappedTables.get(entry.table.tableKey);
    if (explicit) {
      const resolved = resolveTargetFieldValue(
        targetModel,
        targetTables,
        explicit.value,
        mappedTable?.targetTablePath
      );
      if (!resolved.ok) {
        const message =
          resolved.reason === "ambiguous"
            ? `target field "${explicit.value}" is ambiguous`
            : resolved.reason === "not-leaf"
              ? `target field "${explicit.value}" is not a leaf`
              : `target field "${explicit.value}" does not resolve in the target model`;
        addError({
          code:
            resolved.reason === "ambiguous"
              ? "field.targetAmbiguous"
              : resolved.reason === "not-leaf"
                ? "field.targetNotLeaf"
                : "field.targetUnknown",
          severity: "error",
          message,
          fieldKey: entry.fieldKey,
        });
        if (resolved.reason === "ambiguous") {
          ambiguous.push({
            kind: "field",
            legacyKey: entry.fieldKey,
            candidates: resolved.candidates,
            message,
          });
        }
        fieldUnmappedReason.set(entry.fieldKey, "invalid-target");
        fieldUnmappedCandidates.set(entry.fieldKey, resolved.candidates);
        continue;
      }
      applyFieldMapping(
        entry,
        resolved.modelPath,
        resolved.kind,
        resolved.tablePath ?? mappedTable?.targetTablePath,
        resolved.columnPath,
        "explicit",
        explicit.value
      );
      continue;
    }
    if (!mappedTable) {
      fieldUnmappedReason.set(entry.fieldKey, "table-unmapped");
      fieldUnmappedCandidates.set(entry.fieldKey, []);
      continue;
    }
    const targetTable = targetTableByPath.get(mappedTable.targetTablePath);
    if (!targetTable) {
      fieldUnmappedReason.set(entry.fieldKey, "table-unmapped");
      fieldUnmappedCandidates.set(entry.fieldKey, []);
      continue;
    }
    const legacyColumnName = entry.column.columnPath.split(".").pop() ?? entry.column.columnPath;
    let candidates = targetTable.columns.filter(
      (column) => lowerTrim(column.columnPath) === lowerTrim(entry.column.columnPath)
    );
    if (candidates.length === 0) {
      candidates = targetTable.columns.filter(
        (column) => lowerTrim(column.name) === lowerTrim(legacyColumnName)
      );
    }
    if (candidates.length === 0) {
      const normalizedPath = normalizeMappingName(entry.column.columnPath);
      candidates = targetTable.columns.filter(
        (column) => normalizeMappingName(column.columnPath) === normalizedPath
      );
    }
    if (candidates.length === 0) {
      const normalizedLeaf = normalizeMappingName(legacyColumnName);
      candidates = targetTable.columns.filter(
        (column) => normalizeMappingName(column.name) === normalizedLeaf
      );
    }
    const uniqueCandidates = [
      ...new Map(candidates.map((column) => [column.modelPath, column])).values(),
    ];
    if (uniqueCandidates.length === 0) {
      fieldUnmappedReason.set(entry.fieldKey, "no-match");
      fieldUnmappedCandidates.set(entry.fieldKey, []);
      continue;
    }
    if (uniqueCandidates.length > 1) {
      const candidatePaths = uniqueCandidates.map((column) => column.modelPath);
      const message = `legacy field "${entry.fieldKey}" matches multiple target fields`;
      ambiguous.push({
        kind: "field",
        legacyKey: entry.fieldKey,
        candidates: candidatePaths,
        message,
      });
      addWarning({
        code: "field.ambiguous",
        severity: "warning",
        message,
        fieldKey: entry.fieldKey,
      });
      fieldUnmappedReason.set(entry.fieldKey, "ambiguous");
      fieldUnmappedCandidates.set(entry.fieldKey, candidatePaths);
      continue;
    }
    const targetColumn = uniqueCandidates[0];
    applyFieldMapping(
      entry,
      targetColumn.modelPath,
      targetColumn.kind,
      targetTable.path,
      targetColumn.columnPath,
      "auto"
    );
  }

  // ── unmapped lists, retained sources, warnings ────────────────────────────
  const unmappedSources: UnmappedSource[] = [];
  const unmappedFields: UnmappedField[] = [];
  for (const table of ctx.tables) {
    if (!mappedTables.has(table.tableKey)) {
      unmappedSources.push({
        legacyTableKey: table.tableKey,
        sourceId: table.sourceId,
        rootName: table.rootName,
        legacyModelPath: table.modelPath,
        reason: tableUnmappedReason.get(table.tableKey) ?? "not-mapped",
        candidates: tableUnmappedCandidates.get(table.tableKey) ?? [],
      });
    }
    for (const column of table.columns) {
      const fieldKey = `${table.tableKey}.${column.columnPath}`;
      if (mappedFields.has(fieldKey)) {
        continue;
      }
      let reason = fieldUnmappedReason.get(fieldKey);
      if (!reason) {
        reason = mappedTables.has(table.tableKey) ? "no-match" : "table-unmapped";
      }
      unmappedFields.push({
        legacyFieldKey: fieldKey,
        legacyTableKey: table.tableKey,
        sourceId: table.sourceId,
        legacyColumnPath: column.columnPath,
        legacyModelPath: column.modelPath,
        reason,
        candidates: fieldUnmappedCandidates.get(fieldKey) ?? [],
      });
    }
  }

  for (const unknown of refs.unknownPaths) {
    addWarning({
      code: "path.unresolved",
      severity: "warning",
      message: unknown.message,
      path: unknown.path,
    });
  }

  // Duplicate target field paths in fields[] after a hypothetical rewrite.
  const targetFieldPathCount = new Map<string, number>();
  for (const field of ir.fields ?? []) {
    if (!field.sourceId && !field.modelPath) {
      continue;
    }
    const resolved = resolveLegacyPath(ctx, field.modelPath ?? field.path, {
      sourceId: field.sourceId,
      globalAliases,
      targetRootName,
      targetSourceId,
    });
    if (resolved.kind === "field") {
      const target = mappedFields.get(resolved.fieldKey)?.targetModelPath;
      if (target) {
        targetFieldPathCount.set(target, (targetFieldPathCount.get(target) ?? 0) + 1);
      }
    }
  }
  for (const [path, count] of targetFieldPathCount) {
    if (count > 1) {
      addWarning({
        code: "fields.duplicateTargetPath",
        severity: "warning",
        message: `${count} legacy fields map to "${path}"; duplicate fields[] entries are deduped on apply`,
        path,
      });
    }
  }

  // Legacy sources with remaining unmapped references are retained; the rest
  // are replaced by the target source on apply.
  const legacySourceIds = [
    ...new Set(
      ctx.tables
        .map((table) => table.sourceId)
        .filter((sourceId) => (ir.dataSources ?? []).some((source) => source.id === sourceId))
    ),
  ].filter((sourceId) => sourceId !== targetSourceId);
  const retained = new Set<string>();
  const markRetained = (sourceId: string | undefined): void => {
    if (sourceId && legacySourceIds.includes(sourceId)) {
      retained.add(sourceId);
    }
  };
  for (const ref of refs.fieldRefs) {
    const result = ref.result;
    if (result.kind === "field") {
      if (!mappedFields.has(result.fieldKey)) {
        markRetained(result.sourceId);
      }
    } else if (result.kind === "unknown") {
      markRetained(result.sourceId ?? ref.sourceHint);
    }
  }
  for (const ref of refs.tableRefs) {
    const result = ref.result;
    if (result.kind === "table" || result.kind === "object") {
      if (!mappedTables.has(result.tableKey)) {
        markRetained(result.sourceId);
      }
    } else if (result.kind === "unknown") {
      markRetained(result.sourceId);
    }
  }
  // Fields[] entries referencing a legacy source are retained when unmapped.
  for (const field of ir.fields ?? []) {
    if (!field.sourceId || !legacySourceIds.includes(field.sourceId)) {
      continue;
    }
    const resolved = resolveLegacyPath(ctx, field.modelPath ?? field.path, {
      sourceId: field.sourceId,
      globalAliases,
      targetRootName,
      targetSourceId,
    });
    if (resolved.kind === "field") {
      if (!mappedFields.has(resolved.fieldKey)) {
        markRetained(field.sourceId);
      }
    } else if (resolved.kind === "unknown") {
      markRetained(field.sourceId);
    }
  }

  const removedLegacySourceIds = legacySourceIds.filter((id) => !retained.has(id));
  const retainedLegacySourceIds = legacySourceIds.filter((id) => retained.has(id));

  const existingTarget = (ir.dataSources ?? []).find(
    (source) => source.id === targetSourceId
  );
  const targetSourceKind =
    existingTarget?.kind ?? request.targetSourceKind ?? "dataset";
  const targetSourceDescription =
    existingTarget?.description ??
    request.targetSourceDescription ??
    `Neutral data model '${targetModel.root.name}'`;

  const tableMap: Record<string, string> = {};
  const tables: MappedTable[] = [];
  for (const table of ctx.tables) {
    const mapped = mappedTables.get(table.tableKey);
    if (mapped) {
      tableMap[mapped.legacyTableKey] = mapped.targetTablePath;
      tables.push(mapped);
    }
  }
  const fieldMap: Record<string, string> = {};
  const fields: MappedField[] = [];
  for (const entry of allLegacyFields) {
    const mapped = mappedFields.get(entry.fieldKey);
    if (mapped) {
      fieldMap[mapped.legacyFieldKey] = mapped.targetModelPath;
      fields.push(mapped);
    }
  }

  const legacyModels: LegacyModelDescriptor[] = ctx.modelList.map((info) => ({
    sourceId: info.sourceId,
    rootName: info.rootName,
    model: cloneJson(info.model),
  }));
  const legacyTables: LegacyTableDescriptor[] = ctx.tables.map((table) => ({
    tableKey: table.tableKey,
    sourceId: table.sourceId,
    rootName: table.rootName,
    modelPath: table.modelPath,
    kind: table.kind,
    hasModel: table.hasModel,
    columns: table.columns.map((column) => {
      const out: LegacyColumnDescriptor = {
        columnPath: column.columnPath,
        modelPath: column.modelPath,
        kind: column.kind,
      };
      if (column.fieldType !== undefined) {
        out.fieldType = column.fieldType;
      }
      return out;
    }),
  }));

  const ok = errors.length === 0;
  const complete =
    ok &&
    unmappedSources.length === 0 &&
    unmappedFields.length === 0 &&
    ambiguous.length === 0;

  return {
    targetSourceId,
    targetModelId: request.targetModelId ?? targetModel.root.name,
    targetModel: cloneJson(targetModel),
    ok,
    complete,
    tables,
    fields,
    tableMap,
    fieldMap,
    unmappedSources,
    unmappedFields,
    ambiguous,
    warnings,
    errors,
    legacyModels,
    legacyTables,
    targetSourceKind,
    targetSourceDescription,
    removedLegacySourceIds,
    retainedLegacySourceIds,
  };
}

// ── apply ────────────────────────────────────────────────────────────────────

function legacyCtxFromPlan(plan: MappingPlan): LegacyCtx {
  const ctx: LegacyCtx = {
    modelList: [],
    modelsById: new Map(),
    tables: [],
    tableByKey: new Map(),
    tableBySourceModelPath: new Map(),
  };
  for (const descriptor of plan.legacyModels ?? []) {
    const info: LegacyModelInfo = {
      sourceId: descriptor.sourceId,
      rootName: descriptor.rootName,
      model: descriptor.model,
    };
    ctx.modelList.push(info);
    ctx.modelsById.set(info.sourceId, info);
  }
  for (const descriptor of plan.legacyTables ?? []) {
    let node: IrModelNode | undefined;
    const source = ctx.modelsById.get(descriptor.sourceId);
    if (source) {
      node = findModelNodeAtPath(source.model.root, descriptor.modelPath);
    }
    const table: LegacyTableInternal = {
      tableKey: descriptor.tableKey,
      sourceId: descriptor.sourceId,
      rootName: descriptor.rootName,
      modelPath: descriptor.modelPath,
      kind: descriptor.kind,
      hasModel: descriptor.hasModel,
      columns: descriptor.columns.map((column) => ({ ...column })),
      node,
    };
    ctx.tables.push(table);
    ctx.tableByKey.set(table.tableKey, table);
    ctx.tableBySourceModelPath.set(
      `${table.sourceId}\u0000${table.modelPath}`,
      table
    );
  }
  return ctx;
}

function findModelNodeAtPath(root: IrModelNode, modelPath: string): IrModelNode | undefined {
  const segments = splitPath(modelPath);
  if (segments.length === 0) {
    return undefined;
  }
  if (segments[0] !== root.name) {
    if (lowerTrim(segments[0]) !== lowerTrim(root.name)) {
      return undefined;
    }
  }
  let current = root;
  for (const segment of segments.slice(1)) {
    if (current.kind === "array") {
      if (!current.item) {
        return undefined;
      }
      current = current.item;
    }
    if (current.kind !== "object") {
      return undefined;
    }
    const child = (current.children ?? []).find(
      (entry) => entry.name === segment || lowerTrim(entry.name) === lowerTrim(segment)
    );
    if (!child) {
      return undefined;
    }
    current = child;
  }
  return current;
}

interface ApplyRepeatInfo extends RepeatInfo {
  targetTablePath?: string;
}

function bindingForField(
  field: MappedField,
  scopeRepeats: ApplyRepeatInfo[],
  plan: MappingPlan
): string {
  const targetModel = plan.targetModel;
  const targetTablePath = plan.tableMap[field.legacyTableKey];
  if (!targetTablePath) {
    return field.targetModelPath;
  }
  for (let index = scopeRepeats.length - 1; index >= 0; index -= 1) {
    const repeat = scopeRepeats[index];
    if (!repeat.alias || repeat.legacyTableKey !== field.legacyTableKey) {
      continue;
    }
    const rel = columnRelativeToTable(
      targetModel,
      targetTablePath,
      field.targetModelPath
    );
    if (rel) {
      return `${repeat.alias}.${rel}`;
    }
  }
  return field.targetModelPath;
}

function bindingForRowField(
  field: MappedField,
  rawPath: string,
  allRepeats: ApplyRepeatInfo[],
  plan: MappingPlan
): string {
  const targetTablePath = plan.tableMap[field.legacyTableKey];
  if (!targetTablePath) {
    return field.targetModelPath;
  }
  const rel = columnRelativeToTable(
    plan.targetModel,
    targetTablePath,
    field.targetModelPath
  );
  if (!rel) {
    return field.targetModelPath;
  }
  const head = splitPath(rawPath)[0] ?? "";
  const byAlias = allRepeats.find(
    (repeat) =>
      repeat.alias &&
      repeat.alias === head &&
      repeat.legacyTableKey === field.legacyTableKey
  );
  const byAliasCi = allRepeats.find(
    (repeat) =>
      repeat.alias &&
      lowerTrim(repeat.alias) === lowerTrim(head) &&
      repeat.legacyTableKey === field.legacyTableKey
  );
  const chosen =
    byAlias ??
    byAliasCi ??
    allRepeats.find((repeat) => repeat.legacyTableKey === field.legacyTableKey);
  if (chosen?.alias) {
    return `${chosen.alias}.${rel}`;
  }
  return field.targetModelPath;
}

function bindingForFieldsEntry(
  field: MappedField,
  legacyPath: string,
  allRepeats: ApplyRepeatInfo[],
  plan: MappingPlan
): string {
  const targetTablePath = plan.tableMap[field.legacyTableKey];
  if (!targetTablePath) {
    return field.targetModelPath;
  }
  const rel = columnRelativeToTable(
    plan.targetModel,
    targetTablePath,
    field.targetModelPath
  );
  if (!rel) {
    return field.targetModelPath;
  }
  const segs = splitPath(legacyPath);
  const head = segs[0] ?? "";
  const aliasRepeat =
    allRepeats.find(
      (repeat) =>
        repeat.alias &&
        repeat.alias === head &&
        repeat.legacyTableKey === field.legacyTableKey
    ) ??
    allRepeats.find(
      (repeat) =>
        repeat.alias &&
        lowerTrim(repeat.alias) === lowerTrim(head) &&
        repeat.legacyTableKey === field.legacyTableKey
    );
  if (aliasRepeat?.alias) {
    return `${aliasRepeat.alias}.${rel}`;
  }
  const headIsLegacyRoot = plan.legacyTables.some(
    (table) =>
      table.tableKey === head ||
      table.sourceId === head ||
      table.rootName === head
  );
  if (headIsLegacyRoot) {
    return field.targetModelPath;
  }
  if (segs.length <= 1) {
    const repeat = allRepeats.find(
      (entry) => entry.legacyTableKey === field.legacyTableKey
    );
    if (repeat?.alias) {
      return `${repeat.alias}.${rel}`;
    }
  }
  return field.targetModelPath;
}

function bindingForCollection(
  legacyTableKey: string,
  scopeRepeats: ApplyRepeatInfo[],
  plan: MappingPlan
): string | undefined {
  const targetTablePath = plan.tableMap[legacyTableKey];
  if (!targetTablePath) {
    return undefined;
  }
  for (let index = scopeRepeats.length - 1; index >= 0; index -= 1) {
    const repeat = scopeRepeats[index];
    if (!repeat.alias || !repeat.targetTablePath) {
      continue;
    }
    if (
      repeat.targetTablePath !== targetTablePath &&
      targetTablePath.startsWith(`${repeat.targetTablePath}.`)
    ) {
      const rel = targetTablePath.slice(repeat.targetTablePath.length + 1);
      return `${repeat.alias}.${rel}`;
    }
  }
  return targetTablePath;
}

function bindingForMapRegions(
  legacyTableKey: string,
  plan: MappingPlan,
  allRepeats: ApplyRepeatInfo[]
): string | undefined {
  const targetTablePath = plan.tableMap[legacyTableKey];
  if (!targetTablePath) {
    return undefined;
  }
  const repeat = allRepeats.find(
    (entry) => entry.legacyTableKey === legacyTableKey && entry.alias
  );
  if (repeat?.alias) {
    return repeat.alias;
  }
  return targetTablePath;
}

function resolveBindingExact(
  rawPath: string,
  scopeRepeats: ApplyRepeatInfo[],
  plan: MappingPlan
): { node: IrModelNode; modelPath: string } | undefined {
  const trimmed = rawPath.trim();
  if (!trimmed) {
    return undefined;
  }
  const segs = splitPath(trimmed);
  if (segs.length === 0) {
    return undefined;
  }
  const head = segs[0];
  for (let index = scopeRepeats.length - 1; index >= 0; index -= 1) {
    const repeat = scopeRepeats[index];
    if (repeat.alias === head && repeat.targetTablePath) {
      const full =
        segs.length > 1
          ? `${repeat.targetTablePath}.${segs.slice(1).join(".")}`
          : repeat.targetTablePath;
      return resolveTargetModelPath(plan.targetModel, full);
    }
  }
  return resolveTargetModelPath(plan.targetModel, trimmed);
}

export function applyMapping(ir: ProjectIR, plan: MappingPlan): ProjectIR {
  if (!plan.ok || plan.errors.length > 0) {
    throw new MappingError(
      "mapping.refused",
      plan.errors[0]?.message ?? "mapping plan has blocking errors",
      plan.errors
    );
  }
  const out = cloneJson(ir);
  const ctx = legacyCtxFromPlan(plan);
  const targetRootName = plan.targetModel.root.name;
  const targetSourceId = plan.targetSourceId;

  const fieldByLegacyKey = new Map(plan.fields.map((field) => [field.legacyFieldKey, field]));
  const allRepeats: ApplyRepeatInfo[] = [];
  const repeatByNodeId = new Map<string, ApplyRepeatInfo>();
  const groupKeyRewrites = new Map<string, string>();
  const validationIssues: MappingDiagnostic[] = [];

  const failValidation = (diag: MappingDiagnostic): void => {
    validationIssues.push(diag);
  };

  const validateLeafBinding = (
    path: string,
    scopeRepeats: ApplyRepeatInfo[],
    detail: string
  ): void => {
    const resolved = resolveBindingExact(path, scopeRepeats, plan);
    if (!resolved) {
      failValidation({
        code: "validation.pathUnknown",
        severity: "error",
        message: `${detail}: path "${path}" does not resolve exactly in the target model`,
        path,
      });
      return;
    }
    if (!isLeafKind(resolved.node.kind)) {
      failValidation({
        code: "validation.notLeaf",
        severity: "error",
        message: `${detail}: path "${path}" resolves to ${resolved.node.kind}, not a leaf`,
        path,
      });
    }
  };

  const validateArrayBinding = (
    path: string,
    scopeRepeats: ApplyRepeatInfo[],
    detail: string
  ): void => {
    const resolved = resolveBindingExact(path, scopeRepeats, plan);
    if (!resolved) {
      failValidation({
        code: "validation.pathUnknown",
        severity: "error",
        message: `${detail}: path "${path}" does not resolve exactly in the target model`,
        path,
      });
      return;
    }
    if (resolved.node.kind !== "array") {
      failValidation({
        code: "validation.notArray",
        severity: "error",
        message: `${detail}: path "${path}" resolves to ${resolved.node.kind}, not an array`,
        path,
      });
    }
  };

  const resolveFieldForRewrite = (
    rawPath: string,
    options: LegacyResolveOptions
  ): MappedField | undefined => {
    const resolved = resolveLegacyPath(ctx, rawPath, {
      globalAliases: globalAliasMap,
      targetRootName,
      targetSourceId,
      ...options,
    });
    if (resolved.kind !== "field") {
      return undefined;
    }
    return fieldByLegacyKey.get(resolved.fieldKey);
  };

  // Recompute repeat infos against the legacy context (aliases preserved).
  const collectApplyRepeats = (): {
    repeats: ApplyRepeatInfo[];
    globalAliases: Map<string, string[]>;
  } => {
    const repeats: ApplyRepeatInfo[] = [];
    const globalAliases = new Map<string, string[]>();
    const addAlias = (alias: string, tableKey: string): void => {
      if (!alias) {
        return;
      }
      const existing = globalAliases.get(alias) ?? [];
      if (!existing.includes(tableKey)) {
        existing.push(tableKey);
        globalAliases.set(alias, existing);
      }
    };
    const walk = (node: IrNode, scopes: { alias: string; tableKey: string }[]): void => {
      let childScopes = scopes;
      if (node.repeat) {
        const resolved = resolveLegacyPath(ctx, node.repeat.collectionPath, {
          scopes,
          targetRootName,
          targetSourceId,
        });
        const legacyTableKey = resolved.kind === "table" ? resolved.tableKey : undefined;
        const info: ApplyRepeatInfo = {
          nodeId: node.id,
          alias: node.repeat.alias,
          legacyTableKey,
          targetTablePath: legacyTableKey ? plan.tableMap[legacyTableKey] : undefined,
        };
        repeats.push(info);
        if (node.repeat.alias && legacyTableKey) {
          childScopes = [...scopes, { alias: node.repeat.alias, tableKey: legacyTableKey }];
          addAlias(node.repeat.alias, legacyTableKey);
        }
      }
      for (const child of node.children ?? []) {
        walk(child, childScopes);
      }
      if (node.table) {
        for (const row of node.table.rows) {
          for (const cell of row.cells) {
            for (const child of cell.children) {
              walk(child, childScopes);
            }
          }
        }
      }
      for (const group of node.repeat?.groups ?? []) {
        for (const band of [group.header, group.footer]) {
          if (band) {
            walk(band, childScopes);
          }
        }
      }
    };
    walk(out.document, []);
    return { repeats, globalAliases };
  };

  const preRepeats = collectApplyRepeats();
  for (const repeat of preRepeats.repeats) {
    allRepeats.push(repeat);
    repeatByNodeId.set(repeat.nodeId, repeat);
  }
  const globalAliasMap = preRepeats.globalAliases;

  const primaryRowTableKey = allRepeats.find((entry) => entry.legacyTableKey)
    ?.legacyTableKey;

  const rewriteExpr = (
    expr: IrExpr,
    scopes: ApplyRepeatInfo[]
  ): IrExpr => {
    const source = rewriteExprFieldPaths(expr.source, (path) => {
      const field = resolveFieldForRewrite(path, {
        scopes: scopes
          .filter((scope) => scope.alias && scope.legacyTableKey)
          .map((scope) => ({ alias: scope.alias, tableKey: scope.legacyTableKey as string })),
        rowTableKey:
          scopes.length > 0 ? scopes[scopes.length - 1].legacyTableKey : undefined,
      });
      if (!field) {
        return undefined;
      }
      const binding = bindingForField(field, scopes, plan);
      validateLeafBinding(binding, scopes, "expression");
      return binding;
    });
    return source === expr.source ? expr : { ...expr, source };
  };

  const rewriteFieldPath = (
    rawPath: string,
    scopes: ApplyRepeatInfo[],
    context: string
  ): string => {
    const field = resolveFieldForRewrite(rawPath, {
      scopes: scopes
        .filter((scope) => scope.alias && scope.legacyTableKey)
        .map((scope) => ({ alias: scope.alias, tableKey: scope.legacyTableKey as string })),
      rowTableKey: scopes.length > 0 ? scopes[scopes.length - 1].legacyTableKey : undefined,
    });
    if (!field) {
      return rawPath;
    }
    const binding = bindingForField(field, scopes, plan);
    validateLeafBinding(binding, scopes, context);
    return binding;
  };

  const rewriteRowField = (rawPath: string, context: string): string => {
    const field = resolveFieldForRewrite(rawPath, {
      rowTableKey: primaryRowTableKey,
    });
    if (!field) {
      return rawPath;
    }
    const binding = bindingForRowField(field, rawPath, allRepeats, plan);
    // Row definitions resolve through their row-source alias; validate with all
    // repeat aliases available.
    validateLeafBinding(binding, allRepeats, context);
    return binding;
  };

  const rewriteCollectionPath = (
    rawPath: string,
    scopeRepeats: ApplyRepeatInfo[],
    context: string
  ): { path: string; targetTablePath?: string } => {
    const resolved = resolveLegacyPath(ctx, rawPath, {
      scopes: scopeRepeats
        .filter((scope) => scope.alias && scope.legacyTableKey)
        .map((scope) => ({ alias: scope.alias, tableKey: scope.legacyTableKey as string })),
      globalAliases: globalAliasMap,
      targetRootName,
      targetSourceId,
    });
    if (resolved.kind !== "table") {
      if (resolved.kind === "target") {
        return { path: rawPath };
      }
      return { path: rawPath };
    }
    const binding = bindingForCollection(resolved.tableKey, scopeRepeats, plan);
    if (!binding) {
      return { path: rawPath };
    }
    validateArrayBinding(binding, scopeRepeats, context);
    return { path: binding, targetTablePath: plan.tableMap[resolved.tableKey] };
  };

  const rewriteNode = (node: IrNode, scopes: ApplyRepeatInfo[]): void => {
    // Node-local bindings use the enclosing repeat scopes (not the node itself).
    if (node.data?.fieldPath) {
      node.data = {
        ...node.data,
        fieldPath: rewriteFieldPath(node.data.fieldPath, scopes, "node.data.fieldPath"),
      };
    }
    if (node.data?.expr) {
      node.data = { ...node.data, expr: rewriteExpr(node.data.expr, scopes) };
    }
    if (node.condition?.fieldPath) {
      node.condition = {
        ...node.condition,
        fieldPath: rewriteFieldPath(node.condition.fieldPath, scopes, "condition.fieldPath"),
      };
    }
    if (node.runs) {
      node.runs = node.runs.map((run) => {
        const next = { ...run };
        if (run.fieldPath) {
          next.fieldPath = rewriteFieldPath(run.fieldPath, scopes, "run.fieldPath");
        }
        if (run.expr) {
          next.expr = rewriteExpr(run.expr, scopes);
        }
        return next;
      });
    }
    if (node.image?.path) {
      node.image = {
        ...node.image,
        path: rewriteFieldPath(node.image.path, scopes, "image.path"),
      };
    }
    if (node.hideWhen) {
      node.hideWhen = rewriteExpr(node.hideWhen, scopes);
    }
    if (node.styleWhen) {
      node.styleWhen = node.styleWhen.map((rule) => ({
        ...rule,
        condition: rewriteExpr(rule.condition, scopes),
      }));
    }
    if (node.crosstab) {
      const def = node.crosstab;
      const next = { ...def };
      next.rowKeyPath = rewriteRowField(def.rowKeyPath, "crosstab.rowKeyPath");
      next.colKeyPath = rewriteRowField(def.colKeyPath, "crosstab.colKeyPath");
      if (def.measurePath) {
        next.measurePath = rewriteRowField(def.measurePath, "crosstab.measurePath");
      }
      if (def.rowKeys) {
        next.rowKeys = def.rowKeys.map((level) => rewriteRowField(level, "crosstab.rowKeys"));
      }
      if (def.colKeys) {
        next.colKeys = def.colKeys.map((level) => rewriteRowField(level, "crosstab.colKeys"));
      }
      node.crosstab = next;
    }
    if (node.chart && !node.chart.empty) {
      const def = node.chart;
      node.chart = {
        ...def,
        categoryPath: rewriteRowField(def.categoryPath, "chart.categoryPath"),
        series: def.series.map((series) => ({
          ...series,
          path: rewriteRowField(series.path, "chart.series.path"),
        })),
      };
    }
    if (node.gauge) {
      node.gauge = {
        ...node.gauge,
        valuePath: rewriteFieldPath(node.gauge.valuePath, scopes, "gauge.valuePath"),
      };
    }
    if (node.sparkline) {
      const def = node.sparkline;
      node.sparkline = {
        ...def,
        categoryPath: rewriteRowField(def.categoryPath, "sparkline.categoryPath"),
        valuePath: rewriteRowField(def.valuePath, "sparkline.valuePath"),
      };
    }
    if (node.map) {
      const def = node.map;
      const resolvedRegions = resolveLegacyPath(ctx, def.regionsPath, {
        scopes: scopes
          .filter((scope) => scope.alias && scope.legacyTableKey)
          .map((scope) => ({ alias: scope.alias, tableKey: scope.legacyTableKey as string })),
        globalAliases: globalAliasMap,
        targetRootName,
        targetSourceId,
      });
      let regionsPath = def.regionsPath;
      if (resolvedRegions.kind === "table") {
        const binding = bindingForMapRegions(
          resolvedRegions.tableKey,
          plan,
          allRepeats
        );
        if (binding) {
          validateArrayBinding(binding, allRepeats, "map.regionsPath");
          regionsPath = binding;
        }
      }
      node.map = {
        ...def,
        regionsPath,
        namePath: rewriteRowField(def.namePath, "map.namePath"),
        valuePath: rewriteRowField(def.valuePath, "map.valuePath"),
        geometryPath: rewriteRowField(def.geometryPath, "map.geometryPath"),
      };
    }

    let childScopes = scopes;
    if (node.repeat) {
      const repeat = node.repeat;
      const rewritten = rewriteCollectionPath(
        repeat.collectionPath,
        scopes,
        "repeat.collectionPath"
      );
      const info = repeatByNodeId.get(node.id);
      const targetTablePath = rewritten.targetTablePath ?? info?.targetTablePath;
      const legacyTableKey = info?.legacyTableKey;
      if (info) {
        info.targetTablePath = targetTablePath;
      }
      const repeatInfo: ApplyRepeatInfo = {
        nodeId: node.id,
        alias: repeat.alias,
        legacyTableKey,
        targetTablePath,
      };
      if (!repeatByNodeId.has(node.id)) {
        repeatByNodeId.set(node.id, repeatInfo);
        allRepeats.push(repeatInfo);
      }
      childScopes =
        repeat.alias && legacyTableKey
          ? [...scopes, repeatInfo]
          : scopes;
      const nextRepeat = {
        ...repeat,
        collectionPath: rewritten.path,
      };
      if (repeat.filter) {
        nextRepeat.filter = rewriteExpr(repeat.filter, childScopes);
      }
      if (repeat.groups) {
        nextRepeat.groups = repeat.groups.map((group) => {
          const nextGroup = { ...group };
          const rewrittenKey = rewriteFieldPath(
            group.keyPath,
            childScopes,
            "group.keyPath"
          );
          nextGroup.keyPath = rewrittenKey;
          if (!groupKeyRewrites.has(group.keyPath)) {
            groupKeyRewrites.set(group.keyPath, rewrittenKey);
          }
          if (group.header) {
            rewriteNode(group.header, childScopes);
          }
          if (group.footer) {
            rewriteNode(group.footer, childScopes);
          }
          return nextGroup;
        });
      }
      node.repeat = nextRepeat;
    }
    if (node.children) {
      for (const child of node.children) {
        rewriteNode(child, childScopes);
      }
    }
    if (node.table) {
      for (const row of node.table.rows) {
        for (const cell of row.cells) {
          for (const child of cell.children) {
            rewriteNode(child, childScopes);
          }
        }
      }
    }
  };
  rewriteNode(out.document, []);

  // Totals and variables.
  for (const total of out.totals ?? []) {
    if (total.fieldPath) {
      total.fieldPath = rewriteRowField(total.fieldPath, "total.fieldPath");
    }
    if (total.resetOn) {
      total.resetOn = rewriteRowField(total.resetOn, "total.resetOn");
    }
  }
  for (const variable of out.variables ?? []) {
    if (variable.expr) {
      variable.expr = rewriteExpr(variable.expr, []);
    }
    if (variable.resetOn) {
      // Group-scope resetOn names a group keyPath; row-scope resetOn names a
      // repeat alias/collection head. Rewrite a legacy field/table root while
      // leaving a preserved repeat alias untouched.
      if (variable.scope === "group") {
        const rewrittenKey = groupKeyRewrites.get(variable.resetOn);
        if (rewrittenKey) {
          variable.resetOn = rewrittenKey;
          continue;
        }
      }
      if (variable.scope === "row") {
        const alias = allRepeats.find((repeat) => repeat.alias === variable.resetOn);
        if (alias) {
          continue;
        }
      }
      const resolved = resolveLegacyPath(ctx, variable.resetOn, {
        globalAliases: globalAliasMap,
        targetRootName,
        targetSourceId,
        rowTableKey: primaryRowTableKey,
      });
      if (resolved.kind === "field") {
        const field = fieldByLegacyKey.get(resolved.fieldKey);
        if (field) {
          const binding = bindingForRowField(field, variable.resetOn, allRepeats, plan);
          validateLeafBinding(binding, allRepeats, "variable.resetOn");
          variable.resetOn = binding;
        }
      } else if (resolved.kind === "table") {
        if (variable.scope === "row") {
          const repeat = allRepeats.find(
            (entry) => entry.legacyTableKey === resolved.tableKey && entry.alias
          );
          if (repeat?.alias) {
            variable.resetOn = repeat.alias;
          } else {
            variable.resetOn = targetRootName;
          }
        } else {
          const target = plan.tableMap[resolved.tableKey];
          if (target) {
            variable.resetOn = target;
          }
        }
      }
    }
  }

  // fields[] entries.
  const seenFieldPaths = new Set<string>();
  const nextFields: IrField[] = [];
  for (const field of out.fields ?? []) {
    let next: IrField = { ...field };
    const hadSourceBinding =
      field.sourceId !== undefined || field.modelPath !== undefined;
    if (hadSourceBinding) {
      let resolved = resolveLegacyPath(ctx, field.modelPath ?? field.path, {
        sourceId: field.sourceId,
        globalAliases: globalAliasMap,
        targetRootName,
        targetSourceId,
      });
      if (resolved.kind === "unknown") {
        const alt = resolveLegacyPath(ctx, field.path, {
          globalAliases: globalAliasMap,
          targetRootName,
          targetSourceId,
        });
        if (alt.kind === "field") {
          resolved = alt;
        }
      }
      if (resolved.kind === "unknown" && field.sourceId) {
        const table =
          ctx.tableByKey.get(field.sourceId) ??
          ctx.tables.find((entry) => entry.sourceId === field.sourceId);
        if (table) {
          const segs = splitPath(field.modelPath ?? field.path);
          const head = segs[0] ?? "";
          const rest =
            head === table.tableKey ||
            head === table.sourceId ||
            lowerTrim(head) === lowerTrim(table.rootName)
              ? segs.slice(1)
              : segs;
          const fallback = resolveFromTable(ctx, table, rest);
          if (fallback.kind === "field") {
            resolved = fallback;
          }
        }
      }
      if (resolved.kind === "field") {
        const mapped = fieldByLegacyKey.get(resolved.fieldKey);
        if (mapped) {
          const binding = bindingForFieldsEntry(mapped, field.path, allRepeats, plan);
          validateLeafBinding(binding, allRepeats, "fields[].path");
          validateLeafBinding(mapped.targetModelPath, [], "fields[].modelPath");
          next = {
            ...field,
            path: binding,
            sourceId: targetSourceId,
            modelPath: mapped.targetModelPath,
          };
        }
      }
    }
    if (seenFieldPaths.has(next.path)) {
      continue;
    }
    seenFieldPaths.add(next.path);
    nextFields.push(next);
  }
  out.fields = nextFields;

  // dataSources: replace removed legacy table sources with the target source.
  const removed = new Set(plan.removedLegacySourceIds ?? []);
  const firstRemovedIndex = (out.dataSources ?? []).findIndex((source) =>
    removed.has(source.id)
  );
  const nextSources: IrDataSource[] = [];
  let targetInserted = false;
  const hasExistingTarget = (out.dataSources ?? []).some(
    (source) => source.id === targetSourceId
  );
  const makeTargetSource = (existing?: IrDataSource): IrDataSource => {
    const base: IrDataSource = existing
      ? { ...existing }
      : {
          id: targetSourceId,
          kind: plan.targetSourceKind,
          description: plan.targetSourceDescription,
        };
    base.model = cloneJson(plan.targetModel);
    return base;
  };
  (out.dataSources ?? []).forEach((source, index) => {
    if (source.id === targetSourceId) {
      nextSources.push(makeTargetSource(source));
      targetInserted = true;
      return;
    }
    if (removed.has(source.id)) {
      if (!hasExistingTarget && !targetInserted && index === firstRemovedIndex) {
        nextSources.push(makeTargetSource());
        targetInserted = true;
      }
      return;
    }
    nextSources.push(source);
  });
  if (!targetInserted) {
    nextSources.push(makeTargetSource());
  }
  out.dataSources = nextSources;

  if (validationIssues.length > 0) {
    throw new MappingError(
      validationIssues[0].code,
      validationIssues[0].message,
      validationIssues
    );
  }
  return out;
}

// ── combined helper / persistence ────────────────────────────────────────────

export function mapReport(ir: ProjectIR, request: MappingRequest): MappingResult {
  const plan = planMapping(ir, request);
  if (!plan.ok) {
    return {
      ok: false,
      complete: false,
      plan,
      errors: plan.errors,
      warnings: plan.warnings,
    };
  }
  try {
    const applied = applyMapping(ir, plan);
    return {
      ok: true,
      complete: plan.complete,
      plan,
      ir: applied,
      errors: plan.errors,
      warnings: plan.warnings,
    };
  } catch (error) {
    if (error instanceof MappingError) {
      return {
        ok: false,
        complete: false,
        plan,
        errors: error.diagnostics.length > 0 ? error.diagnostics : plan.errors,
        warnings: plan.warnings,
      };
    }
    throw error;
  }
}

export function toSavedMapping(plan: MappingPlan): SavedMapping {
  const saved: SavedMapping = {
    version: 1,
    targetSourceId: plan.targetSourceId,
    tableMap: sortedRecord(plan.tableMap),
    fieldMap: sortedRecord(plan.fieldMap),
  };
  if (plan.targetModelId) {
    saved.targetModelId = plan.targetModelId;
  }
  return saved;
}

export function serializeMapping(value: MappingPlan | SavedMapping): string {
  const saved: SavedMapping =
    "version" in value
      ? {
          version: 1,
          targetSourceId: value.targetSourceId,
          ...(value.targetModelId ? { targetModelId: value.targetModelId } : {}),
          tableMap: sortedRecord(value.tableMap),
          fieldMap: sortedRecord(value.fieldMap),
        }
      : toSavedMapping(value);
  return `${JSON.stringify(saved, null, 2)}\n`;
}

function isStringRecord(value: unknown): value is Record<string, string> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return false;
  }
  return Object.values(value as Record<string, unknown>).every(
    (entry) => typeof entry === "string"
  );
}

export function parseMapping(text: string): SavedMapping {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    throw new MappingError(
      "mapping.invalid",
      `mapping JSON is invalid: ${(error as Error).message}`
    );
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    throw new MappingError("mapping.invalid", "mapping JSON must be an object");
  }
  const record = parsed as Record<string, unknown>;
  if (record.version !== 1) {
    throw new MappingError(
      "mapping.version",
      `unsupported mapping version ${JSON.stringify(record.version)}; expected 1`
    );
  }
  if (typeof record.targetSourceId !== "string" || !record.targetSourceId.trim()) {
    throw new MappingError(
      "mapping.invalid",
      "mapping targetSourceId must be a non-empty string"
    );
  }
  if (
    record.targetModelId !== undefined &&
    (typeof record.targetModelId !== "string" || !record.targetModelId.trim())
  ) {
    throw new MappingError(
      "mapping.invalid",
      "mapping targetModelId must be a non-empty string when present"
    );
  }
  if (!isStringRecord(record.tableMap)) {
    throw new MappingError("mapping.invalid", "mapping tableMap must be a string record");
  }
  if (!isStringRecord(record.fieldMap)) {
    throw new MappingError("mapping.invalid", "mapping fieldMap must be a string record");
  }
  const saved: SavedMapping = {
    version: 1,
    targetSourceId: record.targetSourceId,
    tableMap: { ...record.tableMap },
    fieldMap: { ...record.fieldMap },
  };
  if (typeof record.targetModelId === "string") {
    saved.targetModelId = record.targetModelId;
  }
  return saved;
}

export function applySavedMapping(
  ir: ProjectIR,
  saved: SavedMapping | string,
  targetModel?: IrDataModel
): MappingResult {
  const mapping = typeof saved === "string" ? parseMapping(saved) : saved;
  if (mapping.version !== 1) {
    throw new MappingError(
      "mapping.version",
      `unsupported mapping version ${JSON.stringify(mapping.version)}; expected 1`
    );
  }
  const model =
    targetModel ??
    (ir.dataSources ?? []).find((source) => source.id === mapping.targetSourceId)?.model;
  if (!model) {
    throw new MappingError(
      "mapping.targetModel",
      `saved mapping targets "${mapping.targetSourceId}" but no target model was supplied or attached`
    );
  }
  return mapReport(ir, {
    ir,
    targetSourceId: mapping.targetSourceId,
    targetModel: model,
    tableMap: mapping.tableMap,
    fieldMap: mapping.fieldMap,
    targetModelId: mapping.targetModelId,
  });
}
