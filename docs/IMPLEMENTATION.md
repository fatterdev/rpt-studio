# Implementation guide

This document is the complete inventory of what rpt-studio ships and how the
pieces fit together. It is the entry point for contributors; the normative
contracts stay in [FORMAT.md](FORMAT.md), [RUNTIME.md](RUNTIME.md),
[MCP.md](MCP.md) and [LOSS-MAP.md](LOSS-MAP.md).

## 1. Product surface

rpt-studio is a VS Code / Cursor extension for designing paginated reports
visually and rendering them through a neutral IR.

```text
Crystal .rpt ─┐
SSRS .rdl ────┤
Jasper .jrxml ┤   ┌──────────────┐   ┌──────────────┐
BIRT .rptdesign├──►│ Importers    │──►│ Project IR   │
FastReport .frx┤   │ (Rust/WASM)  │   │ (.rpts v2)   │
Stimulsoft .mrt┤   └──────────────┘   └──────┬───────┘
DevExpress .repx┘                            │
                                             ├─► Designer canvas (VS Code webview)
                                             ├─► Exporters (Handlebars / Razor / Liquid / Vue)
                                             ├─► Preview (Paged.js, Print, Save PDF)
                                             └─► Client runtime (@rpt-studio/runtime)
```

The IR is the only shared contract. Importers lower legacy constructs into it;
a construct that cannot be lowered is a structured error, never a placeholder
(D018), and the ledger records what the source contained as an audit. Exporters
and the runtime consume it. The core never opens connections or executes
queries; a neutral data model (D019) is part of the reportset and is the binding
source. No ERP-specific schema or vendor runtime is coupled.

## 2. Workspace layout

| Path | Responsibility |
|---|---|
| `crates/rpt-core` | IR types, v2 migration/validation/write, grid recomputation, `.rptz` codec, semantic view. |
| `crates/rpt-import-core` + `rpt-import-wasm` | Seven legacy importers, loss ledger, expression lowering, fidelity corpus. |
| `crates/rpt-export-core` + `rpt-export-wasm` | Four template exporters. |
| `crates/rpt-runtime-core` + `rpt-runtime-wasm` | HTML/PDF renderer, expression engine, totals, page tokens, barcodes, crosstabs, charts. |
| `crates/rpt-expr` | Sandboxed Rhai engine and the report formula dialects. |
| `extension/src` | VS Code host: custom editor, sidebars, commands, batch, MCP server, reportset I/O. |
| `extension/webview/src` | Designer canvas, print preview, Props and Losses webviews. |
| `extension/runtime` | `@rpt-studio/runtime` npm package (web-target WASM + TS glue). |
| `samples/` | Neutral fixtures for every importer and the blank report. |
| `docs/` | Product, format, runtime, MCP, loss ledger and UX contracts. |

## 3. Format and IR

The persisted format is `.rpts` (`schemaVersion "2"`; see
[FORMAT.md](FORMAT.md) and [docs/formats/rpts-v2.md](formats/rpts-v2.md)).
A document carries:

- `meta` (name, description, author, importer provenance);
- `pageSetup` (size, margins, columns, grid, running header/footer, page
  number templates);
- `fields[]` (data paths, types, format patterns, parameter prompts/defaults);
- `dataSources[]` (declarative, inert documentation; never executed);
- a `document` tree with `section`, `text`, `field`, `repeat`, `conditional`,
  `image`, `table`, `checkbox`, `barcode`, `crosstab` and `chart` nodes;
- node-inline data (`data.fieldPath` / `data.expr`, `repeat`, `condition`,
  `hideWhen`, `totalId`, `image`, `table`, `checkbox`, `barcode`, `crosstab`,
  `chart`);
- `totals[]`, `losses[]`, `decisions[]`, `assets[]`.

`layout` is `flow` or `positioned`. Flow documents paginate naturally; positioned
documents carry `frame {x, y, width, height}` in millimetres and are paged by the
runtime. The v2 core migrates `"0"`/`"1"` documents in memory and refuses future
versions loudly.

The `.rptz` container (D016) packs the exact manifest text, `sample-data.json`
and `assets/*` into a deterministic sealed artifact; `loadBytes` decodes it
inside WASM and returns the template, assets and sample data.

## 4. Importers

All seven importers are implemented in `rpt-import-core` and exposed through
`rpt-import-wasm` and the extension commands:

| Format | Command | Notes |
|---|---|---|
| Crystal Reports `.rpt` | `rpt-studio.importCrystal` | CFB/OLE decode, bands to sections/repeats, formulas to Rhai. |
| SSRS `.rdl` | `rpt-studio.importRdl` | Tablix to repeats, parameters, page header/footer, groups. |
| JasperReports `.jrxml` | `rpt-studio.importJrxml` | Bands, fields, variables, images, charts in the closed shape. |
| Eclipse BIRT `.rptdesign` | `rpt-studio.importBirt` | Tables, data sets, groups, auto-text page numbers. |
| FastReport `.frx` | `rpt-studio.importFrx` | Data bands, pictures, groups, totals. |
| Stimulsoft `.mrt` | `rpt-studio.importMrt` | XML and JSON serializations. |
| DevExpress `.repx` | `rpt-studio.importRepx` | Detail bands, expressions, groups, page info. |

Every import writes `import-report.json` beside the reportset and an
`ir.losses[]` ledger. The coverage contract is D018 (superseding D014's
acceptance language): every catalogued construct either executes end to end in
the designer, exporters and runtime, or is `OutOfScope` for one of the four
external boundaries (host data, font license, foreign runtime, native library).
`Open` is a defect, not a state: the gate (`crates/rpt-import-core/tests/fidelity.rs`)
requires zero `Open` rows on the pinned corpus (D018 / CE6); the per-row review is
[LOSS-MAP.md](LOSS-MAP.md).

## 5. Designer (custom editor)

`.rpts` and `.rptz` open in `rptStudio.designerEditor`, a
`CustomEditorProvider`:

- one `DesignerDocument` per resource owns IR, assets and sample data;
- every canvas op is one `CustomDocumentEditEvent` with before/after snapshots
  and a human label, so the workbench undo/redo stack is labelled;
- save validates through the v2 core and writes the canonical form; container
  saves write assets and `sample-data.json` before the manifest;
- revert reloads from disk; hot-exit backups use the `.rptz` codec; multiple
  views of one document stay in sync while selection/zoom stay view-local;
- `.rptz` ⇄ `.rpts` conversions reopen the new resource.

Canvas gestures:

- **Insertion bar** — hover a gap, click `+`, choose a block or a declared field;
  the new block lands at the gap (positioned frames are parent-relative).
- **Inline text** — double-click a plain Text block, type on the page, `Enter`
  inserts a line, `Esc` cancels, blur/Tab commits one `setProps` op.
- **Resize** — 8 handles on selected positioned blocks, live preview, smart-guide
  and grid snapping, parent-box clamp, one op on release.
- **Flow drag** — drag any flow block to a gap; a drop line marks before/after or
  inside-at-end; one `move` op on release.
- **Zoom/pan** — transform-scale zoom, fit-width, `Ctrl+±`, `Ctrl+0`,
  `Ctrl+wheel`, middle-button / Space+left pan; every measured pixel is divided
  by the zoom before millimetre math.
- **Precision layer** — unit-aware rulers, page-size chip, cursor readout, snap
  grid, margin guides, smart guides and distances.
- **Context menu** — pointer or keyboard (`Shift+F10` / ContextMenu); z-order or
  flow order, duplicate, delete, break-before, keep-with-next.

The canvas is the single mutator of design state. The host relays
`insertBlock` / `selectBlock` / `applyProps` and receives `selectionChanged` /
`edit` / `save` / `history` / `insertHere` messages.

## 6. Sidebar surfaces

One activity bar (D012): **Reportsets, Toolbox, Outline, Data & bindings, Props,
Losses, Problems, Actions**.

- **Reportsets** — every reportset form in the workspace, the current one tagged;
  ambiguity and form errors are loud.
- **Toolbox** — the shared block catalog; click inserts into the selection.
- **Outline** — the real hierarchy (Page → sections/repeats/conditionals →
  children), with rename, duplicate, delete, wrap-in-repeat and bind-field
  context actions.
- **Data & bindings** — declared/bound fields, repeat collections, conditions,
  data sources and declared-but-unused paths; click inserts a bound Field block,
  right-click binds the selected Field.
- **Props** — the fixed *Content → Data → Pagination → Appearance → Advanced* IA,
  unit-aware number fields, human labels and help tooltips.
