// Autocomplete paths for the Props panel (D017 / WP27b). The IR has no array
// field type: collections come from the repeat sources already in the
// document, while scalar paths come from the declared fields plus every path
// the document already binds. Pure and vscode-free so the host and the tests
// share one implementation.
import { ProjectIR, walkNodes } from "./ir";

export interface DataSuggestions {
  /** Declared + already-bound scalar paths, sorted and unique. */
  fieldPaths: string[];
  /** Repeat collection paths already used by the document, sorted and unique. */
  collectionPaths: string[];
}

export function dataSuggestions(ir: ProjectIR): DataSuggestions {
  const fieldPaths = new Set<string>();
  const collectionPaths = new Set<string>();

  for (const field of ir.fields) {
    if (field.path) {
      fieldPaths.add(field.path);
    }
  }

  walkNodes(ir, (node) => {
    if (node.data?.fieldPath) {
      fieldPaths.add(node.data.fieldPath);
    }
    if (node.condition?.fieldPath) {
      fieldPaths.add(node.condition.fieldPath);
    }
    if (node.repeat?.collectionPath) {
      collectionPaths.add(node.repeat.collectionPath);
    }
  });

  const sort = (values: Set<string>): string[] =>
    [...values].sort((a, b) => a.localeCompare(b));

  return { fieldPaths: sort(fieldPaths), collectionPaths: sort(collectionPaths) };
}

/** A safe default loop alias for a collection path (WP30 wrap-in-repeat):
 * `order.lines` → `lines`; a leading digit or an empty tail becomes `item`. */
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
