// The neutral D019 model contract as a pure, `vscode`-free validator (D021).
// Project model files (`<model_dir>/<modelId>.model.json`) carry the exact
// `dataSources[].model` shape of `rpts-v2.md` §9.1: `{ version: 1, root }`.
// This is the host-side gate used before materializing a model into a report;
// the Rust core remains the authority on the IR document itself.
import type { IrDataModel, IrModelKind, IrModelNode } from "../ir";

/** Model ids match `^[A-Za-z0-9_-]+$` (the `<modelId>.model.json` file stem). */
export const MODEL_ID_PATTERN = /^[A-Za-z0-9_-]+$/;
export const MODEL_CONTRACT_VERSION = 1;
export const MODEL_MAX_DEPTH = 32;

const MODEL_NAME_PATTERN = /^(#text|[A-Za-z_@][A-Za-z0-9_@-]*)$/;
const MODEL_KINDS: readonly IrModelKind[] = [
  "object",
  "array",
  "string",
  "number",
  "date",
  "boolean",
  "mixed",
];

const MODEL_KEYS = new Set(["version", "root"]);
const NODE_KEYS = new Set([
  "name",
  "kind",
  "label",
  "description",
  "nullable",
  "sourcePath",
  "children",
  "item",
]);

/** One contract violation, located at a model path (`/root/children/1/name`). */
export interface ModelContractIssue {
  path: string;
  message: string;
}

export interface ModelContractResult {
  /** The normalized model (`version` defaults to 1) when valid. */
  model?: IrDataModel;
  issues: ModelContractIssue[];
}

/** `true` when `value` is a valid project model id. */
export function isModelId(value: unknown): value is string {
  return typeof value === "string" && MODEL_ID_PATTERN.test(value);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function isLeafKind(kind: IrModelKind): boolean {
  return kind !== "object" && kind !== "array";
}

function issue(issues: ModelContractIssue[], path: string, message: string): void {
  issues.push({ path, message });
}

function checkNode(
  value: unknown,
  path: string,
  depth: number,
  issues: ModelContractIssue[]
): void {
  if (depth > MODEL_MAX_DEPTH) {
    issue(
      issues,
      path,
      `model nests deeper than the supported depth (<= ${MODEL_MAX_DEPTH} levels, root = 1)`
    );
    return;
  }
  if (!isRecord(value)) {
    issue(issues, path, "model node must be an object");
    return;
  }
  for (const key of Object.keys(value)) {
    if (!NODE_KEYS.has(key)) {
      issue(issues, `${path}/${key}`, `unknown model node property "${key}"`);
    }
  }
  const name = value.name;
  if (typeof name !== "string" || !MODEL_NAME_PATTERN.test(name)) {
    issue(
      issues,
      `${path}/name`,
      "model node names must match ^[A-Za-z_@][A-Za-z0-9_@-]*$ or be #text"
    );
  }
  const kind = value.kind;
  if (typeof kind !== "string" || !(MODEL_KINDS as readonly string[]).includes(kind)) {
    issue(
      issues,
      `${path}/kind`,
      `unknown model kind ${JSON.stringify(kind)}; expected one of object|array|string|number|date|boolean|mixed`
    );
    return;
  }
  const modelKind = kind as IrModelKind;
  if (value.label !== undefined && typeof value.label !== "string") {
    issue(issues, `${path}/label`, "label must be a string");
  }
  if (value.description !== undefined && typeof value.description !== "string") {
    issue(issues, `${path}/description`, "description must be a string");
  }
  if (value.nullable !== undefined) {
    if (typeof value.nullable !== "boolean") {
      issue(issues, `${path}/nullable`, "nullable must be a boolean");
    } else if (value.nullable && !isLeafKind(modelKind)) {
      issue(
        issues,
        `${path}/nullable`,
        "nullable describes a leaf value; object/array nodes carry no nullable flag"
      );
    }
  }
  if (value.sourcePath !== undefined) {
    if (typeof value.sourcePath !== "string" || value.sourcePath.trim().length === 0) {
      issue(issues, `${path}/sourcePath`, "sourcePath must be a non-empty string when present");
    }
  }
  if (modelKind === "object") {
    if (value.item !== undefined) {
      issue(issues, `${path}/item`, "an object node carries children, never an item");
    }
    if (!Array.isArray(value.children) || value.children.length === 0) {
      issue(issues, `${path}/children`, "an object node requires non-empty children");
      return;
    }
    const seen = new Set<string>();
    value.children.forEach((child, index) => {
      const childPath = `${path}/children/${index}`;
      if (isRecord(child) && typeof child.name === "string") {
        if (seen.has(child.name)) {
          issue(
            issues,
            `${childPath}/name`,
            `duplicate sibling name ${JSON.stringify(child.name)}`
          );
        }
        seen.add(child.name);
      }
      checkNode(child, childPath, depth + 1, issues);
    });
  } else if (modelKind === "array") {
    if (value.children !== undefined) {
      issue(issues, `${path}/children`, "an array node carries its item, never children");
    }
    if (value.item === undefined) {
      issue(issues, `${path}`, "an array node requires its item shape");
      return;
    }
    checkNode(value.item, `${path}/item`, depth + 1, issues);
  } else {
    if (value.children !== undefined) {
      issue(issues, `${path}/children`, "a leaf node carries no children");
    }
    if (value.item !== undefined) {
      issue(issues, `${path}/item`, "a leaf node carries no item");
    }
  }
}

/**
 * Validates a parsed neutral model against the D019 contract (version 1,
 * names, closed kinds, children/item shape, sibling uniqueness, depth <= 32).
 * Never throws; an invalid value yields issues and no model.
 */
export function validateModelContract(value: unknown): ModelContractResult {
  const issues: ModelContractIssue[] = [];
  if (!isRecord(value)) {
    issue(issues, "", "model must be a JSON object");
    return { issues };
  }
  for (const key of Object.keys(value)) {
    if (!MODEL_KEYS.has(key)) {
      issue(issues, `/${key}`, `unknown model property "${key}"`);
    }
  }
  let version: unknown = value.version;
  if (version === undefined) {
    version = MODEL_CONTRACT_VERSION;
  }
  if (version !== MODEL_CONTRACT_VERSION) {
    issue(
      issues,
      "/version",
      `unsupported model contract version ${JSON.stringify(version)}; expected ${MODEL_CONTRACT_VERSION}`
    );
  }
  if (value.root === undefined) {
    issue(issues, "/root", "model requires a root node");
  } else {
    checkNode(value.root, "/root", 1, issues);
  }
  if (issues.length > 0) {
    return { issues };
  }
  return {
    model: {
      version: MODEL_CONTRACT_VERSION,
      root: value.root as IrModelNode,
    },
    issues,
  };
}
