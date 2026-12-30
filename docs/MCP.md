# MCP server — the report lifecycle for AI agents

`rpt-studio` ships a **Model Context Protocol** server over stdio (D015 / WP22).
It lets an AI agent create, edit, validate, render and package reportsets end
to end. The server is plain Node: it never imports `vscode`, and the VS Code
extension is only one of its hosts.

The format contract is [`formats/rpts-v2.md`](formats/rpts-v2.md) (the semantic
document, §13 is the AI conventions) and [`formats/rptz.md`](formats/rptz.md)
(the sealed container, §9 is the MCP boundary). This document is the server
contract; the format documents remain normative for the files.

## 1. Launch and transport

```bash
node extension/dist/mcp-server.cjs --workspace <dir>
```

- `--workspace <dir>` — the workspace root the tools operate on (default:
  `process.cwd()`). The server scans this tree for reportsets; `node_modules`,
  `target`, `vendor`, `dist`, `export` and `.git` are ignored.
- `--help` — usage on stderr (stdout is protocol only).
- Transport: **newline-delimited JSON-RPC 2.0** over stdin/stdout.
- **stdout is protocol only.** Every log, warning and diagnostic goes to
  stderr with the `[rpt-studio-mcp]` prefix.

The server is built by `extension/npm run compile` into
`extension/dist/mcp-server.cjs`; the canonical schema is copied beside it as
`extension/dist/ir-schema-v2.json` (served at `reports://schema/v2`). The
vendored node wasm (`extension/vendor/rpt-runtime`, built with the `host`
feature) provides migration, validation, writing, the semantic view, grid
recompute, pack/unpack and rendering; `extension/vendor/rpt-import` provides the
model parsers (`import_data_model` / `model_sample_data`, D019). No format logic
is reimplemented in TypeScript.

### VS Code integration

`extension/package.json` contributes the `rpt-studio.mcp` server definition
provider; on activation the extension registers it through
`vscode.lm.registerMcpServerDefinitionProvider` (guarded for older hosts). The
provider launches the bundled server with `process.execPath` and the open
workspace folder. `rpt-studio: MCP Server Info` shows the server path, the
launch command and the workspace root for manual clients.

### Protocol

| Method | Behaviour |
|---|---|
| `initialize` | Returns `{ protocolVersion, capabilities: { tools: {}, resources: {} }, serverInfo: { name: "rpt-studio", version } }`. A client version in `2024-11-05`, `2025-03-26`, `2025-06-18` is echoed; anything else gets `2025-06-18` |
| `notifications/initialized` | No response |
| `ping` | `{}` |
| `tools/list` | The eight tools with JSON Schema input schemas |
| `tools/call` | `{ name, arguments }` → `{ content: [{ type: "text", text: <JSON> }] }`; failures set `isError: true` and carry the structured findings |
| `resources/list` | The schema + `definition` / `semantic-view` / `artifact` for every reportset |
| `resources/templates/list` | The node-level template `reports://{id}/nodes/{nodeId}` |
| `resources/read` | `{ uri }` → `{ contents: [{ uri, mimeType, text | blob }] }` |
| `shutdown` | `{}` |
| `exit` | Exits 0 |

Errors: unknown method `-32601`, invalid params `-32602`, internal `-32603`,
parse error `-32700`, invalid request `-32600`. A tool failure (unknown id,
ambiguity, validation error) is **not** a transport error: it is a successful
`tools/call` response with `isError: true` and a findings payload. A resource
failure (dangling node id, ambiguous id) is a JSON-RPC error.

## 2. The eight tools

All tools operate on the workspace and are **form-transparent**: the caller
addresses a reportset by `id` and never branches on file/container/sealed.
Every write goes back to the reportset's canonical form.

### `create_report`