- **Losses** — the loss ledger with guided fix forms and a raw JSON fallback;
  provenance is plain language.
- **Problems** — live v2 validation, grouped errors/warnings, jump to block and
  inline canvas markers.
- **Actions** — the command palette grouped by workflow stage.

## 7. Print preview and PDF

`rpt-studio.previewPaged` opens the print surface:

- renders the report with the container's sample data, or the deterministic
  sample contract when no `sample-data.json` exists;
- Paged.js produces real page sheets; the toolbar navigates pages and tracks the
  current page while scrolling;
- **Print** calls the browser print dialog with a `@media print` stylesheet that
  hides the toolbar/status and removes page shadows;
- **Save PDF** calls the host, which writes the byte-direct `renderToPdf` output
  through a native save dialog and offers Open file / Reveal.

The PDF writer is pure WASM, deterministic, base-14 fonts only; non-WinAnsi
glyphs degrade to `?` with an `unsupportedGlyphs` warning (D011).

## 8. Exporters

`rpt-export-core` emits Handlebars, Razor, Liquid and Vue. Every exporter writes
the template, `sample-data.json` and a README with the target's runtime
requirements. Conditional expressions, repeats, totals, barcodes, crosstabs and
charts use the target's native constructs where possible and the runtime engine
call (`rs-*`) where they cannot be expressed. `exportAs` writes
`export/<exporter>/` and offers Open file / Open folder.

## 9. Client runtime

`@rpt-studio/runtime` (web-target WASM + TS glue) exposes:

- `renderToHtml(template, data, options?)` → `{ html, warnings }`;
- `renderToPdf(template, data, options?)` → `{ bytes, warnings }`;
- `sampleData`, `computeTotals`, `evalExpr`;
- `barcodeSvg` / `barcodeSvgByNode`, `crosstabHtmlByNode`, `chartSvgByNode`;
- `loadBytes` for sealed `.rptz` reportset bytes.

The runtime is pure: no network, no persistence, no telemetry. It executes
node-inline data, repeats/groups/filters, conditions, visibility guards, totals,
page tokens, rich runs, images, tables, checkboxes, barcodes, crosstabs and
charts. The exported templates and the runtime share one expression engine
(Rhai); no TypeScript mirror exists.

## 10. MCP surface

The extension registers `rpt-studio.mcp`, a stdio JSON-RPC server
(`dist/mcp-server.cjs`). Six tools:

`create_report`, `modify_report_layout`, `declare_data_source`,
`validate_report`, `render_preview`, `package_report`.

Resources include the v2 schema, `reports://{id}/definition`,
`reports://{id}/semantic-view`, node resources and packaged artifacts. The
semantic view is computed live and never stored. See [MCP.md](MCP.md).

## 11. Batch workflows

`batchImport`, `batchExport` and `batchConvert` process many files in one pass
under `rpt-studio.batchDir` (default `imports/`). Each project gets its own
folder; the batch report is deterministic JSON. Cancellation and overwrite
policies are explicit.

## 12. Reportset forms and workspace safety

Three canonical forms plus the legacy layout:

- **file** — `<id>/<id>.rpts` (self-contained, no external assets);
- **container** — `<id>.rpts/<id>.rpts` with `assets/` and
  `sample-data.json` beside the manifest;
- **sealed** — `<id>.rptz` (manifest + assets + sample data);
- **legacy** — `report.rpts` / `report.rptstudio.json` readable, promoted on
  save.

Ambiguity (the same id in two forms) is a loud error with an explicit resolve
command. The Reportsets tree scans the workspace; file watching reloads clean
documents and prompts dirty ones.

## 13. Localization

The extension ships **English and Italian**:

- `package.nls.json` / `package.nls.it.json` localize the manifest (display
  name, description, views, commands, settings, walkthrough, welcome content);
- `src/i18n.ts` is the shared resolver/interpolator/catalog gate;
- per-app catalogs localize the designer, preview, Props and Losses chrome;
- `src/hostCopy.ts` localizes host notifications, QuickPicks, prompts, status
  bar text and batch workflow copy;
- `src/sidebar/sidebarCopy.ts` localizes the Reportsets, Toolbox, Outline,
  Data & bindings, Problems and Actions trees;
- `src/blockCopy.ts` localizes block names/details, every field label/help,
  select options, the positioned frame/grid fields and the Page pseudo-block;
