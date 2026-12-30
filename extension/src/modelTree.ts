// The neutral data model as the designer sees it (D019 / DM3). Pure and
// `vscode`-free: the host, the sidebar provider, the canvas Fields panel and
// the tests share one implementation of the tree, the scope rules and the
// binding diagnostics.
//
// Scope rules (docs/formats/data-model.md, D019):
//  - At the root, a bindable field path is the absolute model path of a leaf
//    (`data.customer.name`); a collection is the absolute path of an array
//    (`data.lines`). Leaves below an array are only reachable through a Repeat.
//  - Inside a Repeat the item scope is addressed by the loop alias
//    (`line.sku`); root paths stay valid (`data.customer.name`).
//  - A path that crosses an array without an enclosing alias is not bindable.
//
// Diagnostics follow the shared `BindingDiagnostic` contract: schema-invalid
// bindings are errors, never silent warnings. Documents without a model are
// untouched (an empty list).
import {
  IrDataModel,
  IrDataSource,
  IrModelKind,
  IrModelNode,
  IrNode,
  ProjectIR,
  walkNodes,
} from "./ir";
import { resolveTarget } from "./canvasOps";

/** One model node as the designer tree shows it (array items are flattened
 * into the array's `children`, so the tree never invents a path segment). */
export interface ModelTreeNode {
  name: string;
  kind: IrModelKind;
  /** Absolute path in the model (`data.lines.sku`). */
  modelPath: string;
  label?: string;
  description?: string;
  nullable?: boolean;
  sourceId: string;
  children?: ModelTreeNode[];
}

/** One declared source that carries a model. */
export interface ModelSourceTree {
  id: string;
  kind: string;
  description?: string;
  root: ModelTreeNode;
}

/** One bindable path the Props picker / Fields panel offers. */
export interface ModelFieldSuggestion {
  /** Path bindable from the requested scope (alias-relative inside a repeat). */
  path: string;
  /** Absolute path in the model; absent for manual/declared compatibility entries. */
  modelPath?: string;
  sourceId?: string;
  /** Model kind; declared compatibility entries carry the field type. */
  type: IrModelKind | string;
  label?: string;
  description?: string;
  nullable?: boolean;
  /** Collections only: the deterministic default loop alias. */
  alias?: string;
}

export interface ScopedSuggestions {
  fieldPaths: string[];
  collectionPaths: string[];
  modelFields: ModelFieldSuggestion[];
  modelCollections: ModelFieldSuggestion[];
}

/** One repeat resolved against the model (outermost → innermost order). */
export interface RepeatModel {
  repeatId: string;
  alias: string;
  /** The authored collection path (alias-relative or absolute). */
  collectionPath: string;
  /** Absolute model path of the collection, when it resolves. */
  modelPath?: string;
  sourceId?: string;
}

/** The shared binding diagnostic (D019 §3): schema-invalid bindings are errors. */
export type BindingDiagnosticCode =
  | "binding.pathUnknown"
  | "binding.scopeUnknown"
  | "binding.arrayAsField"
  | "binding.objectAsField"
  | "binding.collectionUnknown"
  | "binding.collectionNotArray";

export interface BindingDiagnostic {
  code: BindingDiagnosticCode;
  severity: "error";
  nodeId?: string;
  /** IR path of the offending member (`/document/children/3/data/fieldPath`). */
  path: string;
  fieldPath?: string;
  message: string;
}

/** A Repeat the insertion plan creates (outermost → innermost). */
export interface RepeatCreation {
  /** Collection path relative to the parent scope (alias-relative when nested). */
  collectionPath: string;
  alias: string;
  /** Absolute model path of the collection. */
  modelPath: string;
}

/** The nodes an insert gesture needs, computed without mutating the IR. */
export interface ModelInsertionPlan {
  /** Slot of the first created node. */
  parentId: string | null;
  index: number | null;
  /** Repeats to create before the field (empty for a root leaf). */
  repeats: RepeatCreation[];
  /** The Field binding; absent for a collection insert. */
  fieldPath?: string;
  /** Absolute model path of the gesture target. */
  modelPath: string;
  sourceId: string;
}

export type ModelInsertionResult =
  | { ok: true; plan: ModelInsertionPlan }
  | { ok: false; reason: string };

// ── tree ─────────────────────────────────────────────────────────────────────

function toTreeNode(
  node: IrModelNode,
  parentPath: string,
  sourceId: string
): ModelTreeNode {
  const modelPath = parentPath ? `${parentPath}.${node.name}` : node.name;
  const tree: ModelTreeNode = {
    name: node.name,
    kind: node.kind,
    modelPath,
    sourceId,
  };
  if (node.label !== undefined) {
    tree.label = node.label;
  }
  if (node.description !== undefined) {
    tree.description = node.description;
  }
  if (node.nullable !== undefined) {
    tree.nullable = node.nullable;
  }
  if (node.kind === "object") {
    tree.children = (node.children ?? []).map((child) =>
      toTreeNode(child, modelPath, sourceId)
    );
  } else if (node.kind === "array" && node.item) {
    // The item shape has no path segment of its own: its members are the
    // array's children (`data.lines.sku`, never `data.lines.row.sku`).
    tree.children =
      node.item.kind === "object"
        ? (node.item.children ?? []).map((child) =>
            toTreeNode(child, modelPath, sourceId)
          )
        : [];
  }
  return tree;
}

