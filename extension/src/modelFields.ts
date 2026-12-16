// The model → `fields[]` projection shared by the MCP `import_data_model`
// tool and the starter wizard (D019 / DM3, D020 / WP35). Pure apart from the
// deterministic `model_sample_data` call (the wasm facade): the host and the
// MCP server both initialize `importWasm` before use.
import {
  IrDataModel,
  IrFieldType,
  IrModelKind,
  IrModelNode,
  ProjectIR,
} from "./ir";
import { defaultAlias } from "./modelTree";
import { importWasm } from "./importers/wasm";

/** The alias rule shared with the importers (`rpt-import-core::util`). */
export function sanitizeAlias(value: string): string {
  const out = value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return out.length > 0 ? out : "item";
}

/** The IR field type of one model leaf (`string` and `mixed` bind as strings). */
export function modelFieldType(kind: IrModelKind): IrFieldType {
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

export interface ModelLeaf {
  segments: string[];
  kind: IrModelKind;
  node: IrModelNode;
}

/** The first-level arrays under an object root (their item shape is the row). */
function collectArrays(
  node: IrModelNode,
  prefix: string[],
  out: { path: string; item?: IrModelNode }[]
): void {
  if (node.kind === "array") {
    out.push({ path: prefix.join("."), item: node.item });
    return;
  }
  if (node.kind !== "object") {
    return;
  }
  for (const child of node.children ?? []) {
    collectArrays(child, [...prefix, child.name], out);
  }
}

/** Leaf paths under an object, stopping at nested arrays (repeat scopes, not
 * field bindings). `prefix` already includes the object's own name when the
 * caller wants it in the path. */
export function collectModelLeaves(
  node: IrModelNode,
  prefix: string[],
  out: ModelLeaf[]
): void {
  if (node.kind === "object") {
    for (const child of node.children ?? []) {
      collectModelLeaves(child, [...prefix, child.name], out);
    }
    return;
  }
  if (node.kind === "array") {
    return;
  }
  out.push({ segments: prefix.length > 0 ? prefix : [node.name], kind: node.kind, node });
}

/** Projects the model leaves into `fields[]` (missing paths only; existing
 * fields are never overwritten). A root array binds `{defaultAlias(root)}.{leaf}`
 * — the same alias the designer gives a repeat over that collection — with the
 * model path `{root}.{leaf}`; the source-id alias is the fallback when that
 * path is already taken. Object roots bind their absolute path. */
export function declareModelFields(
  ir: ProjectIR,
  sourceId: string,
  model: IrDataModel
): number {
  const sourceAlias = sanitizeAlias(sourceId);
  const root = model.root;
  const leaves: ModelLeaf[] = [];
  const projected: { path: string; modelPath: string; leaf: ModelLeaf }[] = [];
  if (root.kind === "array") {
    if (root.item?.kind === "object") {
      collectModelLeaves(root.item, [], leaves);
    }
    // A scalar array has no addressable leaf path (`tags` resolves to the
    // array itself); the Data view handles its repeat scope.
  } else if (root.kind === "object") {
    collectModelLeaves(root, [root.name], leaves);
    // First-level arrays under the object root are repeats: project their item
    // leaves alias-relative (`line.sku` → `data.lines.sku`).
    const arrays: { path: string; item?: IrModelNode }[] = [];
    collectArrays(root, [root.name], arrays);
    for (const array of arrays) {
      if (array.item?.kind !== "object") {
        continue; // a scalar array has no addressable leaf path
      }
      const itemLeaves: ModelLeaf[] = [];
      collectModelLeaves(array.item, [], itemLeaves);
      const alias = defaultAlias(array.path.split(".").pop() ?? array.path);
      for (const leaf of itemLeaves) {
        const suffix = leaf.segments.join(".");
        projected.push({
          path: `${alias}.${suffix}`,
          modelPath: `${array.path}.${suffix}`,
          leaf,
        });
      }
    }
  } else {
    leaves.push({ segments: [root.name], kind: root.kind, node: root });
  }
  const collectionAlias = defaultAlias(root.name);
  let declared = 0;
  const add = (
    path: string,
    modelPath: string,
    leaf: ModelLeaf,
    type = modelFieldType(leaf.kind)
  ): void => {
    if (ir.fields.some((field) => field.path === path)) {
      return;
    }
    ir.fields.push({
      path,
      type,
      sourceId,
      modelPath,
      ...(leaf.node.label ? { label: leaf.node.label } : {}),
    });
    declared += 1;
  };
  for (const leaf of leaves) {
    const suffix = leaf.segments.join(".");
    let path = suffix;
    if (root.kind === "array") {
      path = `${collectionAlias}.${suffix}`;
      if (ir.fields.some((field) => field.path === path)) {
        path = `${sourceAlias}.${suffix}`;
      }
    }
    const modelPath = root.kind === "array" ? `${root.name}.${suffix}` : suffix;
    add(path, modelPath, leaf);
  }
  for (const entry of projected) {
    add(entry.path, entry.modelPath, entry.leaf);
  }
  return declared;
}

/** The deterministic model sample of the document, or `null` when the core
 * reports no model (the host treats that as "no sample"). */
export function modelSample(ir: ProjectIR): unknown {
  try {
    return JSON.parse(importWasm().model_sample_data(JSON.stringify(ir))) as unknown;
  } catch {
    return null;
  }
}