```jsonc
{
  "id": "orders",                       // required, ^[A-Za-z0-9_-]+$
  "name": "Orders",                     // meta.name (default: the id)
  "layout": "positioned",               // "positioned" (default) | "flow"
  "page": {
    "size": "A4",                       // preset or { width, height } mm
    "margins": { "top": 20, "right": 20, "bottom": 20, "left": 20 },
    "gridColumns": 12
  },
  "tree": { "id": "root", "kind": "section", "children": [] }
}
```

Defaults follow rpts-v2 §13: **positioned, A4, 20 mm margins, a 12-column
grid**. The tool refuses an existing id in any form (file, container, sealed
or legacy) and writes the **file form** `<workspace>/<id>/<id>.rpts` plus
`loss-ledger.md`. The file form is self-contained: a tree referencing external
asset paths fails loudly (use embedded `data:` URIs or the container form).

Result: `{ id, form: "file", path, definition, semanticView }` — `definition`
is the canonical v2 text, `semanticView` the live projection (§4).

### `modify_report_layout`

```jsonc
{
  "id": "orders",
  "ops": [                              // canvas ops, applied in order
    { "op": "insert", "block": "Text", "parentId": "root", "index": 0 },
    { "op": "setProps", "id": "n1", "values": { "text": "Invoice", "grid.col": 0, "grid.span": 6 } }
  ],
  "setRoot": { "margin.top": 15 },      // page props (applyRootProps keys)
  "patch": { "meta": { "description": "Sales orders" } }  // RFC 7386 merge patch
}
```

- `ops` are the designer's canvas ops (`insert`, `move`, `remove`,
  `duplicate`, `setProps`, `resolveLoss`); ids are minted deterministically as
  `n<max+1>` over the whole document (tree, table cells and group bands) and
  are never reused.
- `setRoot` edits `pageSetup` (`size`, `width`, `height`, `margin.*`,
  `grid.columns`, `runningHeader`, `runningFooter`, `showPageNumbers`,
  `columns`).
- `patch` is an RFC 7386 merge patch over the v2 document. The patchable
  top-level keys are `layout`, `meta`, `document`, `pageSetup`, `fields`,
  `dataSources`, `totals`; `id` and `schemaVersion` are protected.
- After the edits the Rust core recomputes every `gridRef` into
  `frame.x`/`frame.width` (rpts-v2 §7 precedence: the grid is the authoring
  intent; a stale frame is repaired, never trusted) and validates the result.
- On any error the structured findings are returned and **nothing is written**.

Result: `{ id, form, path, changed: { ops, patched, gridFrames }, semanticView }`.

### `declare_data_source`

```jsonc
{
  "id": "orders",
  "sourceId": "crm",
  "kind": "sql",
  "query": "SELECT …",                  // documentation only, never executed
  "description": "CRM",
  "fields": [
    { "path": "order.customer", "type": "string", "label": "Customer", "sourceId": "crm" },
    { "path": "order.total", "type": "number",
      "format": { "kind": "number", "pattern": "#,##0.00" } }
  ],
  "model": {                            // optional, D019 §9.1
    "version": 1,
    "root": {
      "name": "order", "kind": "object",
      "children": [
        { "name": "customer", "kind": "string" },
        { "name": "total", "kind": "number" }
      ]
    }
  }
}
```

Upserts `dataSources[]` by id and `fields[]` by path, preserving untouched
members; then validates and writes the canonical form. `dataSources[]` is
**declarative and inert** (rpts-v2 §9): the server never opens a connection,
never runs a query, never resolves a host. `model` is optional: absent keeps
the current model, `null` clears it, an object replaces it (the Rust core
validates the tree; an invalid model is a structured failure and nothing is
written). Result: `{ id, dataSources, fields, semanticView }`.

### `import_data_model`

```jsonc
{
  "id": "orders",
  "sourceId": "ordersCsv",
  "format": "csv",                      // json-schema | json-sample | xsd | xml | csv | tsv | dataset
  "content": "name,qty\nA,1\nB,2\n",    // UTF-8 text …
  // "contentBase64": "bmFtZSxxdHkK",   // … or base64 bytes (exactly one)
  "kind": "csv",                        // optional source-kind override
  "description": "Orders export",
  "declareFields": true                 // default: project the model leaves into fields[]
}
```