/** Every declared source that carries a model, in document order. */
export function modelSources(ir: ProjectIR): ModelSourceTree[] {
  const out: ModelSourceTree[] = [];
  for (const source of ir.dataSources ?? []) {
    if (!source.model) {
      continue;
    }
    const tree: ModelSourceTree = {
      id: source.id,
      kind: source.kind,
      root: toTreeNode(source.model.root, "", source.id),
    };
    if (source.description !== undefined) {
      tree.description = source.description;
    }
    out.push(tree);
  }
  return out;
}

export function hasDataModel(ir: ProjectIR | undefined): boolean {
  return !!ir && (ir.dataSources ?? []).some((source) => !!source.model);
}

/** Pre-order walk of one source tree (the panel's visible order). */
export function flattenModelNodes(node: ModelTreeNode): ModelTreeNode[] {
  const out: ModelTreeNode[] = [];
  const walk = (entry: ModelTreeNode): void => {
    out.push(entry);
    for (const child of entry.children ?? []) {
      walk(child);
    }
  };
  walk(node);
  return out;
}

/** The declared source + raw model of one `dataSources[]` entry. */
export function dataSourceFor(
  ir: ProjectIR,
  sourceId: string
): IrDataSource | undefined {
  return (ir.dataSources ?? []).find((source) => source.id === sourceId);
}

// ── model path resolution ────────────────────────────────────────────────────

/**
 * Walks model segments from a starting node. Object children match exactly;
 * array segments descend into the item shape: a numeric segment selects an
 * element (consuming the segment and keeping it in the canonical path) while a
 * non-numeric segment is the D022 implicit first-row rule (descends into the
 * item without consuming the segment).
 */
function resolveModelSegments(
  start: IrModelNode,
  segments: string[]
): { node: IrModelNode; path: string } | undefined {
  let current = start;
  const canonical: string[] = [];
  let index = 0;
  while (index < segments.length) {
    const segment = segments[index];
    if (current.kind === "array") {
      if (!current.item) {
        return undefined;
      }
      if (/^\d+$/.test(segment)) {
        canonical.push(segment);
        current = current.item;
        index += 1;
        continue;
      }
      current = current.item;
      continue;
    }
    if (current.kind !== "object") {
      return undefined;
    }
    const child = (current.children ?? []).find(
      (entry) => entry.name === segment
    );
    if (!child) {
      return undefined;
    }
    canonical.push(child.name);
    current = child;
    index += 1;
  }
  return { node: current, path: canonical.join(".") };
}

/**
 * Resolves an absolute model path (`data.lines.sku` or `data.0.lines.sku`)
 * against a model and rebuilds its canonical spelling from the declared node
 * names. Name matching is exact (case-sensitive); numeric array segments are
 * preserved in the canonical path and non-numeric array segments follow D022.
 */
function resolveModelPathDetailed(
  model: IrDataModel,
  path: string
): { node: IrModelNode; modelPath: string } | undefined {
  const segments = path.split(".").filter((segment) => segment.length > 0);
  if (segments.length === 0 || segments[0] !== model.root.name) {
    return undefined;
  }
  const resolved = resolveModelSegments(model.root, segments.slice(1));
  if (!resolved) {
    return undefined;
  }
  return {
    node: resolved.node,
    modelPath: resolved.path
      ? `${model.root.name}.${resolved.path}`
      : model.root.name,
  };
}

/** Resolves an absolute model path to its declared node. */
export function resolveModelPath(
  model: IrDataModel,
  path: string
): IrModelNode | undefined {
  return resolveModelPathDetailed(model, path)?.node;
}

/** The canonical model spelling of `path`, when it resolves in `model`. */
function canonicalModelPath(
  model: IrDataModel | undefined,
  path: string
): string | undefined {
  return model ? resolveModelPathDetailed(model, path)?.modelPath : undefined;
}

/** The first source whose model resolves `path` (sources are tried in order). */
export function resolveModelPathAcrossSources(
  ir: ProjectIR,
  path: string
): { source: IrDataSource; node: IrModelNode } | undefined {
  for (const source of ir.dataSources ?? []) {
    if (!source.model) {
      continue;
    }
    const node = resolveModelPath(source.model, path);
    if (node) {
      return { source, node };
    }
  }
  return undefined;
}

// ── aliases ──────────────────────────────────────────────────────────────────

/** A deterministic singular form for a loop alias (`lines` → `line`). */
export function singularize(segment: string): string {
  const word = segment.replace(/[^A-Za-z0-9_]/g, "");
  if (!word) {
    return "item";
  }
  if (/ies$/i.test(word) && word.length > 3) {
    return `${word.slice(0, -3)}y`;
  }
  if (/(ss|us|is)$/i.test(word)) {
    return word;
  }
  if (/(ses|xes|zes|ches|shes)$/i.test(word)) {
    return word.slice(0, -2);
  }
  if (/s$/i.test(word) && word.length > 3) {
    return word.slice(0, -1);
  }
  return word;
}

/** The DM3 default loop alias: singularize the last path segment, fall back
 * to `item` when the result cannot start an identifier. */
