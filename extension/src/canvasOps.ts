// Canvas op layer (REWRITE-PLAN §6, d2): every canvas gesture becomes one of these
// ops applied by the extension host — the single mutator of the IR. Pure and
// unit-testable: bytes in (ProjectIR), new IR out, no vscode imports.
//
// v2 (D015 / WP20): the node carries its own data source, repeat spec, condition,
// visibility guard and total display — there is no side registry to keep in sync.
//
// Target resolution rule (shared by all insert flows): inserting without an
// explicit slot targets the current selection — inside it when the selection is a
// container (Section/Repeat/Conditional), otherwise as a sibling right after it;
// fallback = end of the document.
import { BlockType } from "./blocks";
import {
  IrBehavior,
  IrConditionSpec,
  IrDataModel,
  IrDataSource,
  IrExpr,
  IrFrame,
  IrNode,
  IrNodeStyle,
  IrRepeatSpec,
  ProjectIR,
  ROOT_NODE_ID,
  coerceConditionValue,
  gridFrameFromRef,
  pageContentSizeMm,
  parentContentWidthUm,
  syncRootFrameToPage,
  walkNodes,
} from "./ir";
import { LossPatch, resolveLossEntry } from "./lossLedger";

export type CanvasOp =
  // WP25 (D017): a gap insert can carry its placement (positioned documents)
  // and a field binding — the whole gesture stays one op / one undo step.
  // DM3 (D019): a Repeat lands with its collection and loop alias in the same
  // op; both are required together (the host computes the default alias).
  | {
      op: "insert";
      block: BlockType;
      parentId: string | null;
      index: number | null;
      frame?: IrFrame;
      fieldPath?: string;
      collectionPath?: string;
      alias?: string;
    }
  | { op: "move"; id: string; parentId: string | null; index: number | null }
  | { op: "remove"; id: string }
  | { op: "duplicate"; id: string }
  // DM3 (D019): upsert one declarative data source, typically its model. The
  // model is inert data (D019): the op never opens a connection or runs a query.
  | {
      op: "setDataSource";
      id: string;
      kind?: string;
      description?: string;
      /** Absent = keep the existing model; null = remove it. */
      model?: IrDataModel | null;
    }
  // WP30 (Outline): wrap one block in a new container at the same slot. The
  // wrapped block keeps its frame (positioned documents): the wrapper takes the
  // old frame and the child is re-origined at (0,0), so the page does not move.
  | {
      op: "wrap";
      id: string;
      block: "Repeat" | "Conditional";
      repeat?: IrRepeatSpec;
      condition?: IrConditionSpec;
    }
  // index = the gap slot in the target list, counted on the list BEFORE the move
  // (the insertion-bar position): for same-list moves with index > old position,
  // the removal shifts the effective slot by one.
  | { op: "setProps"; id: string; values: Record<string, unknown> }
  // Resolve a loss occurrence with a capability-backed patch (D014 / WP12):
  // the patch is applied, the row leaves `losses[]` and `decisions[]` records it.
  | { op: "resolveLoss"; occurrenceId: string; patch: LossPatch };

export interface ApplyResult {
  ir: ProjectIR;
  createdId?: string;
  ok: boolean;
  reason?: string;
}

export interface Slot {
  parentId: string | null; // null = document root children
  index: number | null; // null = append at the end
}

const CONTAINER_KINDS = new Set(["section", "repeat", "conditional"]);

// The IR node is a single structural type (frames/roles are optional positioned
// fields); "container" is the kind-level view used for tree walking.
export type IrContainer = IrNode & { children?: IrNode[] };

export function isContainerNode(node: IrNode): node is IrContainer {
  return CONTAINER_KINDS.has(node.kind);
}

// Every child subtree of a node: children, plus the table cell subtrees
// (D014 / WP9, docs/FORMAT.md §Tables — cells are full node storage).
export function subNodes(node: IrNode): IrNode[] {
  const out = [...((node.children ?? []) as IrNode[])];
  if (node.kind === "table" && node.table) {
    for (const row of node.table.rows) {
      for (const cell of row.cells) {
        out.push(...cell.children);
      }
    }
  }
  return out;
}

export function findNode(ir: ProjectIR, id: string): IrNode | undefined {
  let found: IrNode | undefined;
  walkNodes(ir, (node) => {
    if (!found && node.id === id) {
      found = node;
    }
  });
  return found;
}

function rootChildrenOf(ir: ProjectIR): IrNode[] {
  return ir.document.kind === "section" ? (ir.document.children ?? []) : [ir.document];
}

function containerChildren(node: IrContainer): IrNode[] {
  node.children = node.children ?? [];
  return node.children;
}

// Deterministic id allocator: `n<max+1>` over the `n\d+` ids already present
// (the whole document, table cells and group bands included).
export function nextNodeId(ir: ProjectIR): string {
  let max = 0;
  walkNodes(ir, (node) => {
    const match = /^n(\d+)$/.exec(node.id);
    if (match) {
      max = Math.max(max, Number(match[1]));
    }
  });
  return `n${max + 1}`;
}

interface NodeLocation {
  parentId: string | null; // owner of the containing list (null = document root)
  index: number;
  list: IrNode[];
}