Parses the input through `rpt-model-core` (`import_data_model` on the import
wasm) and upserts `dataSources[].model`; the source kind defaults from the
format (`json`, `xsd`, `xml`, `csv` or `dataset`). With `declareFields` (the
default) the model leaves are added to `fields[]` when the path is missing —
existing fields are never overwritten. A root array binds
`{defaultAlias(root)}.{leaf}` (the same alias the designer gives a repeat over
that collection; the source-id alias is the fallback when the path is already
taken) with `modelPath` `{root}.{leaf}`; an object root binds its absolute
path; nested arrays stay repeat scopes (no leaf fields). The tool validates and
writes the canonical form and returns
`{ id, dataSources, fields, declaredFields, sample, semanticView }`, where
`sample` is the deterministic model sample (`model_sample_data`, D019 §2.4).
Parser failures are structured (`model.parse`, message `code at path: …`).

### `assisted_import_report`

```jsonc
{
  "sourcePath": "legacy/orders.rpt",   // workspace-relative legacy report
  "id": "orders",                      // optional (default: sanitized source stem)
  "format": "file",                    // "file" (default) | "sealed"
  "provider": "heuristic",             // "heuristic" | "openai" | "heuristic+openai"
  "baseUrl": "http://127.0.0.1:8080/v1", // optional OpenAI-compatible endpoint
  "model": "qwen3.8-27b",              // optional
  "maxRounds": 4,
  "overwrite": false
}
```

Runs the AI-assisted import flow ([AI-ASSISTED-IMPORT.md](AI-ASSISTED-IMPORT.md))
on a legacy report inside the workspace: imports the source, presents the v2
semantic view, open losses, validation/render diagnostics and optional source
context to the deterministic solver and/or an OpenAI-compatible model, applies
proposed v2 edits on a scratch copy, validates/renders/recomputes the grid, and
keeps only improvements. Writes the canonical reportset (`<workspace>/<id>/<id>.rpts`
or `<id>.rptz`), `loss-ledger.md`, `import-report.json` and the auditable
`ai-import-report.json`. Out-of-scope losses are never touched; every resolved
loss is recorded in `decisions[]`. `sourcePath` is confined to the workspace,
unsupported extensions and existing ids are loud errors, and an existing id is
only replaced with `overwrite: true`. Result: `{ id, form, path, initial,
final, rounds, resolvedLosses, remainingOpenLosses, reportPath, ledgerPath }`.

### `validate_report`

```jsonc
{ "id": "orders" }                       // form-transparent
{ "definition": "<.rpts JSON text>" }    // or an object
```

Returns `{ ok, errors, warnings }` from the Rust core. Findings are
**actionable** (rpts-v2 §13): a stable `code`, a JSON `path`, the `nodeId`
when present, `expected`/`actual` where applicable and a `hint`. Grid
coherence failures include the computed expected `frame.x`/`frame.width`;
sub-µm precision failures include the offending value; unknown enum values are
warnings, never silent.

### `render_preview`

```jsonc
{ "id": "orders", "data": { "order": { "customer": "Ada" } } }
```

Loads the document and its assets (sealed assets come from the container),
defaults `data` to the deterministic `sample_data` and calls `render_to_html`
on the node wasm. Result: `{ id, html, warnings }`. Warnings are the runtime's
diagnostics (`unboundField`, `missingAsset`, `filterFailed`, …) — never silent.

### `package_report`

```jsonc
{ "id": "orders" }
```

Packs the reportset and writes the artifact to
`<workspace>/export/mcp/<id>.rptz` — an **export directory**, never a second
canonical form beside the reportset. For an unedited v2 document the manifest
bytes are preserved (rptz §3/§8); the loss ledger is never packed. If the
reportset is already sealed, the artifact is the sealed file bytes (the export
copy is still written). Result:
`{ id, path, size, sha256, artifactUri: "reports://<id>/artifact" }`.