export function defaultAlias(path: string): string {
  const segments = path.split(".");
  const last = segments[segments.length - 1] ?? "";
  const alias = singularize(last);
  return /^[A-Za-z_]/.test(alias) ? alias : "item";
}

// ── Fields panel drag payload (D019 / DM3) ──────────────────────────────────

/** The custom MIME the canvas Fields panel drags (the canvas accepts only it). */
export const MODEL_MIME = "application/x-rpt-model";

/** One dragged model node: the absolute path plus its display metadata. */
export interface ModelDragPayload {
  kind: "field" | "collection";
  /** Absolute model path (`data.lines.sku`); the canvas resolves the scope. */
  path: string;
  label?: string;
  type: string;
  sourceId?: string;
}

/** The drag payload of a tree node; objects are containers, never draggable. */
export function dragPayloadFor(node: ModelTreeNode): ModelDragPayload | undefined {
  if (node.kind === "object") {
    return undefined;
  }
  return {
    kind: node.kind === "array" ? "collection" : "field",
    path: node.modelPath,
    label: node.label,
    type: node.kind,
    sourceId: node.sourceId,
  };
}

/** Parses a drag payload defensively (a foreign drop is ignored). */
export function parseModelDragPayload(text: string): ModelDragPayload | undefined {
  try {
    const value = JSON.parse(text) as Partial<ModelDragPayload>;
    if (
      (value.kind === "field" || value.kind === "collection") &&
      typeof value.path === "string" &&
      value.path.trim() !== ""
    ) {
      return {
        kind: value.kind,
        path: value.path,
        label: typeof value.label === "string" ? value.label : undefined,
        type: typeof value.type === "string" ? value.type : "unknown",
        sourceId: typeof value.sourceId === "string" ? value.sourceId : undefined,
      };
    }
  } catch {
    // Not ours: the drop is ignored.
  }
  return undefined;
}

// ── repeat scopes ────────────────────────────────────────────────────────────

interface RepeatAncestorsOptions {
  /** Include the node itself when it is a Repeat (the insertion-point case). */
  includeSelf?: boolean;
}

/**
 * The Repeat ancestors of a node, outermost first. A table cell or a repeat
 * group band inherits the repeats that contain it.
 */
export function repeatAncestors(
  ir: ProjectIR,
  nodeId: string | null | undefined,
  options: RepeatAncestorsOptions = {}
): IrNode[] {
  if (!nodeId) {
    return [];
  }
  const walk = (node: IrNode, repeats: IrNode[]): IrNode[] | undefined => {
    if (node.id === nodeId) {
      return options.includeSelf && node.kind === "repeat"
        ? [...repeats, node]
        : repeats;
    }
    const childRepeats = node.kind === "repeat" ? [...repeats, node] : repeats;
    for (const child of node.children ?? []) {
      const found = walk(child, childRepeats);
      if (found) {
        return found;
      }
    }
    if (node.table) {
      for (const row of node.table.rows) {
        for (const cell of row.cells) {
          for (const child of cell.children) {
            const found = walk(child, childRepeats);
            if (found) {
              return found;
            }
          }
        }
      }
    }
    for (const group of node.repeat?.groups ?? []) {
      for (const band of [group.header, group.footer]) {
        if (band) {
          const found = walk(band, childRepeats);
          if (found) {
            return found;
          }
        }
      }
    }
    return undefined;
  };
  return walk(ir.document, []) ?? [];
}

interface ResolvedRepeatScope extends RepeatModel {
  alias: string;
  modelPath: string;
  sourceId: string;
}

type ModeledSource = IrDataSource & { model: IrDataModel };

function resolveRootMatch(
  source: ModeledSource,
  raw: string
): { sourceId: string; modelPath: string } {
  return {
    sourceId: source.id,
    modelPath: canonicalModelPath(source.model, raw) ?? raw,
  };
}

function resolveScopeMatch(
  ir: ProjectIR,
  scope: ResolvedRepeatScope,
  rest: string | undefined
): { sourceId: string; modelPath: string } {
  const raw =
    rest === undefined ? scope.modelPath : `${scope.modelPath}.${rest}`;
  const source = dataSourceFor(ir, scope.sourceId);
  return {
    sourceId: scope.sourceId,
    modelPath: canonicalModelPath(source?.model, raw) ?? raw,
  };
}

/**
 * Resolves a bindable path against the enclosing repeat scopes: an alias
 * prefix maps to the repeat's resolved collection path, anything else is an
 * absolute model path (head = a source's root name). Matching is exact
 * (case-sensitive) across both categories: exact aliases first, then exact
 * roots. Resolved model paths are canonicalized from the declared model names;
 * unresolved paths keep the authored spelling so diagnostics can report them.
 */
