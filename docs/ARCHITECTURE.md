# Architecture

The complete feature/implementation inventory is [IMPLEMENTATION.md](IMPLEMENTATION.md).
This page keeps the high-level map; the normative contracts are
[FORMAT.md](FORMAT.md), [RUNTIME.md](RUNTIME.md), [MCP.md](MCP.md) and
[LOSS-MAP.md](LOSS-MAP.md).

## Pipeline

```text
[.rpt / .rdl / .jrxml / .rptdesign / .frx / .mrt / .repx]
        │
        ▼
   Importer (Rust/WASM) ──► Project IR v2 (.rpts) ◄── Designer canvas (D013)
        │                         │
        │                         ├─► Exporters ─► Handlebars / Razor / Liquid / Vue
        │                         ├─► Print preview ─► Paged.js + Print + Save PDF
        │                         └─► Runtime bundle ─► WASM HTML/PDF in web clients
        └─► loss ledger (losses[] + decisions[], docs/LOSS-MAP.md)

[JSON Schema / sample JSON / XSD + XML / CSV / dataset descriptor]
        │
        ▼
   Model import (DM2) ──► dataSources[].model ──► fields[].modelPath
```

The IR is the only shared contract. Importers lower legacy constructs into it;
a construct that cannot be lowered is a structured error, never a placeholder
(D018), and the ledger records what the source contained as an audit.
`OutOfScope` is reserved for one of the four external boundaries (`hostData`,
`fontLicense`, `foreignRuntime`, `nativeLibrary`). The designer, the exporters
and the runtime consume the same document. The core never opens connections or
executes queries; a neutral data model (JSON Schema/sample, XSD/XML, CSV,
dataset descriptor) is part of the reportset and is the binding source (D019):
`dataSources[].model` describes shape only — no values, no connection — and
`fields[].modelPath` projects its leaves into the bindable `fields[]` catalog.
No ERP-specific schema or vendor runtime is coupled.

## Workspace

| Path | Responsibility |
|---|---|
| `crates/rpt-core` | IR v2 types, migration/validation/write, grid recomputation, `.rptz` codec, semantic view. |
| `crates/rpt-import-core` + `rpt-import-wasm` | Seven importers, expression lowering, loss ledger, fidelity corpus gate. |
| `crates/rpt-export-core` + `rpt-export-wasm` | Four template exporters. |
| `crates/rpt-runtime-core` + `rpt-runtime-wasm` | HTML/PDF renderer, Rhai evaluation, totals, page tokens, barcodes, crosstabs, charts. |
| `crates/rpt-expr` | Sandboxed Rhai engine and the report formula dialects. |
| `extension/src` | VS Code host: custom editor, sidebars, commands, batch, MCP server, reportset I/O. |
| `extension/webview/src` | Designer canvas, print preview, Props and Losses webviews. |
| `extension/runtime` | `@rpt-studio/runtime` npm package (web-target WASM + TS glue). |
| `samples/` | Neutral fixtures for every importer and the blank report. |
| `docs/` | Product, format, runtime, MCP, loss ledger and UX contracts. |

## Project IR

The executable format is **`.rpts` `schemaVersion "2"`** (D015 / WP15):

- `meta`, `pageSetup` (size, margins, columns, grid, running header/footer,
  page-number templates), `fields[]`, inert `dataSources[]` (each may carry
  the optional neutral `model`, D019);
- a semantic `document` tree: `section`, `text`, `field`, `repeat`,
  `conditional`, `image`, `table`, `checkbox`, `barcode`, `crosstab`, `chart`;
- node-inline data (`data.fieldPath` / `data.expr`, `repeat`, `condition`,
  `hideWhen`, `totalId`, `image`, `table`, `checkbox`, `barcode`, `crosstab`,
  `chart`);
- `totals[]`, `losses[]`, `decisions[]`, `assets[]`.