## 3. Resources

| URI | Content | MIME |
|---|---|---|
| `reports://schema/v2` | The canonical v2 JSON Schema (`docs/formats/ir-schema-v2.json`, copied to `dist/`) | `application/schema+json` |
| `reports://{id}/definition` | The live canonical v2 IR text (`canonicalIrText`) — stable and diff-friendly | `application/json` |
| `reports://{id}/semantic-view` | The live semantic view (§4), computed on every read, never stored | `application/json` |
| `reports://{id}/nodes/{nodeId}` | One node of the live document tree — children, table cells and group bands included; a dangling id is a JSON-RPC error | `application/json` |
| `reports://{id}/artifact` | The `.rptz` bytes as a base64 `blob` (packed on demand for file/container, read from the sealed file for sealed) | `application/octet-stream` |

`resources/list` lists the schema plus `definition`, `semantic-view` and
`artifact` for every reportset found in the workspace.
`resources/templates/list` publishes `reports://{id}/nodes/{nodeId}`.

## 4. The semantic view

The semantic view is the AI-facing **projection** of the v2 document (rpts-v2
§13). It is computed live by the Rust core and never stored in the file:

```jsonc
{
  "id": "orders",
  "form": "file" | "container" | "sealed" | "legacy",
  "schemaVersion": "2",
  "layout": "positioned",
  "meta": { "name": "…", "description": "…", "version": "…", "author": "…", "importer": "…" },
  "page": {
    "size": "A4" | { "width": 210, "height": 297 },
    "margins": { "top": 20, "right": 20, "bottom": 20, "left": 20 },
    "columns": 1,
    "grid": { "columns": 12 }
  },
  "outline": [
    {
      "id": "invoice-title", "kind": "text", "label": "Title",
      "role": "pageHeader",
      "frame": { "x": 0, "y": 0, "width": 170, "height": 10 },
      "gridRef": { "col": 0, "span": 12 },
      "data": { "fieldPath": "order.customer" } | { "expr": { "lang": "rhai", "source": "…" } },
      "totalId": "totalQty",
      "hideWhen": "none" | "hidden" | "guard",
      "repeat": {
        "collectionPath": "order.lines", "alias": "line",
        "groups": [
          { "id": "by-region", "keyPath": "line.region", "sortDir": "asc",
            "repeatHeader": true,
            "header": { "id": "region-header", "kind": "section", "frame": { … } },
            "footer": { … } }
        ],
        "filter": { "lang": "rhai", "source": "…" }
      },
      "condition": { "fieldPath": "…", "operator": "equals", "value": "…" },
      "image": { "source": "path", "path": "assets/logo.png", "fit": "contain" }
             | { "source": "embedded", "fit": "contain" },
      "table": {
        "columns": [20, 40],
        "rows": [{ "cells": [{ "colSpan": 2, "rowSpan": 1, "children": [ … ] }] }]
      },
      "children": [ … ],            // depth-limited
      "childrenTruncated": true     // when the depth cut children
    }
  ],
  "totals": [{ "id": "totalQty", "kind": "sum", "fieldPath": "line.qty", "scope": "report" }],
  "dataSources": [{
    "id": "crm", "kind": "sql", "description": "…", "query": "…",
    "model": {                          // depth-limited summary, never stored
      "version": 1,
      "root": { "name": "crm", "kind": "array",
                "item": { "name": "row", "kind": "object",
                          "children": [ … ], "childrenTruncated": true } }
    }
  }],
  "ledger": { "losses": 0, "open": 0, "outOfScope": 0, "decisions": 0 }
}
```

Rules:

- The outline starts at the document's top-level nodes (the root section is
  the container; a non-section root is the single entry).
- `depth` limits the recursion (`0` = entries without children; the MCP tools
  and resources use `4`). Group bands are always depth-limited summaries:
  ids/roles/frames, never a full recursion explosion.