export function resolveScopedPath(
  ir: ProjectIR,
  path: string,
  scopes: RepeatModel[]
): { sourceId: string; modelPath: string } | undefined {
  const trimmed = path.trim();
  if (!trimmed) {
    return undefined;
  }
  const dot = trimmed.indexOf(".");
  const head = dot === -1 ? trimmed : trimmed.slice(0, dot);
  const rest = dot === -1 ? undefined : trimmed.slice(dot + 1);
  const orderedScopes: ResolvedRepeatScope[] = [];
  for (let index = scopes.length - 1; index >= 0; index -= 1) {
    const scope = scopes[index];
    if (scope.modelPath && scope.sourceId && scope.alias) {
      orderedScopes.push(scope as ResolvedRepeatScope);
    }
  }
  const modeledSources = (ir.dataSources ?? []).filter(
    (source): source is ModeledSource => !!source.model
  );

  // An exact alias shadows an exact root, matching the runtime's
  // innermost-scope rule.
  const exactAlias = orderedScopes.find((scope) => scope.alias === head);
  if (exactAlias) {
    return resolveScopeMatch(ir, exactAlias, rest);
  }
  const exactRoot = modeledSources.find(
    (source) => source.model.root.name === head
  );
  if (exactRoot) {
    return resolveRootMatch(exactRoot, trimmed);
  }
  return undefined;
}

/** Resolves each repeat's collection path through its own parent scope. */
export function repeatModels(ir: ProjectIR, repeats: IrNode[]): RepeatModel[] {
  const out: RepeatModel[] = [];
  for (const repeat of repeats) {
    const collectionPath = repeat.repeat?.collectionPath?.trim() ?? "";
    const alias = repeat.repeat?.alias?.trim() ?? "";
    const resolved = collectionPath
      ? resolveScopedPath(ir, collectionPath, out)
      : undefined;
    const entry: RepeatModel = {
      repeatId: repeat.id,
      alias,
      collectionPath,
    };
    if (resolved) {
      entry.modelPath = resolved.modelPath;
      entry.sourceId = resolved.sourceId;
    }
    out.push(entry);
  }
  return out;
}

/** The model of one repeat node (its collection), when it resolves. */
export function repeatModel(
  ir: ProjectIR,
  repeatId: string
): RepeatModel | undefined {
  const repeats = repeatAncestors(ir, repeatId, { includeSelf: true });
  const models = repeatModels(ir, repeats);
  return models[models.length - 1];
}

/** The alias-relative path of a model leaf inside one repeat, or undefined
 * when the leaf does not belong to that repeat's collection. */
export function relativePathInRepeat(
  ir: ProjectIR,
  repeatId: string,
  modelPath: string
): string | undefined {
  const model = repeatModel(ir, repeatId);
  if (!model?.modelPath || !model.alias) {
    return undefined;
  }
  const source = model.sourceId ? dataSourceFor(ir, model.sourceId) : undefined;
  const canonical = canonicalModelPath(source?.model, modelPath);
  const target = canonical ?? modelPath;
  if (target === model.modelPath) {
    return undefined;
  }
  if (!target.startsWith(`${model.modelPath}.`)) {
    return undefined;
  }
  return `${model.alias}.${target.slice(model.modelPath.length + 1)}`;
}

// ── scoped suggestions ───────────────────────────────────────────────────────

interface Collector {
  fields: ModelFieldSuggestion[];
  collections: ModelFieldSuggestion[];
  seenFields: Set<string>;
  seenCollections: Set<string>;
}

function pushField(collector: Collector, suggestion: ModelFieldSuggestion): void {
  if (collector.seenFields.has(suggestion.path)) {
    return;
  }
  collector.seenFields.add(suggestion.path);
  collector.fields.push(suggestion);
}

function pushCollection(
  collector: Collector,
  suggestion: ModelFieldSuggestion
): void {
  if (collector.seenCollections.has(suggestion.path)) {
    return;
  }
  collector.seenCollections.add(suggestion.path);
  collector.collections.push(suggestion);
}

function collectMembers(
  node: IrModelNode,
  prefix: string,
  modelPrefix: string,
  source: IrDataSource,
  collector: Collector
): void {
  for (const child of node.children ?? []) {
    const path = prefix ? `${prefix}.${child.name}` : child.name;
    const modelPath = `${modelPrefix}.${child.name}`;
    if (child.kind === "array") {
      pushCollection(collector, {
        path,
        modelPath,
        sourceId: source.id,
        type: "array",
        label: child.label,
        description: child.description,
        alias: defaultAlias(child.name),
      });
    } else if (child.kind === "object") {
      collectMembers(child, path, modelPath, source, collector);
    } else {
      pushField(collector, {
        path,
        modelPath,
        sourceId: source.id,
        type: child.kind,
        label: child.label,
        description: child.description,
        nullable: child.nullable,
      });
    }
  }
}

/**
 * The bindable paths in one scope: the model leaves and collections, plus the
 * declared/manual paths the document already uses (compatibility with
 * model-less documents and hand-written fields).
 */