`layout` is `flow` or `positioned`; positioned nodes carry `frame` in
millimetres. Legacy `"0"`/`"1"` documents migrate in memory; future versions are
refused loudly. The v2 core is the single migration/validation/write
implementation used by the host and the MCP server. The formal spec is
[FORMAT.md](FORMAT.md) + [docs/formats/](formats/); the JSON Schema is
[`ir-schema-v2.json`](formats/ir-schema-v2.json).

## Extension host

The host is a thin orchestration layer over the WASM cores:

- `designerEditor.ts` / `designerDocument.ts` — the `CustomEditorProvider` for
  `.rpts`/`.rptz`, one document per resource, labelled edit events, workbench
  undo/redo, `.rptz` hot-exit backup, save/revert, form conversions.
- `designerPanel.ts` — the canvas webview protocol and the single IR mutator.
- `previewPanel.ts` — the print surface (sample data, Paged.js, Print, Save PDF).
- `propsPanel.ts`, `lossesPanel.ts` — sidebar webviews; edits flow through the
  designer.
- `sidebar/*` — Reportsets, Toolbox, Outline, Data & bindings, Problems, Actions.
- `reportset*.ts` — the file/container/sealed forms, asset and sample-data I/O.
- `batch.ts` — batch import/export/convert.
- `mcp/*` — the stdio JSON-RPC server (seven tools + resources).
- `i18n.ts`, `hostCopy.ts`, `sidebar/sidebarCopy.ts`, `blockCopy.ts`,
  `lossCopy.ts`, `lossPatchForm.ts` — the English/Italian catalogs.
- `config/` — the project config format, walk-up and service
  ([PROJECT-CONFIG.md](PROJECT-CONFIG.md), D020).
- `coreWasm.ts` — the shared v2 facade (migrate, validate, write, render,
  sample data, container, grid, image normalizers).

## Designer canvas

The canvas is a custom paginated WYSIWYG webview (D013), not a banded designer
and not Puck:

- flow documents paginate through Paged.js; positioned documents render
  `.rs-page` sheets from `frame` geometry;
- the canvas is the single mutator: gestures post ops, the host applies them and
  re-chunks, selection is re-applied by logical id;
- direct manipulation: insertion bar, inline text, 8-handle resize, flow drag,
  zoom/fit/pan, precision layer (rulers, grid, smart guides, cursor readout);
- the block context menu works with pointer and keyboard (`Shift+F10` /
  ContextMenu), with roving focus and focus return;
- the canvas is a labelled `application` region with a polite selection live
  region (kind, label, page);
- Design/Data toggle evaluates the sample data through the runtime engine.

## Workbench surface (D012)

One activity bar: **Reportsets / Toolbox / Outline / Data & bindings / Props /
Losses / Problems / Actions**. The editor area holds the custom designer and the
print preview tab. The canvas is the single mutator; sidebars relay commands and
selection. All editing chrome stays on native workbench surfaces.

## Authoring & delivery (D020)

The authoring/delivery program (`docs/production/D020-AUTHORING-DELIVERY.md`,
internal, D020) adds host-only surfaces over the same cores — no server, no
HTTP, no Chrome:

- `assets.ts` — image sniffing, content-addressed `assets/<slug>-<hash8>.<ext>`,
  dedupe, size/encoding diagnostics;
- `config/parse.ts` + `config/service.ts` — nearest-wins `rpt-studio.toml`,
  typed sections, line/column issues, effective-config precedence
  ([PROJECT-CONFIG.md](PROJECT-CONFIG.md));
- `modelFields.ts` + `starters.ts` — the model → `fields[]` projection shared
  with MCP, and the starter wizard built on D019 (`rpt-model-core`), never a
  second inference; `starterReportset.ts` writes the file/container form and
  `templates/starters/` ships the invoice/statement/list fixtures;
- `config/lens.ts` + native diagnostics — CodeLens and Problems on config and
  reportset files;
