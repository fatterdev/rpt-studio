// Webview → host message boundary (PR8).
//
// Every message a webview posts is untrusted input: it is validated here
// before it can mutate the IR or trigger a write. The rules are closed
// schemas (unknown keys are rejected), bounded JSON (size, depth, key count,
// array length, string length), and the PR11 path rules (no traversal, no
// absolute paths, no drive letters, no backslashes, no control characters).
//
// Pure and `vscode`-free: `scripts/test-hostBoundary.mjs` bundles this module
// and exercises the negative cases (unknown key, oversized payload, path
// traversal) for every panel/editor.

import { BLOCK_ORDER, BlockType } from "./blocks";
import type { CanvasOp } from "./canvasOps";
import type { IrFrame } from "./ir";

/** The commands a canvas webview may ask the host to execute (closed set). */
export const DESIGNER_COMMANDS = new Set([
  "rpt-studio.toggleGrid",
  "rpt-studio.cycleUnit",
  "rpt-studio.focusProps",
  // DM3: the Fields panel's empty state opens the model import flow.
  "rpt-studio.importDataModel",
  // The chunker reports a failure; the host shows one warning per 10 s.
  "rpt-studio.chunkError",
]);

const CHUNK_ERROR_COMMAND = "rpt-studio.chunkError";

export interface ParseOk<T> {
  ok: true;
  value: T;
}

export interface ParseError {
  ok: false;
  reason: string;
}

export type ParseResult<T> = ParseOk<T> | ParseError;

interface Limits {
  maxBytes: number;
  maxDepth: number;
  maxKeys: number;
  maxArray: number;
  maxString: number;
  maxKeyLength: number;
}

// The designer carries one canvas op (a `setProps` may carry a data-URI image),
// so it gets the larger budget; the sidebar panels carry a patch or a props
// object and stay much smaller.
const DESIGNER_LIMITS: Limits = {
  maxBytes: 32 * 1024 * 1024,
  maxDepth: 32,
  maxKeys: 4096,
  maxArray: 20_000,
  maxString: 24 * 1024 * 1024,
  maxKeyLength: 1024,
};

const PANEL_LIMITS: Limits = {
  maxBytes: 1024 * 1024,
  maxDepth: 16,
  maxKeys: 512,
  maxArray: 2000,
  maxString: 512 * 1024,
  maxKeyLength: 256,
};

const TINY_LIMITS: Limits = {
  maxBytes: 4 * 1024,
  maxDepth: 4,
  maxKeys: 16,
  maxArray: 16,
  maxString: 512,
  maxKeyLength: 64,
};

const NODE_ID = /^[A-Za-z0-9_-]{1,128}$/;
const ALIAS = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const OCCURRENCE_ID = /^[0-9a-f]{16}$/;
const CONTROL = /[\u0000-\u001f\u007f]/;
const DRIVE = /^[A-Za-z]:[\\/]/;
const RELATIVE_SEGMENT = /^[A-Za-z0-9][A-Za-z0-9 ._~-]*$/;

const LOSS_PATCH_KINDS = new Set([
  "binding",
  "filter",
  "visibility",
  "chart",
  "crosstab",
  "format",
  "style",
  "param",
  "groupKey",
  "barcode",
]);

const BLOCKS = new Set<string>(BLOCK_ORDER);
const WRAP_BLOCKS = new Set(["Repeat", "Conditional"]);

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function invalid(reason: string): ParseError {
  return { ok: false, reason };
}

function ok<T>(value: T): ParseOk<T> {
  return { ok: true, value };
}

/** The bounded-JSON walk: rejects functions, cycles, dangerous keys and
 * anything above the panel's limits without serializing the whole message. */