- `hideWhen` is `"none"` (absent), `"hidden"` (the explicit `null`, an
  unlowered guard) or `"guard"` (a script). The script itself is not leaked —
  the definition resource has it.
- An image source is `"path"` plus the relative path, or `"embedded"` — the
  view **never carries base64 bytes**.
- `data` carries the `fieldPath` or the expression (`lang`/`source`); the
  expression is part of the AI-facing view by design.
- `dataSources[].model` is the depth-limited model summary (the definition
  resource carries the full tree); it never carries values or connection state.
- The ledger counters come from `losses[]`/`decisions[]`. Imported data-source
  queries are redacted at import (the WP11 rule); the view is a projection of
  the stored document, so it never invents or re-serializes a secret.

## 5. Form transparency and the editing loop

A reportset is one id in one of three canonical forms (rpts-v2 §2.1): file
(`orders.rpts`), container (`orders.rpts/orders.rpts` + companions) or sealed
(`orders.rptz`). The legacy `<folder>/report.rpts` layout stays readable and
is written as the file form on save.

- The server resolves an id by scanning the workspace and classifying the
  paths. The caller never branches on the form.
- An id that exists as both an `.rpts` form and a `.rptz` is a **loud
  ambiguity error** naming both paths: the product never picks one silently.
  The fix is an explicit conversion or deletion outside the tool call.
- Every write goes back to the canonical form: file writes `<id>.rpts`,
  container writes `<id>.rpts/<id>.rpts` + companions, sealed repacks the
  `.rptz` atomically (temp + rename; no unpacked files left behind).
- Sealed editing is `unpack in memory → ops → pack` (rptz §9). Direct LLM
  editing of the binary file is not a design goal; agents that need
  prompt-visible text use `.rpts` or `reports://{id}/definition`.
- `package_report` and `reports://{id}/artifact` write/return an export copy
  under `export/mcp/`; they never create a second canonical form beside the
  reportset.

## 6. Hard boundaries

- **No `Open` state (D018).** A construct the tool cannot execute is a
  structured error (`validate_report` / `render_preview`), never a placeholder;
  the ledger is an import audit. The four `OutOfScope` boundaries are closed
  (`hostData`, `fontLicense`, `foreignRuntime`, `nativeLibrary`).
- **No execution.** `dataSources[]` is documentation; the server never runs a
  query, opens a connection or resolves a host. The neutral `model` is shape
  only (D019): parsing it through `rpt-model-core` opens nothing and executes
  nothing. Expression scripts are sandboxed by the IR engine (D014) and only
  executed during rendering.
- **No duplicated semantics.** Migration, validation, writing, the semantic
  view, grid recompute, pack/unpack, model parsing (`rpt-model-core`) and
  rendering all go through the Rust core / wasm facades. The server only
  orchestrates the filesystem and JSON; the TypeScript canvas ops and merge
  patch are the editing surface, not a second renderer.
- **The semantic view is never stored.** It is computed live for every tool
  result and resource read.
- **The loss ledger is never packed.** `loss-ledger.md` is a generated
  projection written beside the manifest; it is not part of the reportset's
  canonical file set.
- **One canonical form.** The server never writes `.rpts` and `.rptz` of the
  same id side by side; ambiguity is loud.
- **No passwords in the generated surfaces.** The ledger's secret redaction
  applies to `loss-ledger.md`, and importers redact connection fragments
  (`Password=`, `Pwd=`, …) before they can reach the document.

## 7. Manual smoke

The stdio test (`extension/scripts/test-mcp.cjs`, part of `npm test`) spawns
the bundled server and covers the protocol, the eight tools, the resources, the
three forms, ambiguity and the one-canonical-form/ledger rules. A manual
client can speak the same protocol:

```text
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_report","arguments":{"id":"orders"}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"import_data_model","arguments":{"id":"orders","sourceId":"ordersCsv","format":"csv","content":"name,qty\nA,1\n"}}}
{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"reports://orders/semantic-view"}}
{"jsonrpc":"2.0","method":"exit"}
```
