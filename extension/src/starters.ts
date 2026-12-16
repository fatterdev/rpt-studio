// Starter wizard IR builders (D020 / WP35). Pure: the model projection is the
// shared `modelFields` code (D019 / DM3), the sample is injected (the host
// passes `model_sample_data`), and no UI/vscode type is imported.
//
// Layout rules (plan Appendix A):
// - a root object → a title + one Field per leaf (absolute paths);
// - a root array of objects → heading + Repeat + a one-row data Table, with a
//   static header Table *outside* the repeat (cells are leaves; a repeat can
//   never live inside a cell);
// - nested arrays are collections, not fields: the first level is generated and
//   deeper levels are declared in `notes` for the Data view;
// - no invented values: the sample is the caller's file or the model sample.
import {
  IrDataModel,
  IrFieldType,
  IrModelNode,
  IrNode,
  IrPageSize,
  ProjectIR,
  blankIr,
  pageContentSizeMm,
  syncRootFrameToPage,
} from "./ir";
import { declareModelFields, modelFieldType } from "./modelFields";
import { defaultAlias } from "./modelTree";

export type StarterKind = "blank" | "sample" | "model" | "template";

export interface StarterDefaults {
  pageSize?: IrPageSize;
  margins?: { top: number; right: number; bottom: number; left: number };
  grid?: number;
}

export interface StarterModel {
  sourceId: string;
  kind: string;
  model: IrDataModel;
}

export interface BuildStarterInput {
  kind: StarterKind;
  title: string;
  defaults?: StarterDefaults;
  model?: StarterModel;
  /** The user's sample (the file they picked), when it is data. */
  sample?: unknown;
  /** The template fixture (kind `template`). */
  template?: ProjectIR;
  /** Deterministic model sample; the host passes `model_sample_data`. */
  modelSample?: (ir: ProjectIR) => unknown;
}

export interface StarterResult {
  ir: ProjectIR;
  sampleData?: unknown;
  /** Explicit notes for the parts the wizard did not generate. */
  notes: string[];
}