function boundedJson(value: unknown, limits: Limits): string | undefined {
  const seen = new WeakSet<object>();
  let budget = limits.maxBytes;

  const spend = (amount: number): boolean => {
    budget -= amount;
    return budget >= 0;
  };

  const visit = (item: unknown, depth: number): string | undefined => {
    if (depth > limits.maxDepth) {
      return `the message is nested deeper than ${limits.maxDepth} levels`;
    }
    if (item === null) {
      return spend(4) ? undefined : "the message is too large";
    }
    switch (typeof item) {
      case "string":
        if (item.length > limits.maxString) {
          return `a string is longer than ${limits.maxString} characters`;
        }
        return spend(item.length + 2) ? undefined : "the message is too large";
      case "number":
        if (!Number.isFinite(item)) {
          return "the message contains a non-finite number";
        }
        return spend(8) ? undefined : "the message is too large";
      case "boolean":
        return spend(5) ? undefined : "the message is too large";
      case "undefined":
        // Structured clone preserves `undefined` object members; treat them as
        // absent, exactly like a missing key.
        return undefined;
      case "object": {
        if (seen.has(item)) {
          return "the message contains a cycle";
        }
        seen.add(item);
        if (Array.isArray(item)) {
          if (item.length > limits.maxArray) {
            return `an array is longer than ${limits.maxArray} items`;
          }
          for (const child of item) {
            const reason = visit(child, depth + 1);
            if (reason) {
              return reason;
            }
          }
          return spend(2) ? undefined : "the message is too large";
        }
        if (!isPlainObject(item)) {
          return "the message contains a non-plain object";
        }
        const keys = Object.keys(item);
        if (keys.length > limits.maxKeys) {
          return `an object has more than ${limits.maxKeys} keys`;
        }
        for (const key of keys) {
          if (key === "__proto__" || key === "constructor" || key === "prototype") {
            return `the message uses the reserved key ${JSON.stringify(key)}`;
          }
          if (key.length > limits.maxKeyLength) {
            return `an object key is longer than ${limits.maxKeyLength} characters`;
          }
          if (!spend(key.length + 4)) {
            return "the message is too large";
          }
          const reason = visit(item[key], depth + 1);
          if (reason) {
            return reason;
          }
        }
        return undefined;
      }
      default:
        return `the message contains an unsupported ${typeof item} value`;
    }
  };

  return visit(value, 0);
}

function closed(object: Record<string, unknown>, allowed: string[]): string | undefined {
  const permitted = new Set(allowed);
  for (const key of Object.keys(object)) {
    if (!permitted.has(key)) {
      return `unknown key ${JSON.stringify(key)}`;
    }
  }
  return undefined;
}

function requiredString(
  object: Record<string, unknown>,
  key: string,
  max: number
): string | ParseError {
  const value = object[key];
  if (typeof value !== "string") {
    return invalid(`"${key}" must be a string`);
  }
  if (value.length === 0 || value.length > max) {
    return invalid(`"${key}" must be 1..${max} characters`);
  }
  if (CONTROL.test(value)) {
    return invalid(`"${key}" contains a control character`);
  }
  return value;
}

function optionalString(
  object: Record<string, unknown>,
  key: string,
  max: number
): string | undefined | ParseError {
  if (object[key] === undefined) {
    return undefined;
  }
  return requiredString(object, key, max);
}

function optionalNullableString(
  object: Record<string, unknown>,
  key: string,
  max: number
): string | null | undefined | ParseError {
  if (object[key] === undefined || object[key] === null) {
    return object[key] === null ? null : undefined;
  }
  return requiredString(object, key, max);
}

function isParseError(value: unknown): value is ParseError {
  return isPlainObject(value) && value.ok === false && typeof value.reason === "string";
}

function nodeId(object: Record<string, unknown>, key: string): string | ParseError {
  const value = requiredString(object, key, 128);
  if (isParseError(value)) {
    return value;
  }
  if (!NODE_ID.test(value)) {
    return invalid(`"${key}" must match ${NODE_ID}`);
  }
  return value;
}

function optionalNodeId(
  object: Record<string, unknown>,
  key: string
): string | null | undefined | ParseError {
  const value = optionalNullableString(object, key, 128);
  if (value === undefined || value === null || isParseError(value)) {
    return value;
  }
  if (!NODE_ID.test(value)) {
    return invalid(`"${key}" must match ${NODE_ID}`);
  }
  return value;
}

