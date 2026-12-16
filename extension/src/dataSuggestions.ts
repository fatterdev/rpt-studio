// Autocomplete paths for the Props panel (D017 / WP27b, D019 / DM3). The IR has
// no array field type: collections come from the repeat sources already in the
// document, while scalar paths come from the declared fields plus every path
// the document already binds. A declared data model adds the scoped model
// paths: root leaves at the root, alias-relative leaves inside a repeat.
// Pure and vscode-free so the host, the webview and the tests share one
// implementation.
import { ProjectIR } from "./ir";
import {
  ModelFieldSuggestion,
  scopedSuggestions,
} from "./modelTree";

export interface DataSuggestions {
  /** Declared + already-bound scalar paths, sorted and unique. */
  fieldPaths: string[];
  /** Repeat collection paths already used by the document, sorted and unique. */
  collectionPaths: string[];
  /** DM3: rich, scope-aware field suggestions (model first, manual extras last). */
  modelFields: ModelFieldSuggestion[];
  /** DM3: rich, scope-aware collection suggestions. */
  modelCollections: ModelFieldSuggestion[];
}

/**
 * The bindable paths in the scope of `nodeId` (the selected block): inside a
 * repeat the model leaves are alias-relative, at the root they are absolute.
 * Without a model the result is exactly the pre-DM3 document-wide list.
 */
export function dataSuggestions(
  ir: ProjectIR,
  nodeId?: string | null
): DataSuggestions {
  return scopedSuggestions(ir, nodeId ?? undefined);
}

/** A safe default loop alias for a collection path (WP30 wrap-in-repeat):
 * `order.lines` → `lines`; a leading digit or an empty tail becomes `item`.
 * The model-driven flows use `defaultAlias` (singularized) instead; this one
 * keeps the authored segment so existing wrap gestures are unchanged. */
export function aliasForPath(path: string): string {
  const last = path.split(".").pop() ?? "";
  const cleaned = last.replace(/[^A-Za-z0-9_]/g, "");
  return /^[A-Za-z_]/.test(cleaned) ? cleaned : "item";
}

/** The Data & bindings command boundary (WP27b): a tree item click passes the
 * path string, while a `view/item/context` menu passes the `RefsNode` itself.
 * Accept both shapes; anything else is not a field path. */
export function fieldPathFromArg(arg: unknown): string | undefined {
  if (typeof arg === "string") {
    return arg;
  }
  if (arg && typeof arg === "object") {
    const path = (arg as { path?: unknown }).path;
    if (typeof path === "string") {
      return path;
    }
  }
  return undefined;
}
