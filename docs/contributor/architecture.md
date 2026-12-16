# Architecture pointers

The architecture is specified in the repository docs; this page is the map, not
a second copy.

## Read in this order

1. [docs/PRODUCT.md](../PRODUCT.md) and [docs/DECISIONS.md](../DECISIONS.md) —
   mission, hard constraints, closed decisions.
2. [docs/ARCHITECTURE.md](../ARCHITECTURE.md) — IR, plugins, wasm facades.
3. [docs/formats/rpts-v2.md](../formats/rpts-v2.md) — the semantic `.rpts`
   document (normative) and
   [docs/formats/ir-schema-v2.json](../formats/ir-schema-v2.json) (machine
   schema).
4. [docs/formats/rptz.md](../formats/rptz.md) — the sealed container.
5. [docs/LOSS-MAP.md](../LOSS-MAP.md) — the closed construct catalog and the
   four `OutOfScope` boundaries.
6. [docs/IMPORTS.md](../IMPORTS.md) / [docs/EXPORTS.md](../EXPORTS.md) —
   importer and exporter contracts.
7. [docs/RUNTIME.md](../RUNTIME.md) — the client runtime and the PDF phases.
8. [docs/MCP.md](../MCP.md) — the stdio JSON-RPC server, tools and resources.
9. [docs/IMPLEMENTATION.md](../IMPLEMENTATION.md) — how each feature is built.

## Layers

```text
Crystal .rpt ─┐
SSRS .rdl ────┤
Jasper .jrxml ┤   rpt-import-core        rpt-core (IR, validate)
BIRT ─────────┼──▶ (wasm facade) ───────▶ rpt-export-core ──▶ templates
FastReport ───┤                          rpt-runtime-core ──▶ HTML/PDF
Stimulsoft ───┤                          rpt-model-core ────▶ data model
DevExpress ───┘
```

- **`rpt-core`** owns the IR types, the v2 validator and the container codec.
  No format logic is reimplemented in TypeScript.
- **`rpt-import-core`** lowers each source into the IR. Every catalogued
  construct is closed or `OutOfScope`; a decode decision is a typed
  `ImportDiagnostic` warning or an `ImportError`.
- **`rpt-export-core`** emits template sources. An unsupported construct is a
  structured error; no partial output.
- **`rpt-runtime-core`** interprets the IR directly. The same engine renders
  HTML and PDF; the web build is embedded in `@rpt-studio/runtime`.
- **`rpt-model-core`** parses the neutral data model inputs (D019). It is
  inert: no connection, no query execution.
- **`extension/src`** is the VS Code adapter: commands, custom editor, sidebars,
  webview host, reportset forms and the MCP server bundle. The canvas is the
  single IR mutator; every edit goes through a host op.
- **`extension/webview`** is the designer canvas, preview, props and losses
  apps. They receive the IR and post ops/messages; they never write files.

## Invariants worth knowing

- One reportset id, up to three forms (file, folder, packed); two forms of one
  id are a loud ambiguity, never a silent pick.
- `schemaVersion` is the only IR version field; `layout` (`flow`/`positioned`)
  is explicit in v2.
- The grid is authoring intent; `frame` is the rendering truth. A stale frame is
  recomputed from `gridRef`, never trusted.
- Data sources are declarative and inert. The runtime never executes SQL.
- No telemetry, no network calls, no font embedding.
- The doctrine gate scans the repository for retired vocabulary; do not
  reintroduce it in code, docs or tests.