/**
 * A model/field path (dot-separated) or a reportset-relative asset path. The
 * traversal rules are the PR11 ones: no `..` segment, no absolute path, no
 * drive letter, no backslash, no control character.
 */
function dataPath(value: string, field: string): string | undefined {
  if (value.length === 0 || value.length > 1024) {
    return `"${field}" must be 1..1024 characters`;
  }
  if (CONTROL.test(value)) {
    return `"${field}" contains a control character`;
  }
  if (value.startsWith("/") || value.startsWith("\\")) {
    return `"${field}" must be relative (no leading slash)`;
  }
  if (DRIVE.test(value)) {
    return `"${field}" must not be a drive path`;
  }
  if (value.includes("\\")) {
    return `"${field}" must use forward slashes only`;
  }
  const segments = value.split(/[./]/);
  if (segments.some((segment) => segment === "..")) {
    return `"${field}" must not contain a '..' segment`;
  }
  if (segments.some((segment) => segment.length === 0)) {
    return `"${field}" must not contain an empty segment`;
  }
  return undefined;
}

/** The closed asset-source grammar of rptz §3 plus the `data:` URI form. */
function assetSource(value: string, field: string): string | undefined {
  if (value.startsWith("data:")) {
    return value.length <= 24 * 1024 * 1024
      ? undefined
      : `"${field}" carries a data URI above 24 MiB`;
  }
  if (/^[A-Za-z][A-Za-z0-9+.-]*:/.test(value)) {
    return `"${field}" must be a relative path or a data: URI (remote URLs are not allowed)`;
  }
  const reason = dataPath(value, field);
  if (reason) {
    return reason;
  }
  const segments = value.split("/");
  if (segments.length < 2 || segments[0] !== "assets") {
    return `"${field}" must be under assets/`;
  }
  for (const segment of segments.slice(1)) {
    if (!RELATIVE_SEGMENT.test(segment)) {
      return `"${field}" has an invalid path segment`;
    }
  }
  return undefined;
}

function optionalIndex(object: Record<string, unknown>, key: string): number | null | ParseError {
  const value = object[key];
  if (value === undefined || value === null) {
    return null;
  }
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 1_000_000) {
    return invalid(`"${key}" must be a non-negative integer or null`);
  }
  return value;
}

function frame(value: unknown, field: string): IrFrame | ParseError {
  if (!isPlainObject(value)) {
    return invalid(`"${field}" must be an object`);
  }
  const unknown = closed(value, ["x", "y", "width", "height"]);
  if (unknown) {
    return invalid(`"${field}": ${unknown}`);
  }
  const numbers: Record<string, number> = {};
  for (const key of ["x", "y", "width", "height"]) {
    const item = value[key];
    if (typeof item !== "number" || !Number.isFinite(item) || Math.abs(item) > 1_000_000) {
      return invalid(`"${field}.${key}" must be a finite number`);
    }
    numbers[key] = item;
  }
  if (numbers.width < 0 || numbers.height < 0) {
    return invalid(`"${field}" width and height must be non-negative`);
  }
  return {
    x: numbers.x,
    y: numbers.y,
    width: numbers.width,
    height: numbers.height,
  };
}

function propsObject(value: unknown, field: string): Record<string, unknown> | ParseError {
  if (!isPlainObject(value)) {
    return invalid(`"${field}" must be an object`);
  }
  for (const [key, item] of Object.entries(value)) {
    if (item === undefined) {
      continue;
    }
    if (
      key === "fieldPath" ||
      key === "collectionPath" ||
      key === "path" ||
      key === "source" ||
      key.endsWith("Source")
    ) {
      if (typeof item !== "string") {
        return invalid(`"${field}.${key}" must be a string`);
      }
      const reason =
        key === "source" || key.endsWith("Source")
          ? assetSource(item, `${field}.${key}`)
          : dataPath(item, `${field}.${key}`);
      if (reason) {
        return invalid(reason);
      }
    }
    if (key === "frame") {
      const parsed = frame(item, `${field}.frame`);
      if (isParseError(parsed)) {
        return parsed;
      }
    }
    if (key === "data" && isPlainObject(item)) {
      const nested = propsObject(item, `${field}.data`);
      if (isParseError(nested)) {
        return nested;
      }
    }
  }
  return value;
}

