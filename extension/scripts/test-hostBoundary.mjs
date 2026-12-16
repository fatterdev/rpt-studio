// PR8 — webview → host message boundary.
//
// Every panel/editor message is a closed, bounded schema before it can mutate
// the IR or trigger a write. This test pins the positive shapes and the
// negative cases the audit requires: unknown key, oversized payload and path
// traversal (plus dangerous keys, deep nesting, invalid commands and remote
// asset sources).
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-host-boundary-"));
const bundle = path.join(tmp, "webviewMessages.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "webviewMessages.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const messages = await import(url.pathToFileURL(bundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const accepts = (name, parser, value) => {
  const result = parser(value);
  check(name, result.ok === true, result.ok ? "" : result.reason);
};
const rejects = (name, parser, value, needle) => {
  const result = parser(value);
  check(
    name,
    result.ok === false && (needle === undefined || result.reason.includes(needle)),
    result.ok ? "accepted" : result.reason
  );
};

const designer = messages.parseDesignerMessage;
const preview = messages.parsePreviewMessage;
const losses = messages.parseLossesMessage;
const props = messages.parsePropsMessage;

// ── positive shapes ─────────────────────────────────────────────────────────
accepts("designer ready", designer, { type: "ready" });
accepts("designer save", designer, { type: "save" });
accepts("designer history", designer, { type: "history", dir: "undo" });
accepts("designer selection", designer, { type: "selectionChanged", id: null });
accepts("designer selection with component", designer, {
  type: "selectionChanged",
  id: "n1",
  componentType: "Text",
});
accepts("designer insertHere", designer, {
  type: "insertHere",
  parentId: "n1",
  index: 0,
  anchorId: "n2",
});
accepts("designer insertHere with structured-clone undefined", designer, {
  type: "insertHere",
  parentId: undefined,
  index: undefined,
  anchorId: undefined,
});
accepts("designer insertModel", designer, {
  type: "insertModel",
  path: "Rows.Amount",
  kind: "field",
});
accepts("designer insertModelAt", designer, {
  type: "insertModelAt",
  path: "Rows",
  kind: "collection",
  parentId: null,
  index: null,
  frame: { x: 0, y: 0, width: 100, height: 20 },
});
accepts("designer edit insert", designer, {
  type: "edit",
  op: {
    op: "insert",
    block: "Field",
    parentId: null,
    index: null,
    fieldPath: "Rows.Amount",
    collectionPath: "Rows",
    alias: "rows",
  },
});
accepts("designer edit setProps with data URI", designer, {
  type: "edit",
  op: {
    op: "setProps",
    id: "n1",
    values: { source: "data:image/png;base64,AAAA" },
  },
});
accepts("designer edit setProps with asset path", designer, {
  type: "edit",
  op: { op: "setProps", id: "n1", values: { source: "assets/logo.png" } },
});
accepts("designer edit move", designer, {
  type: "edit",
  op: { op: "move", id: "n1", parentId: "n2", index: 1 },
});
accepts("designer edit wrap", designer, {
  type: "edit",
  op: { op: "wrap", id: "n1", block: "Repeat", repeat: { collectionPath: "Rows", alias: "rows" } },
});
accepts("designer edit resolveLoss", designer, {
  type: "edit",
  op: {
    op: "resolveLoss",
    occurrenceId: "0123456789abcdef",
    patch: { kind: "binding" },
  },
});
accepts("designer command", designer, {
  type: "command",
  command: "rpt-studio.toggleGrid",
});
accepts("designer chunk error", designer, {
  type: "command",
  command: "rpt-studio.chunkError",
  detail: "pagination failed",
});
accepts("preview ready", preview, { type: "ready" });
accepts("preview savePdf", preview, { type: "savePdf" });
accepts("losses ready", losses, { type: "ready" });
accepts("losses jump", losses, { type: "jump", id: "n1" });
accepts("losses resolve", losses, {
  type: "resolve",
  occurrenceId: "0123456789abcdef",
  patch: { kind: "format" },
});
accepts("props ready", props, { type: "ready" });
accepts("props focus", props, { type: "focus" });
accepts("props apply", props, {
  type: "applyProps",
  id: "n1",
  props: { fieldPath: "Rows.Amount", label: "Amount" },
});
accepts("props image asset", props, {
  type: "applyProps",
  id: "n1",
  props: { source: "assets/logo.png" },
});

// ── unknown keys (closed schemas) ───────────────────────────────────────────
rejects("designer: unknown top-level key", designer, { type: "ready", extra: true }, "unknown key");
rejects("designer: host-only ir key is refused", designer, {
  type: "edit",
  ir: { schemaVersion: "2" },
}, "unknown key");
rejects("designer: unknown op key", designer, {
  type: "edit",
  op: { op: "remove", id: "n1", extra: 1 },
}, "unknown key");
rejects("preview: unknown key", preview, { type: "savePdf", path: "../../evil" }, "unknown key");
rejects("losses: unknown key", losses, { type: "ready", patch: {} }, "unknown key");
rejects("props: unknown key", props, { type: "ready", props: {} }, "unknown key");

// ── path traversal and the PR11 path rules ─────────────────────────────────
for (const evil of [
  "../evil",
  "../../etc/passwd",
  "/absolute",
  "C:\\evil",
  "assets/../../evil",
  "assets\\evil",
  "assets//evil",
  "a..b",
]) {
  rejects(
    `designer: model path traversal ${JSON.stringify(evil)}`,
    designer,
    { type: "insertModel", path: evil, kind: "field" },
    "path"
  );
  rejects(
    `props: field path traversal ${JSON.stringify(evil)}`,
    props,
    { type: "applyProps", id: "n1", props: { fieldPath: evil } },
    "props.fieldPath"
  );
}
rejects("designer: traversal in parentId", designer, {
  type: "insertHere",
  parentId: "../evil",
  index: 0,
}, "parentId");
rejects("designer: traversal in anchorId", designer, {
  type: "insertHere",
  parentId: null,
  index: 0,
  anchorId: "../evil",
}, "anchorId");
rejects("designer: traversal in an op id", designer, {
  type: "edit",
  op: { op: "remove", id: "../evil" },
}, "id");
rejects("designer: traversal in a field binding", designer, {
  type: "edit",
  op: { op: "insert", block: "Field", parentId: null, index: null, fieldPath: "../evil" },
}, "op.fieldPath");
rejects("designer: traversal in a wrapped repeat", designer, {
  type: "edit",
  op: {
    op: "wrap",
    id: "n1",
    block: "Repeat",
    repeat: { collectionPath: "../evil", alias: "rows" },
  },
}, "op.repeat.collectionPath");
rejects("designer: traversal in a wrapped condition", designer, {
  type: "edit",
  op: {
    op: "wrap",
    id: "n1",
    block: "Conditional",
    condition: { fieldPath: "../evil", operator: "truthy" },
  },
}, "op.condition.fieldPath");
rejects("props: traversal in an asset source", props, {
  type: "applyProps",
  id: "n1",
  props: { source: "../../etc/passwd" },
}, "props.source");
rejects("props: remote asset source", props, {
  type: "applyProps",
  id: "n1",
  props: { source: "https://evil.example/x.png" },
}, "remote");
rejects("losses: traversal in a jump id", losses, { type: "jump", id: "../evil" }, "id");

// ── size and shape limits ──────────────────────────────────────────────────
rejects(
  "designer: oversized string",
  designer,
  {
    type: "edit",
    op: { op: "setProps", id: "n1", values: { text: "x".repeat(25 * 1024 * 1024) } },
  },
  "longer than"
);
rejects(
  "props: oversized panel payload",
  props,
  { type: "applyProps", id: "n1", props: { text: "x".repeat(2 * 1024 * 1024) } },
  "longer than"
);
const deep = { type: "applyProps", id: "n1", props: {} };
let cursor = deep.props;
for (let index = 0; index < 40; index += 1) {
  cursor.next = {};
  cursor = cursor.next;
}
rejects("props: deep nesting", props, deep, "nested");
rejects("props: non-finite number", props, {
  type: "applyProps",
  id: "n1",
  props: { frame: { x: Number.NaN, y: 0, width: 1, height: 1 } },
}, "finite");
rejects("props: negative frame size", props, {
  type: "applyProps",
  id: "n1",
  props: { frame: { x: 0, y: 0, width: -1, height: 1 } },
}, "non-negative");
rejects("designer: unknown command", designer, {
  type: "command",
  command: "workbench.action.terminal.new",
}, "not allowed");
rejects("designer: detail on a non-chunk command", designer, {
  type: "command",
  command: "rpt-studio.toggleGrid",
  detail: "x",
}, "detail");
rejects("designer: unknown message type", designer, { type: "eval", source: "x" }, "unknown message type");
rejects("designer: unknown block", designer, {
  type: "edit",
  op: { op: "insert", block: "Script", parentId: null, index: null },
}, "block");
rejects("losses: unknown patch kind", losses, {
  type: "resolve",
  occurrenceId: "0123456789abcdef",
  patch: { kind: "exec" },
}, "patch.kind");
rejects("losses: malformed occurrence id", losses, {
  type: "resolve",
  occurrenceId: "../../evil",
  patch: { kind: "binding" },
}, "occurrenceId");
rejects("designer: non-object", designer, "ready", "must be an object");

// A JSON-parsed `__proto__` key is an own key; the validator refuses it.
rejects(
  "designer: reserved __proto__ key",
  designer,
  JSON.parse('{"type":"edit","op":{"op":"setProps","id":"n1","values":{"__proto__":{"x":1}}}}'),
  "__proto__"
);
rejects(
  "props: reserved constructor key",
  props,
  JSON.parse('{"type":"applyProps","id":"n1","props":{"constructor":{"x":1}}}'),
  "reserved key"
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nhost boundary checks passed");