function locate(ir: ProjectIR, id: string): NodeLocation | undefined {
  if (ir.document.kind !== "section") {
    return undefined;
  }
  const search = (list: IrNode[], parentId: string | null): NodeLocation | undefined => {
    for (let i = 0; i < list.length; i++) {
      if (list[i].id === id) {
        return { parentId, index: i, list };
      }
      const node = list[i];
      if (isContainerNode(node)) {
        const found = search((node.children ?? []) as IrNode[], node.id);
        if (found) {
          return found;
        }
      }
    }
    return undefined;
  };
  return search((ir.document.children ?? []) as IrNode[], null);
}

function containsNode(container: IrNode, id: string): boolean {
  if (container.id === id) {
    return true;
  }
  for (const child of subNodes(container)) {
    if (containsNode(child, id)) {
      return true;
    }
  }
  return false;
}

// Where a slot-less insert lands, per the target resolution rule.
export function resolveTarget(ir: ProjectIR, selectionId: string | null): Slot {
  if (selectionId && selectionId !== ROOT_NODE_ID) {
    const node = findNode(ir, selectionId);
    if (node) {
      if (isContainerNode(node)) {
        return { parentId: node.id, index: null }; // inside the container, at its end
      }
      const loc = locate(ir, selectionId);
      if (loc) {
        return { parentId: loc.parentId, index: loc.index + 1 }; // sibling right after
      }
    }
  }
  return { parentId: null, index: null }; // end of the document
}

// Deterministic starting box for blocks inserted into a positioned document
// (docs/FORMAT.md: every node of a positioned document carries a frame).
export const DEFAULT_FRAME: IrFrame = { x: 0, y: 0, width: 40, height: 10 };

/** Where a node sits: its parent (null = document root) and its slot index.
 * Thin public wrapper over the private locator (WP25 insertion flow). */
export function locateNode(
  ir: ProjectIR,
  id: string
): { parentId: string | null; index: number } | undefined {
  const loc = locate(ir, id);
  return loc ? { parentId: loc.parentId, index: loc.index } : undefined;
}