function lossPatch(value: unknown): Record<string, unknown> | ParseError {
  if (!isPlainObject(value)) {
    return invalid('"patch" must be an object');
  }
  const kind = value.kind;
  if (typeof kind !== "string" || !LOSS_PATCH_KINDS.has(kind)) {
    return invalid(`"patch.kind" must be one of ${[...LOSS_PATCH_KINDS].join(", ")}`);
  }
  return value;
}

function canvasOp(value: unknown): CanvasOp | ParseError {
  if (!isPlainObject(value)) {
    return invalid('"op" must be an object');
  }
  const op = value.op;
  if (typeof op !== "string") {
    return invalid('"op.op" must be a string');
  }
  const allowed: Record<string, string[]> = {
    insert: ["op", "block", "parentId", "index", "frame", "fieldPath", "collectionPath", "alias"],
    move: ["op", "id", "parentId", "index"],
    remove: ["op", "id"],
    duplicate: ["op", "id"],
    setDataSource: ["op", "id", "kind", "description", "model"],
    wrap: ["op", "id", "block", "repeat", "condition"],
    setProps: ["op", "id", "values"],
    resolveLoss: ["op", "occurrenceId", "patch"],
  };
  const permitted = allowed[op];
  if (!permitted) {
    return invalid(`unknown canvas op ${JSON.stringify(op)}`);
  }
  const unknown = closed(value, permitted);
  if (unknown) {
    return invalid(`"op": ${unknown}`);
  }

  switch (op) {
    case "insert": {
      if (typeof value.block !== "string" || !BLOCKS.has(value.block)) {
        return invalid('"op.block" is not a known block type');
      }
      const parentId = optionalNodeId(value, "parentId");
      if (isParseError(parentId)) {
        return parentId;
      }
      const index = optionalIndex(value, "index");
      if (isParseError(index)) {
        return index;
      }
      if (value.frame !== undefined) {
        const parsed = frame(value.frame, "op.frame");
        if (isParseError(parsed)) {
          return parsed;
        }
      }
      for (const key of ["fieldPath", "collectionPath"] as const) {
        const path = optionalString(value, key, 1024);
        if (isParseError(path)) {
          return path;
        }
        if (path !== undefined) {
          const reason = dataPath(path, `op.${key}`);
          if (reason) {
            return invalid(reason);
          }
        }
      }
      const alias = optionalString(value, "alias", 128);
      if (isParseError(alias)) {
        return alias;
      }
      if (alias !== undefined && !ALIAS.test(alias)) {
        return invalid(`"op.alias" must match ${ALIAS}`);
      }
      return value as unknown as CanvasOp;
    }
    case "move": {
      const id = nodeId(value, "id");
      if (isParseError(id)) {
        return id;
      }
      const parentId = optionalNodeId(value, "parentId");
      if (isParseError(parentId)) {
        return parentId;
      }
      const index = optionalIndex(value, "index");
      if (isParseError(index)) {
        return index;
      }
      return value as unknown as CanvasOp;
    }
    case "remove":
    case "duplicate": {
      const id = nodeId(value, "id");
      if (isParseError(id)) {
        return id;
      }
      return value as unknown as CanvasOp;
    }
    case "setDataSource": {
      const id = nodeId(value, "id");
      if (isParseError(id)) {
        return id;
      }
      const kind = optionalString(value, "kind", 128);
      if (isParseError(kind)) {
        return kind;
      }
      const description = optionalString(value, "description", 4096);
      if (isParseError(description)) {
        return description;
      }
      if (value.model !== undefined && value.model !== null && !isPlainObject(value.model)) {
        return invalid('"op.model" must be an object or null');
      }
      return value as unknown as CanvasOp;
    }
    case "wrap": {
      const id = nodeId(value, "id");
      if (isParseError(id)) {
        return id;
      }
      if (typeof value.block !== "string" || !WRAP_BLOCKS.has(value.block)) {
        return invalid('"op.block" must be "Repeat" or "Conditional"');
      }
      if (value.repeat !== undefined) {
        if (!isPlainObject(value.repeat)) {
          return invalid('"op.repeat" must be an object');
        }
        const collectionPath = requiredString(value.repeat, "collectionPath", 1024);
        if (isParseError(collectionPath)) {
          return collectionPath;
        }
        const reason = dataPath(collectionPath, "op.repeat.collectionPath");
        if (reason) {
          return invalid(reason);
        }
        const alias = requiredString(value.repeat, "alias", 128);
        if (isParseError(alias)) {
          return alias;
        }
        if (!ALIAS.test(alias)) {
          return invalid(`"op.repeat.alias" must match ${ALIAS}`);
        }
      }
      if (value.condition !== undefined) {
        if (!isPlainObject(value.condition)) {
          return invalid('"op.condition" must be an object');
        }
        const fieldPath = requiredString(value.condition, "fieldPath", 1024);
        if (isParseError(fieldPath)) {
          return fieldPath;
        }
        const reason = dataPath(fieldPath, "op.condition.fieldPath");
        if (reason) {
          return invalid(reason);
        }
        const operator = requiredString(value.condition, "operator", 64);
        if (isParseError(operator)) {
          return operator;
        }
      }
      return value as unknown as CanvasOp;
    }
    case "setProps": {
      const id = nodeId(value, "id");
      if (isParseError(id)) {
        return id;
      }
      const props = propsObject(value.values, "op.values");
      if (isParseError(props)) {
        return props;
      }
      return value as unknown as CanvasOp;
    }
    case "resolveLoss": {
      const occurrenceId = requiredString(value, "occurrenceId", 64);
      if (isParseError(occurrenceId)) {
        return occurrenceId;
      }
      if (!OCCURRENCE_ID.test(occurrenceId)) {
        return invalid(`"op.occurrenceId" must match ${OCCURRENCE_ID}`);
      }
      const patch = lossPatch(value.patch);
      if (isParseError(patch)) {
        return patch;
      }
      return value as unknown as CanvasOp;
    }
    default:
      return invalid(`unknown canvas op ${JSON.stringify(op)}`);
  }
}

