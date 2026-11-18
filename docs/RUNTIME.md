# Client template runtime (WASM)

The runtime is **not an exporter**. Exporters emit template *sources* for foreign engines (Handlebars, Razor, …) that run in someone else's stack. The runtime **is the engine for the rpt-studio format itself**: a WASM interpreter of `.rpts` templates ([FORMAT.md](FORMAT.md)) that consumers embed in their own web client, so template + data → rendered document entirely in the browser. No server-side rendering step; data never leaves the client.

## Deliverables (D009 pattern)

| Piece | Shape | Status |
|-------|-------|--------|
| `rpt-runtime-core` | Rust crate: `.rpts` document evaluated against data → resolved, renderable document; v2 adds the PDF flow layout (`layout.rs`) + pure-Rust PDF writer (`pdf.rs`). WP16 reads `"2"` directly and migrates `"0"`/`"1"` in memory; the v2 path executes the node-inline fields and resolves external image assets from a `path -> bytes` map | **done** — `crates/rpt-runtime-core` |
| `rpt-runtime-wasm` | wasm-bindgen facade over the core (`render_to_html`, `render_to_pdf`, `supported_format_versions`, `sample_data`, `compute_totals`, `eval_expr`, `barcode_svg`, `barcode_svg_by_node`, plus the `.rptz` surface: `load_bytes`/`probe_container` always, `pack_reportset`/`unpack_container`/`externalize_images`/`embed_images` behind `host`); v2 input + `options.assets` (`path -> base64`) | **done** — nodejs build vendored at `extension/vendor/rpt-runtime` (WP5 links the expression engine: `decimal` feature, getrandom `wasm_js` backend; WP10 adds the barcode encoder facade; WP16 adds v2 + assets; WP21 adds the sealed-container facades) |
| `@rpt-studio/runtime` | npm package bundling the wasm artifact + TS glue for web clients (plus the dependency-free `pageTokens` module: stateless Paged.js handler + `substitutePageTokens`) | **done** — `extension/runtime/` (web-target wasm build + esbuild bundle in `dist/`; WP16 exposes `RenderOptions.assets` and `supportedFormatVersions` `["0","1","2"]`; WP21 adds `loadBytes` for sealed `.rptz` bytes) |
| `rpt-studio.bundleRuntime` | Extension command that emits a deployable runtime bundle | **done** — copies `dist/` + `template.rpts` + the sealed `template.rptz` + runnable sample into `export/runtime/` |
| `.rptz` container support | `load_bytes`/`pack`/`unpack` facades over `rpt-core::container` (sealed file-collection form, D016) | **done (WP17 codec, WP21 facades)** — `rpt-core::container` implements the layout and guards; `rpt-runtime-wasm` exposes `load_bytes`/`probe_container` in the web build and `pack_reportset`/`unpack_container`/`externalize_images`/`embed_images` behind `host`; `@rpt-studio/runtime` renders from sealed bytes ([docs/formats/rptz.md](formats/rptz.md)) |

The runtime shares the IR→HTML rendering conventions (`styleHints`, `@page`, unbound-field placeholders) with the exporters — one core, two delivery shells: exporter shells *emit files*, the runtime shell *executes* (`rpt-export-core::css` is the shared `@page`/style generator).

## Contract