function childrenOf(ir: ProjectIR, parentId: string | null): IrNode[] {
  if (parentId === null) {
    return rootChildrenOf(ir);
  }
  const parent = findNode(ir, parentId);
  return parent && isContainerNode(parent) ? ((parent.children ?? []) as IrNode[]) : [];
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

/** Millimetre value at the 3-decimal contract precision (same as the drag ops). */
function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

// WP25: the deterministic frame of a gap insert in a positioned document — the
// new block lands where the user is looking, never stacked at {0,0}. The parent
// box is the root content box or the container frame (DEFAULT_FRAME when
// absent); the result is clamped into it at the 3-decimal mm contract.
export function insertFrameFor(
  ir: ProjectIR,
  parentId: string | null,
  index: number | null,
  anchorId?: string
): IrFrame | undefined {
  if (ir.layout !== "positioned") {
    return undefined; // flow blocks have no geometry
  }
  const parentFrame =
    (parentId === null ? ir.document.frame : findNode(ir, parentId)?.frame) ?? DEFAULT_FRAME;
  const siblings = childrenOf(ir, parentId);
  const anchor = anchorId ? findNode(ir, anchorId)?.frame : undefined;
  const previous = index !== null && index > 0 ? siblings[index - 1]?.frame : undefined;
  let origin: { x: number; y: number } | undefined;
  if (anchor) {
    origin = { x: anchor.x, y: anchor.y + anchor.height + 2 };
  } else if (previous) {
    origin = { x: previous.x, y: previous.y + previous.height + 2 };
  } else if (index === 0 && siblings[0]?.frame) {
    // Insert before the first sibling: share its origin (the gap is above it).
    origin = { x: siblings[0].frame.x, y: siblings[0].frame.y };
  } else if (siblings.length > 0) {
    const last = siblings[siblings.length - 1].frame;
    if (last) {
      origin = { x: last.x, y: last.y + last.height + 2 };
    }
  }
  if (!origin) {
    origin = { x: 0, y: 0 };
  }
  const width = Math.min(40, Math.max(0, parentFrame.width));
  const height = Math.min(10, Math.max(0, parentFrame.height));
  // Child frames are relative to the parent content box (EXECUTIVE-PLAN §3.1),
  // so the clamp bounds are 0..parent size — never the parent's own x/y.
  return {
    x: round3(clamp(origin.x, 0, parentFrame.width - width)),
    y: round3(clamp(origin.y, 0, parentFrame.height - height)),
    width: round3(width),
    height: round3(height),
  };
}

export function newBlockNode(ir: ProjectIR, block: BlockType): { node: IrNode; id: string } {
  const id = nextNodeId(ir);
  const frame = ir.layout === "positioned" ? { ...DEFAULT_FRAME } : undefined;
  const withFrame = (node: IrNode): IrNode => (frame ? { ...node, frame } : node);
  switch (block) {
    case "Section":
      return { node: withFrame({ id, kind: "section", children: [] }), id };
    case "Text":
      return { node: withFrame({ id, kind: "text", text: "" }), id };
    case "Field":
      // v2 §5.1: an unbound field carries no `data` (an empty fieldPath is
      // rejected by validation - absence is the explicit unbound state).
      return { node: withFrame({ id, kind: "field" }), id };
    case "Repeat":
      // v2 §5.5: no `repeat` until both collectionPath and alias exist.
      return { node: withFrame({ id, kind: "repeat", children: [] }), id };
    case "Conditional":
      // v2 §5.2: no `condition` until fieldPath is non-empty.
      return { node: withFrame({ id, kind: "conditional", children: [] }), id };
    case "Image":
      // v2 §5.6: a placement without data is legal — the box starts without
      // an `image` (empty box until a source is typed).
      return { node: withFrame({ id, kind: "image" }), id };
    case "Table":
      // D014 / WP9 (docs/FORMAT.md §Tables): a 2×2 starting grid in mm;
      // cells carry one empty text node each. In a positioned document the
      // cell subtrees carry frames too (v2 invariant 11).
      {
        const cellFrame = frame ? { x: 0, y: 0, width: 10, height: 5 } : undefined;
        const cellText = (cellId: string): IrNode => ({
          id: cellId,
          kind: "text",
          text: "",
          ...(cellFrame ? { frame: { ...cellFrame } } : {}),
        });
        return {
          node: withFrame({
            id,
            kind: "table",
            table: {
              columns: [20, 20],
              rows: [
                { cells: [{ children: [cellText(`${id}-h1`)] }, { children: [cellText(`${id}-h2`)] }] },
                { cells: [{ children: [cellText(`${id}-c1`)] }, { children: [cellText(`${id}-c2`)] }] },
              ],
            },
          }),
          id,
        };
      }
    case "Checkbox":
      // D014 / WP10 (docs/FORMAT.md §Checkbox): the boolean value resolves
      // through `data`; the box starts unbound (unchecked + warning).
      return { node: withFrame({ id, kind: "checkbox", checkbox: {} }), id };
    case "Barcode":
      // D014 / WP10 (docs/FORMAT.md §Barcode): the closed symbology is part
      // of the def; the value resolves through `data` (starts unbound).
      return {
        node: withFrame({ id, kind: "barcode", barcode: { symbology: "code128" } }),
        id,
      };
    case "Crosstab":
      // D014 / WP10 (docs/FORMAT.md §Crosstab): the closed pivot def (one row
      // key, one column key, one measure, one aggregation); the matrix
      // aggregates at render time over the row source (starts empty paths).
      return {
        node: withFrame({
          id,
          kind: "crosstab",
          crosstab: { rowKeyPath: "", colKeyPath: "", measurePath: "", agg: "sum" },
        }),
        id,
      };
    case "Chart":
      // D014 / WP10 (docs/FORMAT.md §Chart): the closed chart def (one kind,
      // one category path, one series); the points aggregate at render time
      // over the row source (starts empty paths).
      return {
        node: withFrame({
          id,
          kind: "chart",
          chart: {
            kind: "bar",
            categoryPath: "",
            series: [{ path: "", agg: "sum" }],
          },
        }),
        id,
      };
  }
}

function insertAt(list: IrNode[], node: IrNode, index: number | null): void {
  const at = index === null || index < 0 ? list.length : Math.min(index, list.length);
  list.splice(at, 0, node);
}

function isExpr(value: unknown): value is IrExpr {
  return (
    !!value &&
    typeof value === "object" &&
    typeof (value as IrExpr).lang === "string" &&
    typeof (value as IrExpr).source === "string" &&
    (value as IrExpr).source.trim().length > 0
  );
}

// The whole op surface. Pure: `source` is cloned, never mutated in place.
export function applyOp(source: ProjectIR, op: CanvasOp): ApplyResult {
  if (source.document.kind !== "section") {
    return { ir: source, ok: false, reason: "document root is not a section" };
  }
  const ir = structuredClone(source) as ProjectIR;
  const doc = ir.document as IrNode;

  switch (op.op) {
    case "insert": {
      const parent = op.parentId === null ? doc : findNode(ir, op.parentId);
      if (!parent || !isContainerNode(parent)) {
        return { ir: source, ok: false, reason: `parent ${op.parentId ?? "root"} is not a container` };
      }
      const { node, id } = newBlockNode(ir, op.block);
      // WP25: the gap placement and the field binding ride the same op (one
      // gesture = one undo step).
      if (op.frame && ir.layout === "positioned") {
        node.frame = { ...op.frame };
      }
      if (op.fieldPath && op.fieldPath.trim() !== "" && node.kind === "field") {
        node.data = { fieldPath: op.fieldPath };
      }
      // DM3: a Repeat binds its collection and alias in the same op. Both are
      // required together — a half-written repeat is refused, never guessed.
      if (node.kind === "repeat") {
        const collectionPath = op.collectionPath?.trim() ?? "";
        const alias = op.alias?.trim() ?? "";
        if (collectionPath !== "" || alias !== "") {
          if (collectionPath === "" || alias === "") {
            return {
              ir: source,
              ok: false,
              reason: "a repeat needs both a collection path and an alias",
            };
          }
          node.repeat = { collectionPath, alias };
        }
      }
      const list = op.parentId === null ? (doc.children = doc.children ?? []) : containerChildren(parent);
      insertAt(list, node, op.index);
      return { ir, ok: true, createdId: id };
    }

    case "move": {
      const loc = locate(ir, op.id);
      if (!loc) {
        return { ir: source, ok: false, reason: `unknown node ${op.id}` };
      }
      const targetParent = op.parentId === null ? doc : findNode(ir, op.parentId);
      if (!targetParent || !isContainerNode(targetParent)) {
        return { ir: source, ok: false, reason: `target ${op.parentId ?? "root"} is not a container` };
      }
      // Cycle guard: a node cannot move into itself or one of its descendants.
      if (op.parentId !== null && containsNode(findNode(ir, op.id) as IrNode, op.parentId)) {
        return { ir: source, ok: false, reason: "cannot move a block into itself" };
      }
      const [node] = loc.list.splice(loc.index, 1);
      let index = op.index;
      if (index !== null && loc.list === (op.parentId === null ? doc.children ?? [] : containerChildren(targetParent)) && loc.index < index) {
        index -= 1;
      }
      const targetList = op.parentId === null ? (doc.children = doc.children ?? []) : containerChildren(targetParent);
      insertAt(targetList, node, index);
      return { ir, ok: true };
    }

    case "remove": {
      const loc = locate(ir, op.id);
      if (!loc) {
        return { ir: source, ok: false, reason: `unknown node ${op.id}` };
      }
      // v2: the node owns its registries — removing it removes them with it.
      // Ledger and totals are report-level and stay untouched.
      loc.list.splice(loc.index, 1);
      return { ir, ok: true };
    }

    case "duplicate": {
      const loc = locate(ir, op.id);
      if (!loc) {
        return { ir: source, ok: false, reason: `unknown node ${op.id}` };
      }
      const original = loc.list[loc.index];
      const clone = structuredClone(original) as IrNode;
      // Fresh ids for every node of the cloned subtree (children, table cells,
      // group bands); group ids stay unique within the duplicated repeat. The
      // allocator is seeded once and advanced locally (the detached clone is
      // invisible to nextNodeId). `totalId` references report-level totals and
      // is kept as-is; loss `nodeIds` hints are not copied.
      const seed = Number((/^n(\d+)$/.exec(nextNodeId(ir)) as RegExpMatchArray)[1]);
      let counter = seed;
      const pair = (node: IrNode): void => {
        node.id = `n${counter++}`;
        if (node.repeat) {
          const seen = new Set<string>();
          for (const group of node.repeat.groups ?? []) {
            const base = `${group.id}-copy`;
            let id = base;
            let suffix = 2;
            while (seen.has(id)) {
              id = `${base}-${suffix++}`;
            }
            seen.add(id);
            group.id = id;
            if (group.header) {
              pair(group.header);
            }
            if (group.footer) {
              pair(group.footer);
            }
          }
        }
        for (const child of node.children ?? []) {
          pair(child);
        }
        if (node.table) {
          for (const row of node.table.rows) {
            for (const cell of row.cells) {
              for (const child of cell.children) {
                pair(child);
              }
            }
          }
        }
      };
      pair(clone);
      insertAt(loc.list, clone, loc.index + 1);
      return { ir, ok: true, createdId: clone.id };
    }

    case "setDataSource": {
      const id = op.id.trim();
      if (!id) {
        return { ir: source, ok: false, reason: "a data source needs a non-empty id" };
      }
      const sources = ir.dataSources ?? (ir.dataSources = []);
      const existing = sources.find((entry) => entry.id === id);
      if (existing) {
        if (op.kind !== undefined) {
          existing.kind = op.kind;
        }
        if (op.description !== undefined) {
          if (op.description.trim() === "") {
            delete existing.description;
          } else {
            existing.description = op.description;
          }
        }
        if (op.model === null) {
          delete existing.model;
        } else if (op.model !== undefined) {
          existing.model = structuredClone(op.model) as IrDataSource["model"];
        }
        return { ir, ok: true };
      }
      const created: IrDataSource = { id, kind: op.kind ?? "json" };
      if (op.description !== undefined && op.description.trim() !== "") {
        created.description = op.description;
      }
      if (op.model !== undefined && op.model !== null) {
        created.model = structuredClone(op.model);
      }
      sources.push(created);
      return { ir, ok: true };
    }

    case "wrap": {
      const loc = locate(ir, op.id);
      if (!loc) {
        return { ir: source, ok: false, reason: `unknown node ${op.id}` };
      }
      const original = loc.list[loc.index];
      const { node: wrapper } = newBlockNode(ir, op.block);
      if (op.repeat) {
        wrapper.repeat = structuredClone(op.repeat);
      }
      if (op.condition) {
        wrapper.condition = structuredClone(op.condition);
      }
      if (ir.layout === "positioned") {
        // The wrapper takes the old frame; the child is re-origined at the
        // parent content box so the rendered page does not move.
        const frame = original.frame ?? { ...DEFAULT_FRAME };
        wrapper.frame = { ...frame };
        original.frame = { x: 0, y: 0, width: frame.width, height: frame.height };
      }
      wrapper.children = [original];
      loc.list[loc.index] = wrapper;
      return { ir, ok: true, createdId: wrapper.id };
    }

    case "setProps": {
      if (op.id === ROOT_NODE_ID) {
        applyRootProps(ir, op.values);
        return { ir, ok: true };
      }
      const node = findNode(ir, op.id);
      if (!node) {
        return { ir: source, ok: false, reason: `unknown node ${op.id}` };
      }
      const error = applyNodeProps(ir, node, op.values);
      if (error) {
        return { ir: source, ok: false, reason: error };
      }
      return { ir, ok: true };
    }

    case "resolveLoss": {
      const resolved = resolveLossEntry(ir, op.occurrenceId, op.patch);
      if (!resolved.ok) {
        return { ir: source, ok: false, reason: resolved.error };
      }
      return { ir, ok: true };
    }
  }
}

/** Applies one node props patch; returns an error reason when the op is refused. */
function applyNodeProps(
  ir: ProjectIR,
  node: IrNode,
  values: Record<string, unknown>
): string | undefined {
  // v2 metadata (label/notes) — empty clears the key.
  if (typeof values.label === "string") {
    if (values.label.trim() === "") {
      delete node.label;
    } else {
      node.label = values.label;
    }
  }
  if (typeof values.notes === "string") {
    if (values.notes.trim() === "") {
      delete node.notes;
    } else {
      node.notes = values.notes;
    }
  }

  // v2 §8 behavior — positioned-only; unknown values keep the documented
  // default and are not written (validation would warn).
  if (ir.layout === "positioned") {
    const behavior: IrBehavior = { ...(node.behavior ?? {}) };
    const overflow = values["behavior.overflow"];
    if (overflow === "default" || overflow === "") {
      delete behavior.overflow;
    } else if (overflow === "wrap" || overflow === "truncate") {
      behavior.overflow = overflow;
    }
    const anchor = values["behavior.anchor"];
    if (anchor === "default" || anchor === "") {
      delete behavior.anchor;
    } else if (anchor === "float" || anchor === "fixed") {
      behavior.anchor = anchor;
    }
    if (behavior.overflow !== undefined || behavior.anchor !== undefined) {
      node.behavior = behavior;
    } else {
      delete node.behavior;
    }
  } else {
    // v2 invariant 11: flow documents carry no behavior.
    delete node.behavior;
  }

  // v2 §6 role — sections, positioned-only; "none"/empty clears.
  if (ir.layout !== "positioned") {
    delete node.role;
  } else if (node.kind === "section" && typeof values.role === "string") {
    if (values.role === "none" || values.role === "") {
      delete node.role;
    } else {
      node.role = values.role;
    }
  }

  // Positioned frame (docs/FORMAT.md §Positioned layout): the designer's
  // precision edits/drag map onto frame.x/y/width/height. Partial updates keep
  // the untouched sides; a missing frame starts from the default box.
  //
  // Precedence rule (rpts-v2 §7): grid is intent, frame is truth. A direct
  // frame.x/frame.width edit clears `gridRef` — the node is no longer
  // grid-aligned, and keeping both would be an incoherent file (validation
  // would reject the pair). A grid edit in the same patch then wins and
  // recomputes x/width from `gridRef`.
  let horizontalFrameEdit = false;
  if (ir.layout === "positioned") {
    let frame: IrFrame = node.frame ?? { ...DEFAULT_FRAME };
    let frameChanged = false;
    for (const [key, side] of [
      ["frame.x", "x"],
      ["frame.y", "y"],
      ["frame.width", "width"],
      ["frame.height", "height"],
    ] as const) {
      const value = values[key];
      if (typeof value === "number" && Number.isFinite(value)) {
        frame = { ...frame, [side]: side === "x" || side === "y" ? value : Math.max(0, value) };
        frameChanged = true;
        if (side === "x" || side === "width") {
          horizontalFrameEdit = true;
        }
      }
    }
    if (frameChanged) {
      node.frame = frame;
    }
    if (horizontalFrameEdit && node.gridRef) {
      delete node.gridRef;
    }
  }

  // v2 §7 grid authoring: `grid.col`/`grid.span` patch `gridRef` and recompute
  // frame.x/frame.width with the exact micrometre formula (rpt-core::v2::grid).
  if (ir.layout === "positioned" && ("grid.col" in values || "grid.span" in values)) {
    const grid = ir.pageSetup.grid;
    if (!grid) {
      return "pageSetup.grid is not declared; the node cannot carry a gridRef";
    }
    const current = node.gridRef ?? { col: 0, span: 1 };
    const col = "grid.col" in values ? values["grid.col"] : current.col;
    const span = "grid.span" in values ? values["grid.span"] : current.span;
    if (typeof col !== "number" || !Number.isInteger(col) || col < 0) {
      return "grid.col must be a non-negative integer";
    }
    if (typeof span !== "number" || !Number.isInteger(span) || span < 1) {
      return "grid.span must be a positive integer";
    }
    if (col + span > grid.columns) {
      return `grid.col + grid.span must be at most ${grid.columns}`;
    }
    const parentWidth = parentContentWidthUm(ir, node.id);
    if (parentWidth === undefined) {
      return "the parent content width is unavailable; the grid cannot derive a frame";
    }
    if (parentWidth < 0) {
      return "the parent content box is negative; the grid cannot derive a frame";
    }
    const derived = gridFrameFromRef(parentWidth, { col, span }, grid.columns);
    const frame = node.frame ?? { ...DEFAULT_FRAME };
    node.gridRef = { col, span };
    node.frame = { ...frame, x: derived.x, width: derived.width };
  }

  // styleHints keys (§5, WP6 closed struct): breakBefore / breakAfter /
  // keepWithNext — written for any node kind as a spread-merge that keeps the
  // untouched declarations and never invents keys. Only struct values stick:
  // "page"/"avoid" for the break modes ("auto" clears the key, it is the
  // absent value), booleans for keepWithNext — so saved files always pass the
  // runtime read.
  const hints: IrNodeStyle = { ...(node.styleHints ?? {}) };
  let hintsChanged = false;
  const breakBefore = values.breakBefore;
  if (breakBefore === "page" || breakBefore === "avoid") {
    hints.breakBefore = breakBefore;
    hintsChanged = true;
  } else if (breakBefore === "auto" && hints.breakBefore !== undefined) {
    delete hints.breakBefore;
    hintsChanged = true;
  }
  const breakAfter = values.breakAfter;
  if (breakAfter === "page" || breakAfter === "avoid") {
    hints.breakAfter = breakAfter;
    hintsChanged = true;
  } else if (breakAfter === "auto" && hints.breakAfter !== undefined) {
    delete hints.breakAfter;
    hintsChanged = true;
  }
  const keepWithNext = values.keepWithNext;
  if (typeof keepWithNext === "boolean") {
    hints.keepWithNext = keepWithNext;
    hintsChanged = true;
  }
  if (hintsChanged) {
    node.styleHints = hints;
  }

  switch (node.kind) {
    case "text":
      if (typeof values.text === "string") {
        // v2 §5.4: text xor runs. A plain-text edit replaces the rich content
        // (the alternative would be an invalid both-present node).
        node.text = values.text;
        delete node.runs;
      }
      break;
    case "image":
      // v2 §5.6: an empty source clears the placement (empty box);
      // `fit` is the CSS object-fit vocabulary.
      if (typeof values["image.source"] === "string") {
        const source = values["image.source"];
        if (source.trim() === "") {
          delete node.image;
        } else {
          const fit =
            typeof values["image.fit"] === "string" &&
            ["contain", "cover", "fill"].includes(values["image.fit"])
              ? (values["image.fit"] as "contain" | "cover" | "fill")
              : node.image?.fit ?? "contain";
          node.image = { source, fit };
        }
      }
      if (typeof values["image.fit"] === "string" && node.image) {
        const fit = values["image.fit"];
        if (fit === "default" || fit === "") {
          delete node.image.fit;
        } else if (["contain", "cover", "fill"].includes(fit)) {
          node.image.fit = fit as "contain" | "cover" | "fill";
        }
      }
      break;
    case "field":
    case "checkbox":
    case "barcode":
      if (applyDataProps(node, values)) {
        return "a total display node carries no data (the total is its source)";
      }
      if (
        node.kind === "barcode" &&
        typeof values.symbology === "string" &&
        ["code128", "code39", "ean13", "qr"].includes(values.symbology)
      ) {
        node.barcode = { symbology: values.symbology as "code128" | "code39" | "ean13" | "qr" };
      }
      break;
    case "crosstab": {
      // D014 / WP10 (docs/FORMAT.md §Crosstab): the closed def members — the
      // three paths and the aggregation (the matrix aggregates at render
      // time; the node carries no binding).
      const def = node.crosstab;
      if (def) {
        if (typeof values.rowKeyPath === "string") {
          def.rowKeyPath = values.rowKeyPath;
        }
        if (typeof values.colKeyPath === "string") {
          def.colKeyPath = values.colKeyPath;
        }
        if (typeof values.measurePath === "string") {
          def.measurePath = values.measurePath;
        }
        if (
          typeof values.agg === "string" &&
          ["sum", "count", "countDistinct", "avg", "min", "max", "stDev", "stDevP", "var", "varP"].includes(values.agg)
        ) {
          def.agg = values.agg as typeof def.agg;
        }
      }
      break;
    }
    case "chart": {
      // D014 / WP10 (docs/FORMAT.md §Chart): the closed def members — the
      // kind, the category path and the first series' path/agg (the points
      // aggregate at render time; the node carries no binding).
      const def = node.chart;
      if (def) {
        if (typeof values.kind === "string" && ["bar", "line", "pie"].includes(values.kind)) {
          def.kind = values.kind as typeof def.kind;
        }
        if (typeof values.categoryPath === "string") {
          def.categoryPath = values.categoryPath;
        }
        if (def.series.length > 0) {
          if (typeof values.seriesPath === "string") {
            def.series[0].path = values.seriesPath;
          }
          if (
            typeof values.seriesAgg === "string" &&
            ["sum", "count", "countDistinct", "avg", "min", "max", "stDev", "stDevP", "var", "varP"].includes(values.seriesAgg)
          ) {
            def.series[0].agg = values.seriesAgg as (typeof def.series)[number]["agg"];
          }
        }
      }
      break;
    }
    case "repeat": {
      const existing = node.repeat;
      const providedCollection =
        typeof values.collectionPath === "string" ? values.collectionPath : undefined;
      const providedAlias = typeof values.alias === "string" ? values.alias : undefined;
      // v2 §5.5: `repeat` exists only with both fields non-empty. Clearing
      // both removes it; clearing one keeps the existing other value (never
      // write an invalid empty pair).
      if (
        providedCollection !== undefined &&
        providedAlias !== undefined &&
        providedCollection.trim() === "" &&
        providedAlias.trim() === ""
      ) {
        delete node.repeat;
        break;
      }
      const collectionPath =
        providedCollection !== undefined && providedCollection.trim() !== ""
          ? providedCollection
          : existing?.collectionPath ?? "";
      const alias =
        providedAlias !== undefined && providedAlias.trim() !== ""
          ? providedAlias
          : existing?.alias ?? "";
      if (collectionPath.trim() !== "" && alias.trim() !== "") {
        const next: IrRepeatSpec = {
          ...(existing ?? { collectionPath, alias }),
          collectionPath,
          alias,
        };
        node.repeat = next;
      }
      break;
    }
    case "conditional": {
      const existing = node.condition;
      if (typeof values.fieldPath === "string" && values.fieldPath.trim() !== "") {
        const operator =
          typeof values.operator === "string" && values.operator
            ? values.operator
            : existing?.operator ?? "truthy";
        const next: IrConditionSpec = { fieldPath: values.fieldPath, operator };
        if (operator === "equals" || operator === "notEquals") {
          if ("value" in values) {
            const raw = values.value;
            if (raw !== "" && raw !== undefined && raw !== null) {
              if (typeof raw === "string" || typeof raw === "number" || typeof raw === "boolean") {
                next.value = coerceConditionValue(raw, values.fieldPath, ir.fields);
              }
            }
          } else if (existing?.value !== undefined) {
            next.value = existing.value;
          }
        }
        node.condition = next;
        break;
      }
      if (!existing) {
        break; // no field path, no condition
      }
      if (typeof values.operator === "string" && values.operator) {
        existing.operator = values.operator;
        if (existing.operator === "truthy" || existing.operator === "falsy") {
          delete existing.value;
        }
      }
      if (
        "value" in values &&
        (existing.operator === "equals" || existing.operator === "notEquals")
      ) {
        const raw = values.value;
        if (raw === "" || raw === undefined || raw === null) {
          delete existing.value;
        } else if (typeof raw === "string" || typeof raw === "number" || typeof raw === "boolean") {
          existing.value = coerceConditionValue(raw, existing.fieldPath, ir.fields);
        }
      }
      break;
    }
    case "section":
    case "table":
      break;
  }
  return undefined;
}

/** v2 §5.1: `fieldPath` and `data.expr` are one data source (never both).
 * Returns `true` when a data edit targets a total display node (refused: the
 * total is its source and `totalId` stays untouched). */
function applyDataProps(node: IrNode, values: Record<string, unknown>): boolean {
  const wantsData = "data.expr" in values || typeof values.fieldPath === "string";
  if (node.totalId !== undefined) {
    return wantsData;
  }
  if ("data.expr" in values) {
    const expr = values["data.expr"];
    if (isExpr(expr)) {
      node.data = { expr: { lang: expr.lang, source: expr.source } };
      return false;
    }
    if (expr === null || expr === "") {
      delete node.data;
      return false;
    }
  }
  if (typeof values.fieldPath === "string") {
    if (values.fieldPath.trim() === "") {
      delete node.data;
    } else {
      node.data = { fieldPath: values.fieldPath };
    }
  }
  return false;
}

// Root pseudo-block `Page` (§5): pageSetup surface, mapped from Page block fields.
export function applyRootProps(ir: ProjectIR, values: Record<string, unknown>): void {
  const previousContent = pageContentSizeMm(ir.pageSetup);
  const setup = ir.pageSetup;
  if (typeof values.size === "string" && ["A4", "A5", "Letter", "Legal", "Custom"].includes(values.size)) {
    if (values.size === "Custom") {
      const width = typeof values.width === "number" ? values.width : undefined;
      const height = typeof values.height === "number" ? values.height : undefined;
      if (width !== undefined && height !== undefined) {
        setup.size = { width, height };
      } else if (typeof setup.size === "string") {
        setup.size = { width: 210, height: 297 }; // A4 mm as the custom starting point
      }
    } else {
      setup.size = values.size as typeof setup.size;
    }
  }
  if (typeof setup.size === "object") {
    if (typeof values.width === "number") {
      setup.size = { ...setup.size, width: values.width };
    }
    if (typeof values.height === "number") {
      setup.size = { ...setup.size, height: values.height };
    }
  }
  for (const side of ["top", "right", "bottom", "left"] as const) {
    const value = values[`margin.${side}`];
    if (typeof value === "number") {
      setup.margins[side] = value;
    }
  }
  if (typeof values.runningHeader === "string") {
    setup.runningHeader = values.runningHeader;
  }
  if (typeof values.runningFooter === "string") {
    setup.runningFooter = values.runningFooter;
  }
  if (typeof values.showPageNumbers === "boolean") {
    setup.showPageNumbers = values.showPageNumbers;
  }
  if (ir.layout === "positioned") {
    if (typeof values.columns === "number" && Number.isFinite(values.columns) && values.columns >= 1) {
      setup.columns = Math.floor(values.columns);
    }
    // v2 §7: the grid is positioned-only. An empty value removes it; any
    // remaining gridRef then fails validation (the author must
    // re-place those nodes or restore the grid).
    const gridColumns = values["grid.columns"];
    if (typeof gridColumns === "number" && Number.isFinite(gridColumns)) {
      const columns = Math.floor(gridColumns);
      if (columns >= 1) {
        setup.grid = { columns };
      } else {
        delete setup.grid;
      }
    } else if (gridColumns === "") {
      delete setup.grid;
    }
  }
  // The positioned root frame is the page content box: keep it coherent when
  // the page size/margins changed (the blank full-page section follows it).
  syncRootFrameToPage(ir, previousContent);
}

// Values for the Props panel, derived from the IR (node or root `Page`).
export function nodePropsFromIr(ir: ProjectIR, id: string): Record<string, unknown> | undefined {
  if (id === ROOT_NODE_ID) {
    const s = ir.pageSetup;
    const size = typeof s.size === "string" ? s.size : "Custom";
    const props: Record<string, unknown> = {
      size,
      width: typeof s.size === "object" ? s.size.width : undefined,
      height: typeof s.size === "object" ? s.size.height : undefined,
      "margin.top": s.margins.top,
      "margin.right": s.margins.right,
      "margin.bottom": s.margins.bottom,
      "margin.left": s.margins.left,
      runningHeader: s.runningHeader ?? "",
      runningFooter: s.runningFooter ?? "",
      showPageNumbers: s.showPageNumbers ?? false,
      columns: s.columns ?? 1,
    };
    if (ir.layout === "positioned") {
      props["grid.columns"] = s.grid?.columns ?? "";
    }
    return props;
  }
  const node = findNode(ir, id);
  if (!node) {
    return undefined;
  }
  const props: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(node.styleHints ?? {})) {
    props[key] = value;
  }
  if (node.frame) {
    props["frame.x"] = node.frame.x;
    props["frame.y"] = node.frame.y;
    props["frame.width"] = node.frame.width;
    props["frame.height"] = node.frame.height;
  }
  if (ir.pageSetup.grid) {
    props["grid.col"] = node.gridRef?.col ?? 0;
    props["grid.span"] = node.gridRef?.span ?? 1;
  }
  props.label = node.label ?? "";
  props.notes = node.notes ?? "";
  props["behavior.overflow"] = node.behavior?.overflow ?? "default";
  props["behavior.anchor"] = node.behavior?.anchor ?? "default";
  switch (node.kind) {
    case "text":
      props.text = node.text;
      break;
    case "field":
      props.fieldPath = node.data?.fieldPath ?? "";
      if (node.totalId !== undefined) {
        props.totalId = node.totalId; // display only — not an editable field
      }
      break;
    case "repeat":
      props.collectionPath = node.repeat?.collectionPath ?? "";
      props.alias = node.repeat?.alias ?? "";
      break;
    case "conditional":
      props.fieldPath = node.condition?.fieldPath ?? "";
      props.operator = node.condition?.operator ?? "truthy";
      props.value = node.condition?.value !== undefined ? node.condition.value : "";
      break;
    case "section":
      props.role = node.role ?? "none";
      break;
    case "image":
      // v2 §5.6: the hybrid source edits as a plain prop; empty clears it.
      props["image.source"] = node.image?.source ?? "";
      props["image.fit"] = node.image?.fit ?? "contain";
      break;
    case "table":
      break;
    case "checkbox":
      props.fieldPath = node.data?.fieldPath ?? "";
      break;
    case "barcode":
      props.fieldPath = node.data?.fieldPath ?? "";
      props.symbology = node.barcode?.symbology ?? "code128";
      break;
    case "crosstab":
      // D014 / WP10 (docs/FORMAT.md §Crosstab): the def members edit as
      // plain props (no binding — the def paths are the data source).
      props.rowKeyPath = node.crosstab?.rowKeyPath ?? "";
      props.colKeyPath = node.crosstab?.colKeyPath ?? "";
      props.measurePath = node.crosstab?.measurePath ?? "";
      props.agg = node.crosstab?.agg ?? "sum";
      break;
    case "chart":
      // D014 / WP10 (docs/FORMAT.md §Chart): the def members edit as plain
      // props (no binding — the def paths are the data source).
      props.kind = node.chart?.kind ?? "bar";
      props.categoryPath = node.chart?.categoryPath ?? "";
      props.seriesPath = node.chart?.series[0]?.path ?? "";
      props.seriesAgg = node.chart?.series[0]?.agg ?? "sum";
      break;
  }
  return props;
}

// Host history: one snapshot per applied op, capped (REWRITE-PLAN §4).
export class History {
  private stack: ProjectIR[] = [];
  private cursor = -1;
  private readonly cap: number;

  constructor(cap = 100) {
    this.cap = cap;
  }

  public push(ir: ProjectIR): void {
    this.stack.splice(this.cursor + 1);
    this.stack.push(structuredClone(ir));
    if (this.stack.length > this.cap) {
      this.stack.shift();
    }
    this.cursor = this.stack.length - 1;
  }

  public undo(): ProjectIR | undefined {
    if (this.cursor <= 0) {
      return undefined;
    }
    this.cursor -= 1;
    return structuredClone(this.stack[this.cursor]);
  }

  public redo(): ProjectIR | undefined {
    if (this.cursor >= this.stack.length - 1) {
      return undefined;
    }
    this.cursor += 1;
    return structuredClone(this.stack[this.cursor]);
  }

  public get canUndo(): boolean {
    return this.cursor > 0;
  }

  public get canRedo(): boolean {
    return this.cursor < this.stack.length - 1;
  }
}