// ── designer ────────────────────────────────────────────────────────────────

export type DesignerInboundMessage =
  | { type: "ready" }
  | { type: "edit"; op: CanvasOp }
  | { type: "insertModel"; path: string; kind: "field" | "collection" }
  | {
      type: "insertModelAt";
      path: string;
      kind: "field" | "collection";
      parentId: string | null;
      index: number | null;
      frame?: IrFrame;
    }
  | { type: "selectionChanged"; id: string | null; componentType?: string }
  | {
      type: "insertHere";
      parentId: string | null;
      index: number | null;
      anchorId?: string;
    }
  | { type: "save" }
  | { type: "history"; dir: "undo" | "redo" }
  | { type: "pickImage"; id: string }
  | { type: "command"; command: string; detail?: string };

function modelKind(value: unknown): "field" | "collection" | ParseError {
  if (value === undefined || value === null) {
    return "field";
  }
  if (value === "field" || value === "collection") {
    return value;
  }
  return invalid('"kind" must be "field" or "collection"');
}

export function parseDesignerMessage(raw: unknown): ParseResult<DesignerInboundMessage> {
  const bounded = boundedJson(raw, DESIGNER_LIMITS);
  if (bounded) {
    return invalid(bounded);
  }
  if (!isPlainObject(raw)) {
    return invalid("the message must be an object");
  }
  if (typeof raw.type !== "string") {
    return invalid('"type" must be a string');
  }

  switch (raw.type) {
    case "ready": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "ready" });
    }
    case "save": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "save" });
    }
    case "edit": {
      const unknown = closed(raw, ["type", "op"]);
      if (unknown) {
        return invalid(unknown);
      }
      const op = canvasOp(raw.op);
      return isParseError(op) ? op : ok({ type: "edit", op });
    }
    case "insertModel": {
      const unknown = closed(raw, ["type", "path", "kind"]);
      if (unknown) {
        return invalid(unknown);
      }
      const path = requiredString(raw, "path", 1024);
      if (isParseError(path)) {
        return path;
      }
      const reason = dataPath(path, "path");
      if (reason) {
        return invalid(reason);
      }
      const kind = modelKind(raw.kind);
      return isParseError(kind) ? kind : ok({ type: "insertModel", path, kind });
    }
    case "insertModelAt": {
      const unknown = closed(raw, ["type", "path", "kind", "parentId", "index", "frame"]);
      if (unknown) {
        return invalid(unknown);
      }
      const path = requiredString(raw, "path", 1024);
      if (isParseError(path)) {
        return path;
      }
      const reason = dataPath(path, "path");
      if (reason) {
        return invalid(reason);
      }
      const kind = modelKind(raw.kind);
      if (isParseError(kind)) {
        return kind;
      }
      const parentId = optionalNodeId(raw, "parentId");
      if (isParseError(parentId)) {
        return parentId;
      }
      const index = optionalIndex(raw, "index");
      if (isParseError(index)) {
        return index;
      }
      let parsedFrame: IrFrame | undefined;
      if (raw.frame !== undefined) {
        const candidate = frame(raw.frame, "frame");
        if (isParseError(candidate)) {
          return candidate;
        }
        parsedFrame = candidate;
      }
      return ok({
        type: "insertModelAt",
        path,
        kind,
        parentId: parentId ?? null,
        index,
        ...(parsedFrame ? { frame: parsedFrame } : {}),
      });
    }
    case "selectionChanged": {
      const unknown = closed(raw, ["type", "id", "componentType"]);
      if (unknown) {
        return invalid(unknown);
      }
      const id = optionalNodeId(raw, "id");
      if (isParseError(id)) {
        return id;
      }
      const componentType = optionalString(raw, "componentType", 64);
      if (isParseError(componentType)) {
        return componentType;
      }
      return ok({
        type: "selectionChanged",
        id: id ?? null,
        ...(componentType !== undefined ? { componentType } : {}),
      });
    }
    case "insertHere": {
      const unknown = closed(raw, ["type", "parentId", "index", "anchorId"]);
      if (unknown) {
        return invalid(unknown);
      }
      const parentId = optionalNodeId(raw, "parentId");
      if (isParseError(parentId)) {
        return parentId;
      }
      const index = optionalIndex(raw, "index");
      if (isParseError(index)) {
        return index;
      }
      const anchorId = optionalNodeId(raw, "anchorId");
      if (isParseError(anchorId)) {
        return anchorId;
      }
      return ok({
        type: "insertHere",
        parentId: parentId ?? null,
        index,
        ...(anchorId !== undefined && anchorId !== null ? { anchorId } : {}),
      });
    }
    case "history": {
      const unknown = closed(raw, ["type", "dir"]);
      if (unknown) {
        return invalid(unknown);
      }
      if (raw.dir !== "undo" && raw.dir !== "redo") {
        return invalid('"dir" must be "undo" or "redo"');
      }
      return ok({ type: "history", dir: raw.dir });
    }
    case "pickImage": {
      // D020 / WP33: the empty-Image badge asks the host to open the picker.
      const unknown = closed(raw, ["type", "id"]);
      if (unknown) {
        return invalid(unknown);
      }
      const id = nodeId(raw, "id");
      return isParseError(id) ? id : ok({ type: "pickImage", id });
    }
    case "command": {
      const unknown = closed(raw, ["type", "command", "detail"]);
      if (unknown) {
        return invalid(unknown);
      }
      const command = requiredString(raw, "command", 128);
      if (isParseError(command)) {
        return command;
      }
      if (!DESIGNER_COMMANDS.has(command)) {
        return invalid(`command ${JSON.stringify(command)} is not allowed`);
      }
      if (raw.detail !== undefined && command !== CHUNK_ERROR_COMMAND) {
        return invalid('"detail" is only accepted for rpt-studio.chunkError');
      }
      const detail = optionalString(raw, "detail", 64 * 1024);
      if (isParseError(detail)) {
        return detail;
      }
      return ok({
        type: "command",
        command,
        ...(detail !== undefined ? { detail } : {}),
      });
    }
    default:
      return invalid(`unknown message type ${JSON.stringify(raw.type)}`);
  }
}