export function scopedSuggestions(
  ir: ProjectIR,
  nodeId?: string | null
): ScopedSuggestions {
  const collector: Collector = {
    fields: [],
    collections: [],
    seenFields: new Set(),
    seenCollections: new Set(),
  };
  const sources = modelSources(ir);
  const scopes = nodeId
    ? repeatModels(ir, repeatAncestors(ir, nodeId))
    : [];

  for (const tree of sources) {
    const source = dataSourceFor(ir, tree.id);
    if (!source?.model) {
      continue;
    }
    // Inside repeats: alias-relative members of every enclosing scope, the
    // innermost first (the runtime resolves any enclosing alias).
    for (let index = scopes.length - 1; index >= 0; index -= 1) {
      const scope = scopes[index];
      if (scope.sourceId !== source.id || !scope.modelPath || !scope.alias) {
        continue;
      }
      const scopeNode = resolveModelPath(source.model, scope.modelPath);
      if (!scopeNode) {
        continue;
      }
      const base = scopeNode.kind === "array" ? scopeNode.item : scopeNode;
      if (base?.kind === "object") {
        collectMembers(base, scope.alias, scope.modelPath, source, collector);
      } else if (base && base.kind !== "array") {
        // A repeat over a scalar array: the row itself is the field value.
        pushField(collector, {
          path: scope.alias,
          modelPath: scope.modelPath,
          sourceId: source.id,
          type: base.kind,
          label: base.label,
          description: base.description,
          nullable: base.nullable,
        });
      }
    }
    // Root members are always reachable: the bindable path is the absolute
    // model path (`data.customer.name`), never a bare segment.
    const root = source.model.root;
    if (root.kind === "object") {
      collectMembers(root, root.name, root.name, source, collector);
    } else if (root.kind === "array") {
      pushCollection(collector, {
        path: root.name,
        modelPath: root.name,
        sourceId: source.id,
        type: "array",
        label: root.label,
        description: root.description,
        alias: defaultAlias(root.name),
      });
    } else {
      pushField(collector, {
        path: root.name,
        modelPath: root.name,
        sourceId: source.id,
        type: root.kind,
        label: root.label,
        description: root.description,
        nullable: root.nullable,
      });
    }
  }

  // Compatibility: declared fields keep their authored type/label; paths the
  // document already binds stay offered even without a declaration. These are
  // plain strings for the datalist fallback, never rich model entries.
  const manualFields = new Set<string>(collector.fields.map((entry) => entry.path));
  const manualCollections = new Set<string>(
    collector.collections.map((entry) => entry.path)
  );
  const addManual = (path: string): void => {
    const trimmed = path.trim();
    if (trimmed) {
      manualFields.add(trimmed);
    }
  };
  for (const field of ir.fields ?? []) {
    addManual(field.path);
  }
  if (ir.document) {
    walkNodes(ir, (node) => {
      if (node.data?.fieldPath) {
        addManual(node.data.fieldPath);
      }
      if (node.condition?.fieldPath) {
        addManual(node.condition.fieldPath);
      }
      const collection = node.repeat?.collectionPath?.trim();
      if (collection) {
        manualCollections.add(collection);
      }
    });
  }

  const sorted = (values: Iterable<string>): string[] =>
    [...new Set(values)].sort((a, b) => a.localeCompare(b));

  return {
    fieldPaths: sorted(manualFields),
    collectionPaths: sorted(manualCollections),
    modelFields: collector.fields,
    modelCollections: collector.collections,
  };
}

// ── binding diagnostics ──────────────────────────────────────────────────────

function diagnostic(
  code: BindingDiagnosticCode,
  message: string,
  path: string,
  fieldPath: string,
  nodeId?: string
): BindingDiagnostic {
  const entry: BindingDiagnostic = {
    code,
    severity: "error",
    path,
    fieldPath,
    message,
  };
  if (nodeId !== undefined) {
    entry.nodeId = nodeId;
  }
  return entry;
}

/** The row shape of a repeat scope (its collection array item), when known. */
function rowItemNode(ir: ProjectIR, scope: RepeatModel | undefined): IrModelNode | undefined {
  if (!scope?.sourceId || !scope.modelPath) {
    return undefined;
  }
  const model = dataSourceFor(ir, scope.sourceId)?.model;
  if (!model) {
    return undefined;
  }
  const array = resolveModelPath(model, scope.modelPath);
  if (!array || array.kind !== "array" || !array.item) {
    return undefined;
  }
  return array.item;
}

/** Resolve a row-relative path (bare key or nested member) against one row. */
function resolveRowRelativeNode(
  ir: ProjectIR,
  scope: RepeatModel | undefined,
  path: string
): IrModelNode | undefined {
  const item = rowItemNode(ir, scope);
  if (!item) {
    return undefined;
  }
  const segments = path.split(".").filter((segment) => segment.length > 0);
  if (segments.length === 0) {
    return undefined;
  }
  return resolveModelSegments(item, segments)?.node;
}

/**
 * Every binding that does not resolve in the declared model, as errors. Runs
 * only when at least one source carries a model: documents without a model
 * keep their existing behaviour.
 */