```ts
interface RenderOptions {
  locale?: string; // reserved (v1.x formatting), never silently behavioral
  // WP16 (rpts-v2 §5.6): external image assets for v2 `image.source` paths —
  // a reportset-relative path -> bytes (Uint8Array) or base64 string. Embedded
  // `data:` sources need no entry; a missing path degrades to placeholder +
  // `missingAsset`.
  assets?: Record<string, string | Uint8Array>;
}
interface RuntimeWarning {
  nodeId: string;
  code: "unboundField" | "repeatWithoutCollection" | "unboundConditional" | "unknownOperator" | "unsupportedGlyphs" | "positionedOverflow" | "unresolvedTotal" | "exprFailed" | "visibilityFailed" | "groupsUnsupported" | "missingAsset" | "unsupportedImage" | "tableOverflow" | "checkboxFailed" | "barcodeFailed";
  message: string;
}
interface RenderResult { html: string; warnings: RuntimeWarning[] }
interface PdfRenderResult { bytes: Uint8Array; warnings: RuntimeWarning[] }

interface TemplateRuntime {
  supportedFormatVersions: string[];
  renderToHtml(template: RptsTemplate, data: unknown, options?: RenderOptions): RenderResult;
  // v2 (Phase 3): byte-direct PDF — deterministic, no print pipeline involved.
  renderToPdf(template: RptsTemplate, data: unknown, options?: RenderOptions): PdfRenderResult;
  sampleData(template: RptsTemplate): unknown; // deterministic sample data, mirrors exporters
  // WP4 (docs/FORMAT.md §Totals): report-scope aggregates keyed by total id —
  // the map the exported templates' engine calls resolve against. Page scope
  // is computed by the positioned renderer; group scope needs repeat groups.
  computeTotals(template: RptsTemplate, data: unknown): ComputeTotalsResult;
  // WP5 (docs/FORMAT.md §Expressions): the expression engine exposed to hosts.
  // The designer preview calls it for script bindings — one engine, no mirror.
  evalExpr(
    template: RptsTemplate,
    data: unknown,
    source: string,
    scopes?: ExprScope[],
    print?: PrintState
  ): ExprValue;
  // WP10 (docs/FORMAT.md §Barcode): the barcode encoder exposed to hosts —
  // the same one the runtime renders with. `barcodeSvg` encodes a resolved
  // value (natural size, or the explicit mm extents with a frame);
  // `barcodeSvgByNode` resolves one `barcode` node (symbology from the IR,
  // value from the binding) — the map behind the exported templates' engine
  // calls (`rs-barcode "nodeId"` / `Model.Barcodes["nodeId"]`).
  barcodeSvg(value: string, symbology: BarcodeSymbology, frame?: BarcodeFrame): string;
  barcodeSvgByNode(
    template: RptsTemplate,
    data: unknown,
    nodeId: string,
    scopes?: ExprScope[],
    print?: PrintState
  ): string;
  // D016 (.rptz sealed container, docs/formats/rptz.md, WP21): decode rides the
  // wasm module (miniz_oxide); JS passes bytes only and parses the returned
  // JSON. `assets` are base64 (ready for RenderOptions.assets); the bound
  // render methods merge them with the caller's options (caller wins).
  loadBytes(bytes: Uint8Array): LoadedReportset;
}

interface LoadedReportset {
  template: RptsTemplate;
  assets: Record<string, string>; // path -> base64
  sampleData?: unknown;           // sample-data.json when present
  renderToHtml(data: unknown, options?: RenderOptions): RenderResult;
  renderToPdf(data: unknown, options?: RenderOptions): PdfRenderResult;
}
```