// ── preview ─────────────────────────────────────────────────────────────────

export interface PreviewLogEntryMessage {
  stage: string;
  level: "info" | "warning" | "error";
  ms?: number;
  code?: string;
  nodeId?: string;
  message: string;
}

export type PreviewInboundMessage =
  | { type: "ready" }
  | { type: "savePdf" }
  | { type: "goToBlock"; id: string }
  | { type: "copyDiagnostics" }
  | { type: "openOutput" }
  | { type: "log"; entries: PreviewLogEntryMessage[] };

function previewLogEntries(raw: unknown): PreviewLogEntryMessage[] | ParseError {
  if (!Array.isArray(raw)) {
    return invalid('"entries" must be an array');
  }
  if (raw.length > 200) {
    return invalid('"entries" carries more than 200 items');
  }
  const entries: PreviewLogEntryMessage[] = [];
  for (const item of raw) {
    if (!isPlainObject(item)) {
      return invalid("a log entry must be an object");
    }
    const unknown = closed(item, ["stage", "level", "ms", "code", "nodeId", "message"]);
    if (unknown) {
      return invalid(unknown);
    }
    const stage = requiredString(item, "stage", 32);
    if (isParseError(stage)) {
      return stage;
    }
    if (item.level !== "info" && item.level !== "warning" && item.level !== "error") {
      return invalid('"level" must be info, warning or error');
    }
    let ms: number | undefined;
    if (item.ms !== undefined) {
      if (typeof item.ms !== "number" || !Number.isFinite(item.ms) || item.ms < 0 || item.ms > 3_600_000) {
        return invalid('"ms" must be a finite non-negative number');
      }
      ms = item.ms;
    }
    const code = optionalString(item, "code", 64);
    if (isParseError(code)) {
      return code;
    }
    const node = optionalNodeId(item, "nodeId");
    if (isParseError(node)) {
      return node;
    }
    const message = requiredString(item, "message", 1024);
    if (isParseError(message)) {
      return message;
    }
    entries.push({
      stage,
      level: item.level,
      ...(ms !== undefined ? { ms } : {}),
      ...(code !== undefined ? { code } : {}),
      ...(node !== undefined && node !== null ? { nodeId: node } : {}),
      message,
    });
  }
  return entries;
}