- `buildAll.ts` — preflight (collisions, missing companions, invalid IR) and a
  static site under `export/site/<id>/` with a partial-failure summary;
- `verifyRuntimeBundle` — host wasm render of the bundled template, offline
  Paged.js in the bundle;
- preview render log — stages, timings and structured diagnostics in the
  preview webview;
- PDF outline/metadata — deterministic `/Outlines` and document info in the
  WASM writer.

D013 (canvas is the single IR mutator), D018 (typed errors, no placeholders) and
D019 (model is the binding source) remain the contracts.

## Commands

Importers: `importCrystal`, `importRdl`, `importJrxml`, `importBirt`, `importFrx`,
`importMrt`, `importRepx`.

Designer/lifecycle: `openDesigner`, `newReportset`, `openReportset`,
`setWorkingReportset`, `saveReport`, `revertReport`, `previewPaged`,
`toggleDataView`, `editSampleData`, `selectBlock`, `insertBlock`, `insertField`,
`bindField`, `renameBlock`, `duplicateBlock`, `deleteBlock`, `wrapInRepeat`.

Assets (D020): `addImageAsset`, `replaceImageAsset`, `revealImageAsset`,
`deleteImageAsset`.

Export/packaging: `exportAs`, `packageReport`, `bundleRuntime`,
`verifyRuntimeBundle`, `openBundleFolder`, `buildAll`, `convertToRptz`,
`convertToRpts`, `normalizeToFiles`, `normalizeToEmbedded`, `writeLossLedger`,
`resolveReportsetAmbiguity`.

Batch: `batchImport`, `batchExport`, `batchConvert`.

Precision: `toggleGrid`, `cycleUnit`, `toggleRulers`, `toggleSmartGuides`,
`setGridSize`, `precisionMenu`.

MCP: `mcpInfo`.

## Settings

- `rpt-studio.defaultExporter` — skip the export picker (empty = ask).
- `rpt-studio.razorModelNamespace` — namespace for generated Razor models.
- `rpt-studio.batchDir` — batch workspace subfolder (default `imports`).
- `rpt-studio.editorUnit` — `mm` / `cm` / `in` / `pt` / `px`.
- `rpt-studio.gridSize`, `showGrid`, `showRulers`, `showSmartGuides`.

## Plugin contracts

```text
Exporter { id, name, export(ir, options?) → files[] }
Importer { id, name, probe(bytes), import(bytes) → ir + losses[] }
Runtime  {
  renderToHtml(template, data, options?) → { html, warnings }
  renderToPdf(template, data, options?) → { bytes, warnings }
}
```

All cores are Rust (`rpt-*-core`) with wasm-bindgen facades (`rpt-*-wasm`). The
TS registries (`extension/src/importers/`, `exporters/`) call across the WASM
boundary — bytes in, IR JSON out, the loss ledger rides in `ir.losses`. The
runtime facade (`rpt-runtime-wasm`) is delivered as `@rpt-studio/runtime` for
web clients.

## Localization and accessibility

English and Italian ship for the manifest (`package.nls*.json`), the host
notifications/QuickPicks, the sidebar trees, block labels/help, loss catalog and
guided forms, and every webview chrome string. `src/i18n.ts` is the shared
resolver/interpolator; the i18n gate asserts catalog completeness.

The axe gate runs the real designer, preview, Props and Losses bundles under
WCAG A/AA; the canvas adds a live selection region, keyboard context menu,
visible focus, reduced-motion and forced-colors support.

## Verification

Every change: `npm run compile`, `npm test` (IR, reportset, canvas, loss ledger,
chunker, happy-dom + Chromium E2E, importers, exporters, batch, runtime, MCP,
i18n, axe). Rust changes also run `cargo test` and the D018 corpus gate
`cargo test -p rpt-import-core --test fidelity`. The doctrine gate
(`node scripts/test-doctrine.mjs`, D018) fails on any new occurrence of the
retired doctrine vocabulary. One commit per work package; no push.