function humanize(name: string): string {
  return name
    .replace(/^[@#]/, "")
    .replace(/[_-]+/g, " ")
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^./, (char) => char.toUpperCase());
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function applyDefaults(ir: ProjectIR, defaults: StarterDefaults | undefined): void {
  if (!defaults) {
    return;
  }
  if (defaults.pageSize) {
    ir.pageSetup.size = defaults.pageSize;
  }
  if (defaults.margins) {
    ir.pageSetup.margins = { ...defaults.margins };
  }
  if (defaults.grid) {
    // The page grid is positioned-only (v2 invariant); flow documents ignore it.
    if (ir.layout === "positioned") {
      ir.pageSetup.grid = { columns: defaults.grid };
    }
  }
}

/** A flow document with a title and an empty body section. */
function flowBase(title: string, defaults: StarterDefaults | undefined): ProjectIR {
  const ir = blankIr();
  ir.layout = "flow";
  ir.meta.name = title;
  delete ir.document.frame;
  delete ir.pageSetup.grid;
  ir.document.children = [
    { id: "section-1", kind: "section", children: [] },
  ];
  applyDefaults(ir, defaults);
  return ir;
}

interface Ids {
  next(prefix: string): string;
}

function ids(): Ids {
  const used = new Set<string>();
  return {
    next(prefix: string): string {
      const base = prefix
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "")
        .slice(0, 48) || "node";
      let candidate = base;
      let counter = 2;
      while (used.has(candidate)) {
        candidate = `${base}-${counter}`;
        counter += 1;
      }
      used.add(candidate);
      return candidate;
    },
  };
}

function body(ir: ProjectIR): IrNode[] {
  return ir.document.children ?? (ir.document.children = []);
}

function addText(ir: ProjectIR, id: Ids, text: string, bold = false): IrNode {
  const node: IrNode = {
    id: id.next(`text-${text}`),
    kind: "text",
    text,
    ...(bold ? { styleHints: { bold: true } } : {}),
  };
  body(ir).push(node);
  return node;
}

function addField(
  ir: ProjectIR,
  id: Ids,
  fieldPath: string,
  _type: IrFieldType,
  label?: string
): IrNode {
  const node: IrNode = {
    id: id.next(`field-${fieldPath}`),
    kind: "field",
    data: { fieldPath },
    ...(label ? { label } : {}),
  };
  body(ir).push(node);
  return node;
}

interface TableColumn {
  label: string;
  fieldPath: string;
}

function tableColumns(ir: ProjectIR, count: number): number[] {
  const content = pageContentSizeMm(ir.pageSetup);
  return Array.from({ length: count }, () => round3(content.width / count));
}

function headerTable(ir: ProjectIR, id: Ids, columns: TableColumn[], key: string): IrNode {
  const node: IrNode = {
    id: id.next(`table-${key}-header`),
    kind: "table",
    table: {
      columns: tableColumns(ir, columns.length),
      rows: [
        {
          cells: columns.map((column) => ({
            children: [
              {
                id: id.next(`cell-${key}-${column.label}`),
                kind: "text",
                text: column.label,
                styleHints: { bold: true },
              },
            ],
          })),
        },
      ],
    },
  };
  body(ir).push(node);
  return node;
}

function dataTable(ir: ProjectIR, id: Ids, columns: TableColumn[], key: string): IrNode {
  const node: IrNode = {
    id: id.next(`table-${key}-row`),
    kind: "table",
    table: {
      columns: tableColumns(ir, columns.length),
      rows: [
        {
          cells: columns.map((column) => ({
            children: [
              {
                id: id.next(`cell-${key}-${column.fieldPath}`),
                kind: "field",
                data: { fieldPath: column.fieldPath },
              },
            ],
          })),
        },
      ],
    },
  };
  return node;
}

/** The item leaves of an array item object (relative dotted paths; nested
 * arrays stop — they are collections, not table cells). */
function itemLeaves(
  item: IrModelNode | undefined
): { path: string; kind: IrModelNode["kind"]; label?: string }[] {
  if (!item || item.kind !== "object") {
    return [];
  }
  const leaves: { path: string; kind: IrModelNode["kind"]; label?: string }[] = [];
  const walk = (node: IrModelNode, prefix: string[]): void => {
    if (node.kind === "array") {
      return; // a nested collection, not a table cell
    }
    if (node.kind === "object") {
      for (const child of node.children ?? []) {
        walk(child, [...prefix, child.name]);
      }
      return;
    }
    leaves.push({
      path: [...prefix, node.name].join("."),
      kind: node.kind,
      label: node.label,
    });
  };
  for (const child of item.children ?? []) {
    walk(child, []);
  }
  return leaves;
}

function hasNestedArray(item: IrModelNode | undefined): boolean {
  if (!item) {
    return false;
  }
  if (item.kind === "array") {
    return true;
  }
  if (item.kind === "object") {
    return (item.children ?? []).some((child) => child.kind === "array");
  }
  return false;
}

/**
 * Adds one collection: heading + a static header Table + a Repeat containing
 * the one-row data Table (object items), or a heading + an empty Repeat with a
 * note (scalar items — the model has no leaf path for the value).
 */
function addCollection(
  ir: ProjectIR,
  id: Ids,
  collectionPath: string,
  item: IrModelNode | undefined,
  notes: string[]
): void {
  const name = collectionPath.split(".").pop() ?? collectionPath;
  addText(ir, id, humanize(name), true);
  const alias = defaultAlias(name);
  if (!item || item.kind !== "object") {
    const repeat: IrNode = {
      id: id.next(`repeat-${name}`),
      kind: "repeat",
      repeat: { collectionPath, alias },
      children: [],
    };
    body(ir).push(repeat);
    notes.push(
      `Collection "${collectionPath}" is a list of values: the Repeat is ready, but the model has no leaf path for the value itself. Bind a Field inside it from the Data view.`
    );
    return;
  }
  const leaves = itemLeaves(item);
  if (leaves.length === 0) {
    notes.push(
      `Collection "${collectionPath}" has no scalar members; the Repeat was not generated.`
    );
    return;
  }
  const columns: TableColumn[] = leaves.map((leaf) => ({
    label: leaf.label ?? humanize(leaf.path.split(".").pop() ?? leaf.path),
    fieldPath: `${alias}.${leaf.path}`,
  }));
  headerTable(ir, id, columns, name);
  const repeat: IrNode = {
    id: id.next(`repeat-${name}`),
    kind: "repeat",
    repeat: { collectionPath, alias },
    children: [dataTable(ir, id, columns, name)],
  };
  body(ir).push(repeat);
  if (hasNestedArray(item)) {
    notes.push(
      `Collection "${collectionPath}" has nested arrays; the first level is generated. Bind the nested collection as a Repeat inside the row in the Data view.`
    );
  }
}

/** Adds the members of an object root (leaves as Fields, direct arrays as
 * collections). */
function addObjectMembers(
  ir: ProjectIR,
  id: Ids,
  root: IrModelNode,
  prefix: string,
  notes: string[]
): void {
  for (const child of root.children ?? []) {
    const path = `${prefix}.${child.name}`;
    if (child.kind === "array") {
      addCollection(ir, id, path, child.item, notes);
    } else if (child.kind === "object") {
      addObjectMembers(ir, id, child, path, notes);
    } else {
      addField(ir, id, path, modelFieldType(child.kind), child.label);
    }
  }
}

function starterFromModel(input: BuildStarterInput): StarterResult {
  const model = input.model;
  if (!model) {
    throw new Error("a model starter needs a model");
  }
  const ir = flowBase(input.title, input.defaults);
  const id = ids();
  addText(ir, id, input.title, true);
  ir.dataSources.push({
    id: model.sourceId,
    kind: model.kind,
    model: model.model,
  });
  declareModelFields(ir, model.sourceId, model.model);
  const notes: string[] = [];
  const root = model.model.root;
  if (root.kind === "array") {
    addCollection(ir, id, root.name, root.item, notes);
  } else if (root.kind === "object") {
    addObjectMembers(ir, id, root, root.name, notes);
  } else {
    addField(ir, id, root.name, modelFieldType(root.kind), root.label);
  }
  const sampleData =
    input.sample !== undefined
      ? input.sample
      : input.modelSample
        ? input.modelSample(ir)
        : undefined;
  return { ir, sampleData, notes };
}

/** The starter entry point. `template` is cloned; the caller validates/writes. */
export function buildStarter(input: BuildStarterInput): StarterResult {
  switch (input.kind) {
    case "blank": {
      const ir = blankIr();
      ir.meta.name = input.title;
      const previous = pageContentSizeMm(ir.pageSetup);
      applyDefaults(ir, input.defaults);
      syncRootFrameToPage(ir, previous);
      return { ir, notes: [] };
    }
    case "template": {
      if (!input.template) {
        throw new Error("a template starter needs a template document");
      }
      const ir = structuredClone(input.template) as ProjectIR;
      ir.meta.name = input.title;
      return { ir, notes: [] };
    }
    case "sample":
    case "model":
      return starterFromModel(input);
  }
}