export function bindingDiagnostics(ir: ProjectIR): BindingDiagnostic[] {
  if (!hasDataModel(ir)) {
    return [];
  }
  const out: BindingDiagnostic[] = [];

  const isNonModelPath = (fieldPath: string): boolean => {
    const first = fieldPath[0];
    return first === "?" || first === "@";
  };
  const firstSegment = (path: string): string => path.split(".")[0] ?? "";

  const documentRepeats: IrNode[] = [];
  walkNodes(ir, (node) => {
    if (node.kind === "repeat") {
      documentRepeats.push(node);
    }
  });
  const documentRepeatModels = documentRepeats.map((node) => {
    const models = repeatModels(
      ir,
      repeatAncestors(ir, node.id, { includeSelf: true })
    );
    return models[models.length - 1];
  });
  const allRepeatScopes = documentRepeatModels.filter(
    (scope): scope is RepeatModel => scope !== undefined
  );
  const findRowSource = (head: string): RepeatModel | undefined => {
    const trimmed = head.trim();
    if (trimmed) {
      const byAlias = documentRepeats.findIndex((node) => {
        const alias = node.repeat?.alias?.trim() ?? "";
        return alias.length > 0 && alias === trimmed;
      });
      if (byAlias >= 0) {
        return documentRepeatModels[byAlias];
      }
      const byCollection = documentRepeats.findIndex((node) => {
        const collection = node.repeat?.collectionPath?.split(".")[0] ?? "";
        return collection.length > 0 && collection === trimmed;
      });
      if (byCollection >= 0) {
        return documentRepeatModels[byCollection];
      }
    }
    const primary = documentRepeats.findIndex((node) => !node.role);
    return primary >= 0 ? documentRepeatModels[primary] : undefined;
  };

  const reportUnresolvedHead = (
    fieldPath: string,
    nodeId: string | undefined,
    path: string,
    scopes: RepeatModel[]
  ): void => {
    const head = firstSegment(fieldPath);
    const isRoot = (ir.dataSources ?? []).some(
      (source) => source.model?.root.name === head
    );
    const code: BindingDiagnosticCode =
      !isRoot && scopes.length > 0
        ? "binding.scopeUnknown"
        : "binding.pathUnknown";
    out.push(
      diagnostic(
        code,
        code === "binding.scopeUnknown"
          ? `binding "${fieldPath}" is not reachable from this repeat scope`
          : `binding "${fieldPath}" does not resolve in the data model`,
        path,
        fieldPath,
        nodeId
      )
    );
  };

  const checkPath = (
    raw: string,
    nodeId: string | undefined,
    path: string,
    scopes: RepeatModel[],
    options: {
      rowSource?: RepeatModel;
      allowArray?: boolean;
      allowAny?: boolean;
    } = {}
  ): void => {
    const fieldPath = raw.trim();
    if (!fieldPath || isNonModelPath(fieldPath)) {
      return;
    }
    const resolved = resolveScopedPath(ir, fieldPath, scopes);
    let node: IrModelNode | undefined;
    if (resolved) {
      const source = dataSourceFor(ir, resolved.sourceId);
      node = source?.model
        ? resolveModelPath(source.model, resolved.modelPath)
        : undefined;
    } else if (options.rowSource) {
      node = resolveRowRelativeNode(ir, options.rowSource, fieldPath);
    }
    if (!node) {
      if (resolved) {
        out.push(
          diagnostic(
            "binding.pathUnknown",
            `binding "${fieldPath}" does not resolve in the data model`,
            path,
            fieldPath,
            nodeId
          )
        );
      } else {
        reportUnresolvedHead(fieldPath, nodeId, path, scopes);
      }
      return;
    }
    if (options.allowAny) {
      return;
    }
    if (node.kind === "array") {
      if (!options.allowArray) {
        out.push(
          diagnostic(
            "binding.arrayAsField",
            `binding "${fieldPath}" resolves to an array; bind it with a Repeat`,
            path,
            fieldPath,
            nodeId
          )
        );
      }
    } else if (node.kind === "object") {
      out.push(
        diagnostic(
          "binding.objectAsField",
          `binding "${fieldPath}" resolves to an object; bind a leaf field`,
          path,
          fieldPath,
          nodeId
        )
      );
    }
  };

  const checkCollection = (
    raw: string,
    nodeId: string,
    path: string,
    scopes: RepeatModel[],
    label = "repeat collection"
  ): void => {
    const collectionPath = raw.trim();
    if (!collectionPath || isNonModelPath(collectionPath)) {
      return;
    }
    const resolved = resolveScopedPath(ir, collectionPath, scopes);
    const source = resolved ? dataSourceFor(ir, resolved.sourceId) : undefined;
    const node =
      source?.model && resolved
        ? resolveModelPath(source.model, resolved.modelPath)
        : undefined;
    if (!node) {
      out.push(
        diagnostic(
          "binding.collectionUnknown",
          `${label} "${collectionPath}" does not resolve in the data model`,
          path,
          collectionPath,
          nodeId
        )
      );
      return;
    }
    if (node.kind !== "array") {
      out.push(
        diagnostic(
          "binding.collectionNotArray",
          `${label} "${collectionPath}" is not an array`,
          path,
          collectionPath,
          nodeId
        )
      );
    }
  };

  const walk = (node: IrNode, path: string, repeats: IrNode[]): void => {
    const scopes = repeatModels(ir, repeats);
    if (node.data?.fieldPath) {
      checkPath(node.data.fieldPath, node.id, `${path}/data/fieldPath`, scopes);
    }
    if (node.condition?.fieldPath) {
      checkPath(
        node.condition.fieldPath,
        node.id,
        `${path}/condition/fieldPath`,
        scopes
      );
    }
    if (node.runs) {
      node.runs.forEach((run, runIndex) => {
        if (run.fieldPath) {
          checkPath(
            run.fieldPath,
            node.id,
            `${path}/runs/${runIndex}/fieldPath`,
            scopes
          );
        }
      });
    }
    if (node.image?.path) {
      checkPath(node.image.path, node.id, `${path}/image/path`, scopes);
    }
    if (node.repeat?.collectionPath) {
      checkCollection(
        node.repeat.collectionPath,
        node.id,
        `${path}/repeat/collectionPath`,
        scopes
      );
    }
    if (node.crosstab) {
      const def = node.crosstab;
      const source = findRowSource(firstSegment(def.measurePath));
      const rowScopes = source ? [source] : [];
      checkPath(
        def.rowKeyPath,
        node.id,
        `${path}/crosstab/rowKeyPath`,
        rowScopes,
        { rowSource: source }
      );
      checkPath(
        def.colKeyPath,
        node.id,
        `${path}/crosstab/colKeyPath`,
        rowScopes,
        { rowSource: source }
      );
      if (def.measurePath) {
        checkPath(
          def.measurePath,
          node.id,
          `${path}/crosstab/measurePath`,
          rowScopes,
          { rowSource: source }
        );
      }
      def.rowKeys?.slice(1).forEach((level, offset) => {
        checkPath(
          level,
          node.id,
          `${path}/crosstab/rowKeys/${offset + 1}`,
          rowScopes,
          { rowSource: source }
        );
      });
      def.colKeys?.slice(1).forEach((level, offset) => {
        checkPath(
          level,
          node.id,
          `${path}/crosstab/colKeys/${offset + 1}`,
          rowScopes,
          { rowSource: source }
        );
      });
    }
    if (node.chart && !node.chart.empty) {
      const def = node.chart;
      const source = findRowSource(firstSegment(def.categoryPath));
      const rowScopes = source ? [source] : [];
      checkPath(
        def.categoryPath,
        node.id,
        `${path}/chart/categoryPath`,
        rowScopes,
        { rowSource: source }
      );
      def.series.forEach((series, index) => {
        checkPath(
          series.path,
          node.id,
          `${path}/chart/series/${index}/path`,
          rowScopes,
          { rowSource: source }
        );
      });
    }
    if (node.gauge) {
      checkPath(
        node.gauge.valuePath,
        node.id,
        `${path}/gauge/valuePath`,
        scopes
      );
    }
    if (node.sparkline) {
      const def = node.sparkline;
      const source = findRowSource(firstSegment(def.categoryPath));
      const rowScopes = source ? [source] : [];
      checkPath(
        def.categoryPath,
        node.id,
        `${path}/sparkline/categoryPath`,
        rowScopes,
        { rowSource: source }
      );
      checkPath(
        def.valuePath,
        node.id,
        `${path}/sparkline/valuePath`,
        rowScopes,
        { rowSource: source }
      );
    }
    if (node.map) {
      const def = node.map;
      const source = findRowSource(firstSegment(def.regionsPath));
      const rowScopes = source ? [source] : [];
      checkCollection(
        def.regionsPath,
        node.id,
        `${path}/map/regionsPath`,
        allRepeatScopes,
        "map regions path"
      );
      checkPath(def.namePath, node.id, `${path}/map/namePath`, rowScopes, {
        rowSource: source,
      });
      checkPath(def.valuePath, node.id, `${path}/map/valuePath`, rowScopes, {
        rowSource: source,
      });
      checkPath(
        def.geometryPath,
        node.id,
        `${path}/map/geometryPath`,
        rowScopes,
        { rowSource: source, allowAny: true }
      );
    }
    const childRepeats = node.kind === "repeat" ? [...repeats, node] : repeats;
    const childScopes =
      node.kind === "repeat" ? repeatModels(ir, childRepeats) : scopes;
    (node.children ?? []).forEach((child, index) => {
      walk(child, `${path}/children/${index}`, childRepeats);
    });
    if (node.table) {
      node.table.rows.forEach((row, rowIndex) => {
        row.cells.forEach((cell, cellIndex) => {
          cell.children.forEach((child, childIndex) => {
            walk(
              child,
              `${path}/table/rows/${rowIndex}/cells/${cellIndex}/children/${childIndex}`,
              childRepeats
            );
          });
        });
      });
    }
    for (const [groupIndex, group] of (node.repeat?.groups ?? []).entries()) {
      const repeatScope = childScopes[childScopes.length - 1];
      checkPath(
        group.keyPath,
        node.id,
        `${path}/repeat/groups/${groupIndex}/keyPath`,
        childScopes,
        { rowSource: repeatScope }
      );
      for (const [bandName, band] of [
        ["header", group.header],
        ["footer", group.footer],
      ] as const) {
        if (band) {
          walk(band, `${path}/repeat/groups/${groupIndex}/${bandName}`, childRepeats);
        }
      }
    }
  };

  (ir.document.children ?? []).forEach((child, index) => {
    walk(child, `/document/children/${index}`, []);
  });
  // Totals resolve against their row source (alias/collection head, else the
  // primary repeat); bare row-relative keys fall back to the row shape.
  (ir.totals ?? []).forEach((total, index) => {
    const source = findRowSource(firstSegment(total.fieldPath));
    const rowScopes = source ? [source] : [];
    const allowArray =
      total.kind === "count" ||
      total.kind === "countDistinct" ||
      total.kind === "rowNumber";
    checkPath(
      total.fieldPath,
      undefined,
      `/totals/${index}/fieldPath`,
      rowScopes,
      { rowSource: source, allowArray }
    );
    if (total.resetOn) {
      checkPath(
        total.resetOn,
        undefined,
        `/totals/${index}/resetOn`,
        rowScopes,
        { rowSource: source }
      );
    }
  });

  return out.sort(
    (a, b) => a.path.localeCompare(b.path) || a.code.localeCompare(b.code)
  );
}