export function parsePreviewMessage(raw: unknown): ParseResult<PreviewInboundMessage> {
  const bounded = boundedJson(raw, PANEL_LIMITS);
  if (bounded) {
    return invalid(bounded);
  }
  if (!isPlainObject(raw) || typeof raw.type !== "string") {
    return invalid("the message must be an object with a string type");
  }
  switch (raw.type) {
    case "ready": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "ready" });
    }
    case "savePdf": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "savePdf" });
    }
    case "copyDiagnostics": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "copyDiagnostics" });
    }
    case "openOutput": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "openOutput" });
    }
    case "goToBlock": {
      const unknown = closed(raw, ["type", "id"]);
      if (unknown) {
        return invalid(unknown);
      }
      const id = nodeId(raw, "id");
      return isParseError(id) ? id : ok({ type: "goToBlock", id });
    }
    case "log": {
      const unknown = closed(raw, ["type", "entries"]);
      if (unknown) {
        return invalid(unknown);
      }
      const entries = previewLogEntries(raw.entries);
      return isParseError(entries) ? entries : ok({ type: "log", entries });
    }
    default:
      return invalid(`unknown preview message ${JSON.stringify(raw.type)}`);
  }
}

// ── losses ──────────────────────────────────────────────────────────────────

export type LossesInboundMessage =
  | { type: "ready" }
  | { type: "jump"; id: string }
  | { type: "resolve"; occurrenceId: string; patch: unknown };