- `src/lossCopy.ts` and `src/lossPatchForm.ts` localize the loss catalog and
  every guided fix form.

| Catalog | Coverage |
|---|---|
| `package.nls*.json` | 86 manifest strings (display name, views, commands, settings, walkthrough, welcome) |
| `src/hostCopy.ts` | 169 host notification/QuickPick/status/batch keys |
| `src/sidebar/sidebarCopy.ts` | 109 Reportsets/Toolbox/Outline/Data & bindings/Problems/Actions keys |
| `src/blockCopy.ts` | 11 block labels/details, 69 field entries, 114 select options, 5 Props sections, the positioned frame/grid fields and the Page pseudo-block |
| `src/lossCopy.ts` | 68 loss catalog ids (title + explanation) |
| `src/lossPatchForm.ts` | 9 guided forms / 20 fields + aggregation and option labels |
| `webview/src/*/strings.ts` | Designer 38, preview 17, Props 7, Losses 35 chrome keys |

English is the fallback for every key. The i18n gates (`test-i18n`,
`test-blockCopy`, `test-hostCopy`, `test-sidebarCopy`, `test-lossCopy`) assert
catalog completeness and that the Italian bundle actually translates the
chrome; the panel tests also render Italian states. Lower-layer exception text
from the Rust cores and the pure reportset path model remains English by design
(technical diagnostics, not UI copy).

## 14. Accessibility

- The canvas is a labelled `application` region with a polite live region
  announcing selection (kind, label, page).
- Clicking a page moves keyboard focus to the canvas; `Shift+F10` / ContextMenu
  opens the block menu with roving Arrow/Home/End focus and focus return.
- Every webview uses the shared `tokens.css` scale (rem chrome following
  `--vscode-font-size`), visible focus rings, `prefers-reduced-motion` and
  `forced-colors` passes.
- `scripts/test-webviewA11y.mjs` runs axe-core (WCAG A/AA) on the real designer,
  preview, Props and Losses bundles and requires zero critical violations.

## 15. Verification

The chain for every change:

1. `cd extension && npm run compile` — host + webview bundles + both typechecks.
2. `cd extension && npm test` — IR, reportset, outline, canvas ops, loss
   ledger/panels, chunker, happy-dom E2E, Chromium E2E, importers, exporters,
   batch, runtime, MCP, the i18n/content gates (`test-i18n`, `test-blockCopy`,
   `test-hostCopy`, `test-sidebarCopy`, `test-lossCopy`) and axe.
3. Rust changes: `cargo test` in the workspace and
   `cargo test -p rpt-import-core --test fidelity` (D014 corpus gate).
4. New user-facing behaviour gets a deterministic test (browser E2E for canvas
   gestures, node tests for pure logic, contribution tests for manifest
   surfaces).
5. No new dependency without a decision note (license, size, alternative).
6. One commit per work package; no push.

## 16. Build and release

- `npm run compile` builds the host (`esbuild.mjs`) and the four webview apps
  (`webview/build.mjs`), then typechecks.
- `npm run build:wasm` rebuilds the node-target WASM facades.
- `npm run build:wasm:web` rebuilds the web-target runtime and
  `@rpt-studio/runtime`.
- `npm run package` builds production bundles and runs `vsce package`.
- `node scripts/capture-assets.mjs --screenshots` regenerates the README /
  Marketplace screenshots from the real bundles.

The repo is source-first: nothing under `extension/vendor/`,
`extension/runtime/wasm/`, `extension/runtime/dist/`, `extension/webview/dist/`
or `extension/dist/` is tracked — the compiled wasm and the bundles are
generated build artifacts (`.gitignore`, `TODO.md` §0). A fresh clone
builds them in this order:

```bash
cd extension
npm install
npm run build:wasm
npm run build:wasm:web
npm run compile
```

`build:wasm` writes the node-target facades under `extension/vendor/`;
`build:wasm:web` writes the web target under `extension/runtime/wasm/` and the
`@rpt-studio/runtime` bundle under `extension/runtime/dist/`; `compile` writes
the host and webview bundles. Both wasm scripts run the npm `wasm-opt -Oz` pass
(`scripts/optimize-wasm.mjs`) — wasm-pack's bundled
binaryen 117 crashes on these modules, so the `wasm-opt` devDependency is used
instead.