// ── insertion plans ──────────────────────────────────────────────────────────

/** The absolute array paths crossed on the way to `path`, outermost first. */
function arrayChain(model: IrDataModel, path: string): string[] {
  const segments = path.split(".").filter((segment) => segment.length > 0);
  const chain: string[] = [];
  if (segments.length === 0) {
    return chain;
  }
  let current = model.root;
  let currentPath = model.root.name;
  if (current.kind === "array") {
    chain.push(currentPath);
  }
  for (let index = 1; index < segments.length; index += 1) {
    if (current.kind === "array") {
      if (!current.item) {
        break;
      }
      current = current.item;
    }
    if (current.kind !== "object") {
      break;
    }
    const child = (current.children ?? []).find(
      (entry) => entry.name === segments[index]
    );
    if (!child) {
      break;
    }
    current = child;
    currentPath = `${currentPath}.${child.name}`;
    if (child.kind === "array") {
      chain.push(currentPath);
    }
  }
  return chain;
}

export interface ModelInsertionOptions {
  /** The canvas selection: its repeat scope is reused when it matches. */
  nodeId?: string | null;
  /** An explicit drop slot (the canvas drop gesture); overrides the target. */
  slot?: { parentId: string | null; index: number | null };
}

/**
 * Plans the nodes one model insert gesture needs: a Field bound at the target
 * scope, creating the missing Repeat containers (outermost first) when the
 * leaf lives below an array. Pure: the host applies the plan as one edit.
 */