export function parseLossesMessage(raw: unknown): ParseResult<LossesInboundMessage> {
  const bounded = boundedJson(raw, PANEL_LIMITS);
  if (bounded) {
    return invalid(bounded);
  }
  if (!isPlainObject(raw) || typeof raw.type !== "string") {
    return invalid("the message must be an object with a string type");
  }
  switch (raw.type) {
    case "ready": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "ready" });
    }
    case "jump": {
      const unknown = closed(raw, ["type", "id"]);
      if (unknown) {
        return invalid(unknown);
      }
      const id = nodeId(raw, "id");
      return isParseError(id) ? id : ok({ type: "jump", id });
    }
    case "resolve": {
      const unknown = closed(raw, ["type", "occurrenceId", "patch"]);
      if (unknown) {
        return invalid(unknown);
      }
      const occurrenceId = requiredString(raw, "occurrenceId", 64);
      if (isParseError(occurrenceId)) {
        return occurrenceId;
      }
      if (!OCCURRENCE_ID.test(occurrenceId)) {
        return invalid(`"occurrenceId" must match ${OCCURRENCE_ID}`);
      }
      const patch = lossPatch(raw.patch);
      if (isParseError(patch)) {
        return patch;
      }
      return ok({ type: "resolve", occurrenceId, patch });
    }
    default:
      return invalid(`unknown losses message ${JSON.stringify(raw.type)}`);
  }
}

// ── props ───────────────────────────────────────────────────────────────────

export type PropsInboundMessage =
  | { type: "ready" }
  | { type: "focus" }
  | {
      type: "assetCommand";
      command: "add" | "replace" | "reveal" | "delete";
      id: string;
      source?: string;
    }
  | { type: "applyProps"; id: string; props: Record<string, unknown> };

export function parsePropsMessage(raw: unknown): ParseResult<PropsInboundMessage> {
  const bounded = boundedJson(raw, PANEL_LIMITS);
  if (bounded) {
    return invalid(bounded);
  }
  if (!isPlainObject(raw) || typeof raw.type !== "string") {
    return invalid("the message must be an object with a string type");
  }
  switch (raw.type) {
    case "ready": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "ready" });
    }
    case "focus": {
      const unknown = closed(raw, ["type"]);
      return unknown ? invalid(unknown) : ok({ type: "focus" });
    }
    case "assetCommand": {
      // D020 / WP33: the Props picker asks the host to add/replace/reveal/delete.
      const unknown = closed(raw, ["type", "command", "id", "source"]);
      if (unknown) {
        return invalid(unknown);
      }
      if (
        raw.command !== "add" &&
        raw.command !== "replace" &&
        raw.command !== "reveal" &&
        raw.command !== "delete"
      ) {
        return invalid('"command" must be add, replace, reveal or delete');
      }
      const id = nodeId(raw, "id");
      if (isParseError(id)) {
        return id;
      }
      const source = optionalString(raw, "source", 1024);
      if (isParseError(source)) {
        return source;
      }
      if (source !== undefined) {
        if (source.startsWith("data:")) {
          return invalid('"source" must be an assets/ path');
        }
        const reason = assetSource(source, "source");
        if (reason) {
          return invalid(reason);
        }
      }
      return ok({
        type: "assetCommand",
        command: raw.command,
        id,
        ...(source !== undefined ? { source } : {}),
      });
    }
    case "applyProps": {
      const unknown = closed(raw, ["type", "id", "props"]);
      if (unknown) {
        return invalid(unknown);
      }
      const id = nodeId(raw, "id");
      if (isParseError(id)) {
        return id;
      }
      const props = propsObject(raw.props, "props");
      if (isParseError(props)) {
        return props;
      }
      return ok({ type: "applyProps", id, props });
    }
    default:
      return invalid(`unknown props message ${JSON.stringify(raw.type)}`);
  }
}