- `template` is a parsed `.rpts` document; `data` is the host application's payload (plain JSON — the host brings its own field model, ERP-agnostic unchanged).
- **v2 input (WP16)**: `"2"` documents execute the node-inline `data`/`repeat` (groups/filter)/`condition`/`hideWhen`/`totalId`/`image` fields; `"0"`/`"1"` files migrate in memory first and produce identical HTML, warnings and PDF (the parity gate lives in `crates/rpt-runtime-core/tests/v2_parity.rs`). `image.source` paths resolve through `options.assets`; embedded `data:` URIs need no entry. Inert roles and `gridRef` have no rendering semantics.
- `supportedFormatVersions` gates loading per the format's compatibility policy ([FORMAT.md](FORMAT.md)); WP16 reports `["0","1","2"]`.
- Warnings keep evaluation honest (unbound fields, unbound conditionals, unknown operators, repeats without `collectionPath` or with a non-array collection): the runtime never invents data and never fails silently. `unsupportedGlyphs` is PDF-only (additive code): characters with no WinAnsi byte are replaced with `?` and counted per node. `createRuntime({ wasm })` accepts engine bytes directly for hosts without file-URL `fetch` (Node, SSR).
- **Visibility guards** (`visibilities[]`, docs/FORMAT.md §Visibility, D014 / WP7): the node (and its subtree) is hidden where the guard script evaluates truthy (suppress semantics), evaluated per placement with the same cursor as the value scripts. An unresolved guard (`expr: null` — the import could not lower it) or a failed script hides too (fail-safe: content the source may have suppressed never shows) and fires the `visibilityFailed` warning (additive code); the HTML surface adds the honest comment, the PDF carries the warning. The positioned paginator evaluates at placement (the hidden subtree never enters the page stream; the page cursor is known, the total page count is not yet — guards reading it evaluate against an absent value); a hidden positioned box keeps reserving its source slot (frames are absolute). One expression engine per positioned render: the guards and the value scripts share the cursor (Global/Shared state included).
- **Groups** (`repeats[].groups[]`, docs/FORMAT.md §Groups, D014 / WP8): the positioned paginator **stable-sorts** the row source by the group keys (outer level first; numbers on exact `Decimal`, strings lexicographically, `null` first; `sortDir: "none"` keeps the data order, unknown values degrade like `none`) and breaks at key change: a closing group prints its footer (the group's last row active), an opening group prints its header (the group's first row active, keep-with-next against the first row — when header + row do not fit both move to the next page); closing groups print innermost-first, opening groups outermost-first. A page break inside a group re-prints the open headers on the continuation page (`repeatHeader`, default true); a row taller than the body cannot share a page with the re-printed headers (the headers stay on the previous page — a row never splits). The last row closes every open group. Group-scope totals accumulate per instance while rows place and resolve where the boundary prints (§Totals; `runningValue`/`rowNumber` under group scope included). **Nested repeats with groups do not execute them** (groups break at body level only): rows render flat + the `groupsUnsupported` warning — the bands never print. Flow documents cannot carry groups (validate rejects; Paged.js never chunks positioned documents).
- **Page tokens** (`{page}`/`{pages}` in body text, docs/FORMAT.md §Page tokens, D014 / WP14): `renderToPdf` substitutes them in a post-pass over the laid-out flow bytes (never pre-layout — wrapping must not depend on page numbers; the digits are never wider than the token glyphs, so no line reflows; margin boxes resolve their own templates; positioned documents substitute at value-render time). Paged.js hosts resolve the flow HTML through the dependency-free `@rpt-studio/runtime/pageTokens` module: a stateless handler (`afterRendered(pages)` — one pass over the rendered pages) plus the pure `substitutePageTokens(root, page, total)`; register it with Paged.js's `registerHandlers(PageTokensHandler)` before `preview()` and it resolves the body tokens on every rendered page (a surface opts out per render with `new Previewer({ pageTokens: false })` — the designer's design view does, the template literal is the WYSIWYG of the intent). Direct browser print without Paged.js has no DOM hook (pagination happens at print time): body tokens stay literal there — the guidance is: page numbers in the body ⇒ `renderToPdf` or Paged.js.
- **Rich runs** (`node.runs[]`, docs/FORMAT.md §Runs, D014 / WP9): a text node renders its run tree — styled runs emit a `<span>` with the closed run-style declarations (HTML) and switch the PDF face per run (bold/italic select the base-14 counterpart); a `"\n"` run is the hard break (`<br>` / PDF line break). Runs never evaluate expressions — the node's binding does.
- **Images** (`node.kind: "image"` + `assets[]`, docs/FORMAT.md §Images, D014 / WP9): an image node whose `assetId` resolves renders the media — HTML embeds the data URI (`data:<mediaType>;base64,…`) inline, the PDF embeds real bytes as image XObjects. **Embeddable encodings in the PDF**: JPEG (passes through verbatim with `/DCTDecode`), PNG (decoded to raw 8-bit samples; alpha rides an `/SMask`; interlaced or 16-bit-deep PNGs are not decoded), BMP 8/24/32-bit uncompressed (including the bare-DIB form the Crystal decoder reconstructs). Anything else (GIF, TIFF, metafiles, …) renders on the HTML surface but warns `unsupportedImage` in the PDF and draws nothing — never a guess. A placement whose `assetId` does not resolve (or is absent — the source did not carry the bytes) renders the honest empty box + `missingAsset` warning in both surfaces.
- **Tables** (`node.kind: "table"`, docs/FORMAT.md §Tables, D014 / WP9): the grid renders as `<table class="rs-table">` with a `colgroup` pinning the authored column widths in mm; cells carry their authored spans and styles; cell children evaluate like body leaves (visibility guards included). Flow documents break **whole rows** between pages — a row taller than the body or a span crossing the break warns `tableOverflow` (the row still renders on one page); positioned tables clip at their frame box and warn `positionedOverflow` (the box is real geometry the neighbours position against). Leaf content that cannot render in a positioned cell (a container, an image) warns `tableOverflow` — the cell keeps its text/field leaves.
- **Barcodes** (`node.kind: "barcode"`, docs/FORMAT.md §Barcode, D014 / WP10): the value resolves through the bindings registry exactly like a field (strict text semantics — strings as-is, numbers through the fields' `String()` conversion) and the runtime encodes it to the module matrix: Code 128 (code set C for all-digit even-length values, set B otherwise, mod-103 check), Code 39 (ISO wide/narrow table), EAN-13 (check digit validated or computed), QR (byte mode via the `qrcode` crate). HTML renders the `<svg>` at the natural size (flow module 0.5 mm, bar height 12 mm, quiet zone 2 modules for the 1-D symbologies — horizontal only — and 4 for QR) or the symbol filling the positioned frame box; the PDF draws one rect per merged dark run (never a glyph). Anything the encoder rejects (charset, length, check digit) or a non-text value renders the honest empty box + `barcodeFailed` (`ExprFailed` when the script fails) — the symbol is never guessed.

## Expression evaluation (`bindings[].expr`, D014 / WP5)

Script bindings run on the sandboxed Rhai engine factory (`crates/rpt-expr`; [docs/EXPRESSIONS.md](EXPRESSIONS.md)
is the alias catalog). The runtime evaluates each script **where its node is placed** — print-time
is the default and only pass (the `WhilePrintingRecords` family is a compile-time no-op; see the
practical subset below). The cursor the runtime passes carries:

| Cursor piece | Filled with |
|--------------|-------------|
| data root + loop scopes | The render data; `field("alias.path")` resolves innermost-alias-first (identical to field bindings) |
| `total("id")` | The `totals[]` registry resolved by id with the same rules as display nodes (final kinds = completed bucket; running kinds = as-of the current row; page scope = the finished page bucket) |
| page counters | Positioned backends: `page_number()`/`total_pages()` of the placement. Flow documents: absent (no value) |
| record counters | The innermost repeat's rows: `record_number()` = 1-based index, `on_first_record()`/`on_last_record()`, `previous("field")`/`next("field")` from the same collection. Outside a repeat: absent |
| document properties | **Only what the host provides** (`evalExpr`'s `print` argument — print date, report title, …). The render pipeline itself never invents a timestamp (PDF byte-determinism); absent properties evaluate to no value. The wall-clock aliases (`now()`/`today()`/`date_now()`) are the explicit exception: a script that calls them reads the host clock (UTC) by choice, and such a template is not byte-deterministic by construction |
| Global/Shared maps | Crystal `GlobalVar`/`SharedVar` state persisted across the evaluations of one render (`Local` variables live in the script) |

**Practical subset (honest limits).** Evaluation-pass attributes (`WhileReadingRecords`,
`BeforeReadingRecords`, `EvaluateAfter`) are no-ops: every binding evaluates at its placement
(print-time). Scripts that walk the *whole* row source during reading (two-pass behaviours) are not
modeled — a formula needing pre-computed state over all rows belongs in `totals[]`. Group numbers
(`group_number()`) arrive with the repeat groups (WP8). A failed compile/evaluation is an
`exprFailed` warning (additive code) plus the honest placeholder — never a silent blank, never a
guessed value.

**Preview parity.** The designer preview does not re-implement the engine: it calls `evalExpr`
(the vendored wasm) with the scopes it collects while walking and the sample data — acceptance
test: the same formula yields the same value in `renderToHtml` and `evalExpr`
(`crates/rpt-runtime-core/tests/exprs.rs`).

## Row filters (`repeats[].filter`, D014 / WP11)

The repeat's lowered record selection (docs/FORMAT.md §Filters) runs **per source row** with the
loop scope active; truthy keeps the row. The selection is the repeat's **row source** — every walk
reads the selected rows:

- the positioned paginator (the grouped walk sorts the selected rows before breaking; page and
  group buckets feed from placed rows only) and the flow chunker (HTML + PDF);
- the report-scope totals (`TotalEngine` builds its buckets from the same selected row source);
- the crosstab/chart row-source walks (a matrix/chart over a filtered repeat aggregates the same
  rows the placement walks).

The cursor sees the **source** position during selection (reading-time semantics):
`record_number()` is the row's source index, `Previous`/`Next` read the source neighbours; totals
never resolve inside a selection. A script that cannot be evaluated for a row drops it and raises
the additive `filterFailed` warning (fail-safe: content the source may have selected out never
shows). The preview data view evaluates the same script through `evalExpr` — no TS mirror.

## PDF strategy (phased, per D010)

| Phase | How the PDF is produced | Trade-off |
|-------|------------------------|-----------|
| **v1** | `renderToHtml` → paginated HTML (`@page` conventions identical to the Paged.js preview) → host page loads **Paged.js** → **browser print pipeline** produces the PDF | Reuses the whole existing pipeline; Chromium-class typographic fidelity; PDF comes from the browser's print engine (honestly documented: no byte-level control) |
| **v2** | `renderToPdf` — a Rust PDF writer in WASM produces the bytes directly in the client | Byte-direct output, deterministic, no print dialog; v2 scope below (base-14 fonts, no kerning/shaping) |

v2 is shipped and opt-in: v1's HTML output remains the shared substrate, and the two share the same evaluation semantics and warnings.

### v2 scope (font strategy, D011)

- **Fonts**: PDF **base-14** (Times / Helvetica / Courier families with `WinAnsiEncoding`), **not embedded** — no licensing question, no bundle weight, fully deterministic. Layout widths follow the standard AFM tables (accented Latin letters use their base-letter width). Consequence: Latin-script text only; non-WinAnsi characters render as `?` with an `unsupportedGlyphs` warning. Embedded-font support is a future *additive* option (new font objects, same format version).
- **Layout**: flow layout mirroring the HTML pipeline's CSS conventions — browser defaults (`<p>` margin 1em, 12pt serif body, line-height 1.2), adjacent-margin collapsing, inline `field` spans, `backgroundColor`/borders/padding, `textAlign`, text transforms, `letterSpacing`, and `@page` margin boxes (running header/footer + `n / total` page counter, 9pt `#444`). Boxes fragment across pages like CSS `box-decoration-break: slice`.
- **Not modeled (honestly)**: kerning, OpenType shaping/ligatures, `justify` (renders as left-aligned), custom/embedded fonts, images (none exist in IR v0). The preview/print pipeline remains the fidelity path.

## Runtime bundle (`rpt-studio.bundleRuntime`)

Emits under `export/runtime/`:

```text
runtime/
  rpt-runtime.wasm        # the interpreter (single cross-platform artifact)
  rpt-runtime.js          # ESM glue: load wasm, expose TemplateRuntime (createRuntime)
  pageTokens.js           # dependency-free Paged.js handler for body page tokens (§Page tokens)
  template.rpts           # the report, canonical distribution name
  template.rptz           # the sealed alternative (same reportset, one file; loadBytes)
  index.html              # runnable sample: render + Paged.js preview + print button + byte-direct PDF download (v2)
  README.md               # embed instructions + supported format versions
```

Deliberately dependency-light: wasm + one ESM glue; `pageTokens.js` is a
separate, DOM-only module hosts load when they run the v1 HTML pipeline through
Paged.js (`renderToPdf` needs nothing else). Paged.js itself is loaded by the
host page. The sample needs HTTP (`npx serve export/runtime`) — browsers do not
fetch WASM over `file://`.

## Guarantees

- **Pure**: template + data in → HTML/PDF out. No network calls, no telemetry, no persistence — data stays in the client.
- **Deterministic** (PDF): same template + data → byte-identical output (no timestamps, no HashMap-dependent layout). Exception by construction: a template whose scripts call the wall-clock aliases (`now()`/`today()`/`date_now()`) reads the host clock on every render.
- **Format-aware**: refuses `schemaVersion` values outside `supportedFormatVersions`.
- **Honest**: degradation is reported via `warnings`, matching exporter conventions; the same input produces the same warning list in `renderToHtml` and `renderToPdf`.

## Open questions

- v2.x: embedded-font option for custom typography (licensing + bundle weight to be decided before shipping any font file).
- ~~Compiled/sealed template artifact — post-v1, only if a consumer need appears~~ — **closed by D016, landed in WP17/WP21**: the `.rptz` container ([docs/formats/rptz.md](formats/rptz.md)) is the sealed distribution profile, and also a first-class workspace form. It seals the reportset's files, not semantics: `label`/`notes` and the loss ledger stay in the manifest (they are part of the template's meaning, not editor chrome). `loadBytes` renders directly from the sealed bytes; `bundleRuntime` emits `template.rptz` beside `template.rpts`.