export function planModelInsertion(
  ir: ProjectIR,
  modelPath: string,
  kind: "field" | "collection",
  options: ModelInsertionOptions = {}
): ModelInsertionResult {
  const path = modelPath.trim();
  const target = resolveModelPathAcrossSources(ir, path);
  if (!target) {
    return {
      ok: false,
      reason: `"${modelPath}" does not resolve in the data model`,
    };
  }
  if (kind === "collection" && target.node.kind !== "array") {
    return {
      ok: false,
      reason: `"${modelPath}" is not an array; only an array can back a Repeat`,
    };
  }
  if (kind === "field" && (target.node.kind === "array" || target.node.kind === "object")) {
    return {
      ok: false,
      reason: `"${modelPath}" is not a leaf; bind a leaf field`,
    };
  }
  const model = target.source.model as IrDataModel;
  const chain = arrayChain(model, path);
  const scopeRepeats = options.slot
    ? repeatAncestors(ir, options.slot.parentId, { includeSelf: true })
    : repeatAncestors(ir, options.nodeId ?? null);
  const scopeModels = repeatModels(ir, scopeRepeats);

  let reuse = 0;
  while (
    reuse < chain.length &&
    reuse < scopeModels.length &&
    scopeModels[reuse].sourceId === target.source.id &&
    scopeModels[reuse].modelPath === chain[reuse]
  ) {
    reuse += 1;
  }

  const baseSlot =
    options.slot ?? resolveTarget(ir, options.nodeId ?? null);
  let parentId = reuse > 0 ? scopeModels[reuse - 1].repeatId : baseSlot.parentId;
  const index = reuse > 0 ? null : baseSlot.index;

  const repeats: RepeatCreation[] = [];
  let parentAlias = reuse > 0 ? scopeModels[reuse - 1].alias : "";
  let parentModelPath = reuse > 0 ? scopeModels[reuse - 1].modelPath ?? "" : "";
  for (let cursor = reuse; cursor < chain.length; cursor += 1) {
    const absolute = chain[cursor];
    const collectionPath =
      parentAlias && parentModelPath && absolute.startsWith(`${parentModelPath}.`)
        ? `${parentAlias}.${absolute.slice(parentModelPath.length + 1)}`
        : absolute;
    const alias = defaultAlias(absolute);
    repeats.push({ collectionPath, alias, modelPath: absolute });
    parentAlias = alias;
    parentModelPath = absolute;
  }

  let fieldPath: string | undefined;
  if (kind === "field") {
    fieldPath =
      parentAlias &&
      parentModelPath &&
      path.startsWith(`${parentModelPath}.`)
        ? `${parentAlias}.${path.slice(parentModelPath.length + 1)}`
        : path;
  }

  const plan: ModelInsertionPlan = {
    parentId,
    index,
    repeats,
    modelPath: path,
    sourceId: target.source.id,
  };
  if (fieldPath !== undefined) {
    plan.fieldPath = fieldPath;
  }
  return { ok: true, plan };
}

/** The bindable path of a model leaf in the selection's scope, or undefined
 * when the leaf needs a Repeat the selection does not provide. */
export function relativePathInScope(
  ir: ProjectIR,
  nodeId: string | null,
  modelPath: string
): string | undefined {
  const result = planModelInsertion(ir, modelPath, "field", { nodeId });
  if (!result.ok || result.plan.repeats.length > 0) {
    return undefined;
  }
  return result.plan.fieldPath;
}
