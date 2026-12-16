# Decisions

> Internal planning documents (`EXECUTIVE-PLAN.md`, `REWRITE-PLAN.md`,
> `UX-ROADMAP.md`, `docs/production/`) are referenced by name; they are not part
> of the public export.

## D001 — Surface = VS Code extension (not Tauri)

**Status:** accepted  

Standalone Tauri was explored then rejected: templates belong in the git workspace; VS Code/Cursor Webview is enough for GrapesJS; better OSS contributor path.

## D002 — Neutral IR + pluggable exporters

**Status:** accepted  

Editor must not hard-code Razor. Export Handlebars, Razor, Vue, etc. from one project.

## D003 — Reject banded authoring as product UX

**Status:** accepted  

Banded designers (Crystal et al.) force continuous workarounds for few edge cases. UI = HTML sections + Field + Repeat (+ later Conditional).

## D004 — GrapesJS as assembled editor, not an SDK product

**Status:** superseded by D008  

End users get a ready visual editor inside the extension. We may use GrapesJS OSS under the hood; we do not ship “build your pagebuilder” as the value prop.

## D005 — MVP exporters / importers

**Status:** accepted  

- Export: Handlebars + Razor  
- Import: Crystal `.rpt` first; SSRS RDL next (best-documented)

## D006 — No ERP-specific core

**Status:** accepted  

No ERP-specific paths, XSD, or namespaces in core. Adapters stay outside or under `examples/` later.

## D007 — PDF out of MVP core

**Status:** accepted — amended by D010  

PDF is a downstream concern (Chromium, WeasyPrint, app pipeline). **Amendment (D010):** a client-side runtime deliverable now renders PDFs directly in web clients — still outside the editor/core pipeline.

## D008 — UI engine: Puck + Paged.js (supersedes D004)

**Status:** superseded by D013  

Editor = **Puck** (`@puckeditor/core`, ex `@measured/puck`, MIT) assembled inside the webview: a React config of report components (Section / Field / Repeat, later Conditional) over a plain-JSON data model that adapts 1:1 to the project IR. Print pagination = **Paged.js** (CSS Paged Media: `@page`, page breaks, running headers, page counters) rendered by a **separate preview command**, never inside the drag-and-drop canvas.

Rationale: reports are paginated print artefacts. GrapesJS has no pagination model and an opaque project format; Puck's data is plain JSON (clean IR adapter) and its headless `<Render>` path doubles as the render engine for the Paged.js preview. PDF stays downstream (D007 unchanged).

## D009 — Rust core + WASM delivery, TS shell

**Status:** accepted

The project's core logic (IR types, importers, exporters) lives in Rust under `crates/` and is delivered to the VS Code extension host as **WebAssembly only**. TypeScript is a thin shell: commands, Puck webview, workspace I/O, quick-pick UI.

Rationale:

- The founding decode work ([rpt-rs](https://github.com/MrSrsen/rpt-rs), MPL-2.0) is Rust; the Crystal importer depends on it directly (`rpt-reader` + `rpt-model`, git dependency pinned to a commit — upstream is not on crates.io and its API is unstable).
- WASM ships as one cross-platform artifact inside the VSIX: no per-OS sidecar binaries, no binary-path settings.
- `Rpt::read(impl Read)` accepts in-memory bytes and `rpt-model` is WASM-safe, so the decode pipeline fits the `probe(bytes)` / `import(bytes)` contract.
- `Rpt::decode_coverage()` / `saved_data_status()` feed the lossiness report - the retired lossy contract is machine-readable. *(Superseded by D014: the three string lists are gone; the machine-readable contract is the loss ledger in `.rpts` + the catalog gate in `docs/LOSS-MAP.md`.)*

Consequences:

- No CLI sidecar; CI smoke tests load the wasm module from Node.
- IR types are owned by Rust (`rpt-core`, serde) with [`ir-schema.json`](ir-schema.json) as the cross-language contract; TS validates IR files against the schema.
- Exporters are ported from TS to Rust (`rpt-export-core` + `rpt-export-wasm`) with parity tests against the TS baseline (commit 11429ce) before the TS package is removed.

## D010 — rpt-studio format (`.rpts`) + client-side template runtime (WASM)

**Status:** accepted

Two linked commitments:

1. **The format is first-class.** The IR JSON gets a formal spec ([FORMAT.md](FORMAT.md)): public identity (`.rpts`, JSON, diffable), versioning/compatibility rules around `schemaVersion`, and an evaluation-semantics contract (bindings, repeats, placeholders, `styleHints`, `@page`) that every consumer — designer, exporters, runtime — must follow. Workspace project files use the `.rpts` name; the pre-rename `report.rptstudio.json` stays readable (legacy fallback, FORMAT.md).
2. **The format ships with its own engine.** Alongside exporters (which emit sources for foreign engines), a **runtime** interprets `.rpts` directly: `rpt-runtime-core` + `rpt-runtime-wasm` (D009 pattern) delivered as `@rpt-studio/runtime`, embedded by consumers in their web clients. Template + data → rendered document entirely client-side; the host brings its own data.

PDF strategy is phased ([RUNTIME.md](RUNTIME.md)): **v1** — the runtime renders paginated HTML (`@page` conventions shared with preview/exporters) and the **browser print pipeline** produces the PDF; **v2** — a pure-WASM PDF writer (`renderToPdf`) for byte-direct output. This amends D007: PDF stays out of the editor/core pipeline, but client-side PDF generation becomes an explicit runtime deliverable, not merely "downstream".

Consequences:

- Exporters remain first-class for server stacks; the "PDF runtime" exclusion in the export shortlist is superseded as a *runtime* deliverable.
- Evaluation semantics must stay consistent across exporter cores and the runtime core — FORMAT.md is the shared contract.
- The runtime is pure (no network calls, no persistence) so it can be embedded in any web client.

## D011 — Runtime v2 PDF writer: base-14 fonts, byte-direct

**Status:** accepted

`renderToPdf` (Runtime v2, Phase 3) is a **pure-Rust PDF writer** in WASM (no PDF crates): a flow-layout engine over the same resolved document + evaluation semantics as `render_to_html`, serialized to a deterministic PDF 1.4 file. Fonts are the **PDF base-14** set (Times/Helvetica/Courier, `WinAnsiEncoding`) with widths from the standard AFM tables; **no font embedding**.

Rationale:

- Base-14 fonts need no font files → zero licensing risk (OSS), no bundle weight (+90 KB wasm for widths/layout vs an embedded-font engine), byte-deterministic output.
- The preview/print pipeline (v1) remains the typographic-fidelity path; `renderToPdf` is the byte-direct path — two outputs, one evaluation contract, identical warnings.
- The glyph constraint is machine-checked: non-WinAnsi characters render as `?` and raise an `unsupportedGlyphs` warning; the documented trade-off (Latin-script only, no kerning/shaping, `justify` → left) is documented in [RUNTIME.md](RUNTIME.md).

Consequences:

- Embedded-font support is a future *additive* option (font strategy question stays open in RUNTIME.md until a consumer need appears).
- The layout engine models the CSS conventions the HTML pipeline relies on (browser defaults, margin collapsing, inline field spans, `@page` margin boxes) so the two outputs stay visually comparable.

## D012 — Shell-native workspace UX: sidebars own toolset/props/outline, canvas stays in the editor

**Status:** accepted — canvas engine portion superseded by D013; the surface split was consolidated into **one bar** (user directive 2026-11-09: editing surfaces never split across bars, so the secondary-sidebar draft below is withdrawn)

All editing chrome moves out of the designer webview panel into native workbench surfaces (complements D008 — Puck was the canvas engine, rendered **canvas-only**; D013 replaces it with a custom paginated canvas):

| Workbench surface | Content |
|---|---|
| Activity bar (icon: sectioned-page SVG) | rpt-studio sidebar: **Reportsets** · **Toolbox** · **Outline** (native tree) · **Refs** · **Props** (webviewView, field schema shared via `src/blocks.ts`) · **Losses** (webviewView, D014 loss ledger) · **Actions** |
| Editor area | Paginated WYSIWYG designer canvas (D013) · Paged.js preview tab |

Interaction model:

- **Canvas is the single mutator** of design state; the extension host relays (`selectionChanged` out, `insertBlock`/`selectBlock`/`applyProps` in) so Outline/Refs/Props stay synchronized.
- Toolbox click = insert (into the selected container's zone, else the root zone); precise placement and reordering stay possible via the canvas keyboard map (REWRITE-PLAN §9). Tree→webview drag is a platform limitation and is not attempted.
- A **working reportset** (any folder with `report.rpts`) is tracked per-workspace; clicking one in Reportsets sets it working and opens the designer against that folder. Refs/Outline read the live canvas state, falling back to the saved IR.

Consequences:

- Puck's field definitions are extracted to `extension/src/blocks.ts` — one source of truth for the designer config, the sidebar Toolbox, and the Props panel editors.
- The designer webview is **pure canvas**: Puck's header (title/undo/redo/Publish), plugin rail, and viewport toolbar are removed. Save = **Ctrl+S** in the canvas or `rpt-studio.saveReport`; undo/redo = **Ctrl+Z / Ctrl+Shift+Z** handled by the canvas. Multi-reportset workspaces save to the reportset's folder (`sourceDir`).
- Props edits round-trip through the canvas (`applyProps` op) so undo/redo history stays in one place.

## D013 — Designer = custom paginated WYSIWYG canvas over IR (supersedes D008)

**Status:** accepted — spike gate green (see below) · Implementation plan: `REWRITE-PLAN.md` (internal)

The Puck flow canvas is **replaced** by a custom paginated WYSIWYG canvas: the designer shows real page sheets (size/margins from `pageSetup`) chunked by Paged.js, with block interactions (selection, insertion bars, drag, block menu, precision layer) on an overlay. The extension host is the single mutator of the IR; the canvas renders IR → HTML → Paged.js sheets and reports gestures back as IR ops. The `irToPuck`/`puckToIr` adapters disappear; `@puckeditor/core` is removed at d6.

This decision closes the five forks opened for the rewrite (`REWRITE-PLAN.md` §2, internal):

| Fork | Closure | Rationale |
|---|---|---|
| F1 document model | **Flow + paged media** (with `styleHints.breakBefore/breakAfter/keepWithNext`, editable `pageSetup`) | Print is flow; an absolute canvas fights the IR, every exporter, the runtime and repeats |
| F2 editor engine | **Replace Puck** with a custom paginated canvas | Puck's flow shell + hidden chrome is a permanent compromise; native-IR rendering removes the adapters and unlocks real page geometry |
| F3 mental model | **Pages + flow sections, never bands** | Pages are output geometry computed by the engine, not authoring containers (D003 unchanged, now structural) |
| F4 chrome | **Shell-native VS Code (D012 kept)** | Sidebars/Props/Outline/status bar already delivered; only the canvas engine inside the editor area changes |
| F5 preview | **WYSIWYG in the canvas** (Design/Data view toggle) | The canvas *is* the page; the Paged.js preview tab is demoted to a side check |

**Spike gate (d1, blocking):** `extension/scripts/spike-chunker.mjs` ran Paged.js 0.4.3 headlessly in Node (happy-dom) on 200 `data-rs-*`-wrapped blocks. Green: all wrapper attributes survive chunking; `break-before: page` yields ordered sheets; re-chunk 60–80 ms against the 300 ms budget. Scope: happy-dom has no layout engine, so overflow-driven pagination is re-validated in the real webview at the d3 E2E gate. Gate outcome → **Paged.js path confirmed** (Plan B, an own block-granularity chunker, is not triggered).

**Capability-semantics steal map (naming/originality policy).** Reference products — banded report designers and canvas editors alike — are mined **for capabilities and semantics only** (what users need to do: breaks, keep-with-next, guides, data view, page setup), never for screens, menu structures, control labels or vocabulary. In-canvas UI vocabulary is ours (CSS/typography terms: `Break before`, `Keep with next`, `Design view`, `Data view`, `Page setup`) and block names are semantic (`Section, Text, Field, Repeat, Conditional` + root `Page`). Full policy: REWRITE-PLAN §3.

**License notes.**

- **Paged.js** — MIT (verified from its distribution) — used directly as the chunker engine.
- **Puck** (`@puckeditor/core`) — MIT — being retired at d6; no Puck code carries forward.
- Reference/design sources under **AGPL, LGPL, commercial/proprietary or CCL-style licenses** contribute **patterns only, never code** and never mirrored UI text or structure. When a pattern is adopted it is re-derived against our IR and named from our own IA; per-source license verification precedes any code-level reuse (which is by default not attempted).
- The parked register (REWRITE-PLAN §11) holds capabilities deliberately out of d1–d7 (aggregates, repeat header repetition, style properties, new block kinds, multi-select, zoom, watermark, multi-column, wizards, subreports, collaboration, DB connections, localization, absolute positioning, UI mirroring as a standing rejection) with revisit triggers and graduation rules; nothing from it may slip silently into the rewrite.

**Consequences.**

- The designer speaks IR natively: render → chunk → overlay → ops; edits never mutate the chunked DOM.
- One renderer (`renderIrToHtml`) powers canvas and preview tab (design placeholders / data evaluation per [FORMAT.md](FORMAT.md)).
- IR additions are additive only: `styleHints.breakBefore/breakAfter/keepWithNext`, `{page}/{pages}` tokens in `pageSetup`, `sample.data.json` beside `report.rpts`.
- D012's surface split is amended (user directive 2026-11-09): all rpt-studio views live in the single activity-bar container — Reportsets/Toolbox/Outline/Refs/Props/Losses/Actions; the secondary sidebar is withdrawn. Only the webview content is swapped.

## D014 - Function coverage replaces the lossy contract

**Status:** accepted — output/acceptance contract superseded by D018 (2026-11-18): the ledger remains an import audit, not an acceptance state

The string lossiness contract (three lists, declared and then abandoned) is withdrawn. Every catalogued source construct is either executed by the designer, the exporters and the runtime, or listed as `Open` with its source payload, or `OutOfScope` for one of four closed reasons: host-owned data (SQL and connection strings stay with the host, D010), base-14 font licensing (D011), a foreign runtime (a JVM, the CLR or `Packages.*`) and a native library (UFL/DLL). Carrying the original text in the file is not coverage.

This is an explicit product directive, so it is the decision record REWRITE-PLAN §11 requires before parked capabilities are built. It supersedes, for this program:

- the lossy output contract in FORMAT.md and D009
- D013 fork F1 as flow-only, for imported documents: they are `positioned` frames, paged by the runtime, with `schemaVersion` `"1"` so a schema-0 reader refuses the file instead of dropping frames
- REWRITE-PLAN §11.E.11 as a permanent ban on coordinates: frames live on the container; the designer stays free of banded authoring vocabulary (D003 stands)
- the §11 graduation gate (real-use trigger, one item at a time) for the capabilities named in `EXECUTIVE-PLAN.md`

D003 (no banded authoring UX), D006 (no ERP client; the runtime does not execute SQL) and D011 (no font embedding) are unchanged.

Expressions are not a language invented here. The evaluator is **Rhai 1.27** (Apache-2.0 OR MIT, pure Rust, WASM), used as a superset of the report formula languages. Importers lower Crystal (both syntaxes), VB, Java/JS/Groovy expressions, and FRX/MRT/REPX tokens into Rhai. The template exporters do not shrink that language: a construct they cannot print stays a Rhai script evaluated by the same engine. The only constructs outside Rhai are those that need a JVM, the CLR, a native UFL, or the database. `evalexpr` is rejected (AGPL-3.0). Numeric fields use Rhai's `decimal` feature, not `f64`.

The work breakdown is `EXECUTIVE-PLAN.md` version 2. Rhai is the superset: ring 1 is the language and its standard library, ring 2 is native functions we register (dates, print state, aggregates), ring 3 is the only outside (`OutOfScope`: host data, font license, a JVM or the CLR, a native UFL). Exporters do not shrink the language.

## D015 — AI-semantic format v2 + MCP surface

**Status:** accepted — specification in [docs/formats/](formats/) (lands before implementation, per FORMAT.md policy)

The format gains a first-class consumer class — **AI agents managing the report lifecycle end to end** (MCP tools, direct LLM file editing) — and is reshaped for it as `schemaVersion "2"`:

| Fork | Closure |
|---|---|
| Registries | `bindings[]`/`repeats[]`/`conditions[]`/`totals[].nodeIds` are **inlined on the node** (`data`, `repeat`, `condition`, `totalId`): one node, one place to read and patch; invariants become node-local. Breaking → `"2"` with in-memory migration of `"0"`/`"1"` (normative parity: same HTML + warnings before/after) |
| Versioning | `schemaVersion` is decoupled from `layout`; v2 documents carry an explicit `flow`/`positioned` |
| Grid | `pageSetup.grid.columns` + per-node `gridRef {col, span}`: discrete X-coordinates for AI authoring, coherent with `frame` at micrometre precision (same integer derivation, exact match enforced). The grid is derived intent; **frames stay the single rendering truth** — an amendment of D014's coordinate ban, which governs the human designer, not the format's AI surface |
| Behavior | `behavior {overflow, anchor}` per node — the implicit positioned semantics made explicit; defaults equal v1, so migrated documents render identically |
| Roles | Extended with inert provenance roles (`reportHeader`/`reportFooter`/`groupHeader`/`groupFooter`/`detail`); only `pageHeader`/`pageFooter` stay behavioral. D003 stands: no banded authoring vocabulary — the band model of the MCP report is **adapted, not adopted** (bands = metadata on sections) |
| Groups | `repeat.groupBy` ships as **shape only**, coherent with `totals.resetOn` and group roles; bucket evaluation stays WP8, consumers report `groupsUnsupported` |
| Image | `kind: "image"` with relative-path assets (recommended `assets/`); closes the `loss.image.*` families; PDF v2 reports `unsupportedImage` until image XObjects |
| Data contract | `dataSources[]` declarative and inert (query text as documentation) + `fields[].sourceId`/`description`. D006/D010 unchanged in the letter: nothing is executed, no connections |
| Self-description | `label`/`notes` per node, `meta.version`/`author`, AI-grade JSON-Schema descriptions |
| MCP | Extension-hosted server: `create_report` (defaults **positioned + grid 12**, A4, 20 mm margins), `modify_report_layout`, `validate_report`, `render_preview`; resources incl. `reports://{id}/semantic-view` (computed live, never stored) |

Rationale: v0/v1's four frictions for LLM authoring were cross-registry coordination, opaque ids, continuous-unit coordinates (geometric hallucination) and implicit behavior. v2 removes them structurally rather than by prompting.

Consequences: all seven importers, the designer, exporters and the runtime move to v2 in the same work program; the designer human UX stays IR-native and coordinate-free (snap writes `gridRef`); Rhai stays the expression contract (an AST alternative was considered and rejected — no second contract); charts stay parked (trigger: KPI dashboard demand).

**Amendment (2026-11-08, before implementation) — completion register.** The first specification draft (2026-11-05) predated WP6–WP12 and did not carry their closed capabilities. Before any code shipped, the spec was completed so that v2 loses nothing of D014:

| Completed surface | Closure |
|---|---|
| Visibility | `visibilities[]` inlined as node **`hideWhen`** (`{lang, source}` or `null`) — polarity-explicit (truthy = hidden); `null` = unlowered guard, the node stays hidden and the ledger keeps its `Open` row |
| Groups | WP8's **evaluated `groups[]`** (`id`, `keyPath`, `sortDir`, `repeatHeader`, `header`/`footer` bands) is the single v2 form inside `repeat`; the flat `groupBy` "shape only" draft is withdrawn — it cannot express the corpus' sort/reprint/bands, and two representations of one thing is the friction v2 removes. Roles `groupHeader`/`groupFooter` stay inert provenance |
| Filters | `repeat.filter` (WP11) inlined inside `repeat` |
| Kinds | `table`, `checkbox`, `barcode`, `crosstab`, `chart` and text `runs[]` (WP9/WP10) are part of the v2 node model, with their v1 semantics and validation |
| Fields/meta | `fields.format/prompt/default/multi` (WP6), `meta.importer` (WP12), `fields.description/sourceId`, `dataSources[]` |
| Images | **Hybrid** `image.source`: relative path **or** `data:` URI (base64); external assets under `assets/`; naming rule: sanitized original source name → `img-<12hex sha256>` fallback, content dedup, the node's `label` keeps the original-name trace; `fit: contain\|cover\|fill` (CSS vocabulary). The v1 inline `assets[]` registry is retired in v2 (migration materializes the bytes as files) |
| Self-description | Optional **`$schema`** (canonical URL; producers write it), **actionable validation** (structured errors + degradation warnings, expected values included), the **semantic-view** contract (rpts-v2 §13) |
| Workspace | Reportset forms: file `orders.rpts` (zero companions) / container `orders.rpts/orders.rpts` + `assets/` + `sample-data.json` / sealed `orders.rptz` — one id, transparent promotion, explicit demotion (rpts-v2 §2.1) |
| MCP | `bind_field`/`bind_repeat` are obsolete — inline registries make a binding a node patch. Tools: `create_report` (positioned + grid 12, A4, 20 mm; accepts an initial tree), `modify_report_layout` (node ops + merge-patch, id minting, `frame` recomputed from `gridRef`), `declare_data_source`, `validate_report`, `render_preview` (+ `package_report`, D016); resources incl. `reports://{id}/semantic-view` (live), `reports://schema/v2`, node-level reads |

## D016 — Sealed container `.rptz` (file collection + DEFLATE)

**Status:** accepted — specification rewritten before implementation: [formats/rptz.md](formats/rptz.md) (the CBOR/CDDL draft is superseded; no code shipped against it). Pre-release codec revision (2026-11-09): the WP17 zstd implementation was replaced by raw DEFLATE before any `.rptz` artifact shipped; `containerVersion` stays 1 (see the Codec row).

`.rptz` is the sealed form of a report: **one file containing the whole reportset** — the v2 manifest (byte-identical to the `.rpts` file) plus its referenced `assets/` files and `sample-data.json`, as a collection of file entries. Layout: `RPTZ` magic, u16-LE `containerVersion` (independent of the IR's `schemaVersion`), flags (bit 0 = sha256 trailer), entry table (name, codec, sizes, per-entry sha256), one raw DEFLATE stream per entry, 256 MiB expansion cap, entry-name grammar as anti-traversal guard. Closes RUNTIME.md's sealed-artifact open question.

| Fork | Closure |
|---|---|
| Positioning | Distribution artifact **and** first-class workspace form: a reportset is a file (`orders.rpts`), a container folder (`orders.rpts/orders.rpts` + companions) or a sealed file (`orders.rptz`) — one id, one canonical form; an `.rpts` form and `orders.rptz` of the same id = loud ambiguity error with an explicit resolution command; conversions are explicit (`convertToRptz`/`convertToRpts`, replacing after confirmation) |
| Container model | **File collection, not a monolithic payload**: entries are the reportset files (manifest exact bytes + referenced assets + sample data), fixed order, per-entry DEFLATE. The codec is schema-agnostic (entries in, entries out) — `containerVersion` and `schemaVersion` fail independently for real |
| Codec | **Raw DEFLATE (RFC 1951) via `miniz_oxide`** — pure Rust, already in the workspace (PNG inflate), no C toolchain, small wasm footprint. The pre-release revision replaced the initial zstd/zstd-sys/ruzstd implementation (WP17) before any `.rptz` artifact shipped; `containerVersion` stays 1 and the spec changelog records the correction |
| CBOR | **Withdrawn before implementation.** The draft (CBOR payload with an embedded assets map + CDDL schema) had no remaining advantage once assets became entries and the manifest travels as exact JSON bytes: it required a second full codec and a second normative schema to keep in sync forever, made round-trips non-byte-exact (re-serialization) and coupled the container to every IR version. Measured on the corpus: after compression, CBOR ≈ minified JSON in size; against the on-disk pretty JSON it saves ~10–13% of the document — a rounding error next to image bytes. `rptz.cddl` is retired; `ir-schema-v2.json` is the single normative schema |
| Decimals | Exact decimals ride the manifest's JSON text (`serde_json arbitrary_precision`) — no binary64 for money (D014/WP5 upheld); no CBOR tag 4 needed |
| Integrity vs reproducibility | sha256 per entry always + sha256 trailer on by default (integrity is a property of the file); byte-reproducibility holds within a pinned toolchain, cross-version `miniz_oxide` stability explicitly **not** claimed |
| AI boundary | Agents edit sealed reportsets through MCP only (unpack → ops → pack): the binary is machine-first; direct LLM file editing is a `.rpts` capability by design. The MCP surface treats all forms transparently |
| Tooling | Codec in `rpt-core::container`; `pack`/`unpack`/`load_bytes` wasm facades; `@rpt-studio/runtime` gains `loadBytes` (decode inside wasm — no JS compression dependency); MCP gains `package_report` + `reports://{id}/artifact` |

Consequences: the runtime bundle gains `template.rptz` as the sealed alternative to `template.rpts`; git guidance is documented (`.rpts` for human-reviewed repos, `.rptz` machine-first/LFS-friendly); the workspace scanner treats the three forms as one report id.

## D017 — User-friendliness parity: every agent capability gets a human path

**Status:** accepted as program intent — work breakdown in `UX-ROADMAP.md`. The custom-editor architecture is **spike-gated** (WP28); this decision does not seal it.

D015/D016 made the agent surface first-class (MCP tools, live semantic view, sealed artifacts). The human surface is held to the same contract: **every MCP capability has at least one first-class human path**, and the authoring gestures are direct manipulation rather than a form that describes them. The parity matrix in UX-ROADMAP §3 is the gate; a row is green only when the UI ships with a deterministic test.

User-friendliness is defined as six clauses: immediacy (~100 ms feedback on the page), direct manipulation, safety (no silent data loss), human language (the IR stays technology), discovery (the first five minutes work without a manual) and craft (theme, accessibility, localization).

**Decision register.** Only ripe decisions are taken; the rest carry explicit triggers (UX-ROADMAP §2):

- **Decided now:** the parity gate; click-to-bind + insertion-bar QuickPick + Props completion as the binding gesture (tree→canvas drag stays unattempted — platform limitation, D012); the D012/D013 surface and vocabulary guardrails (no ribbons, no band vocabulary, no webview wizards).
- **Spike-gated:** the designer document lifecycle moves to a custom editor (`CustomEditorProvider`/`CustomTextEditorProvider`) only after a time-boxed spike compares the options across the three storage forms (file, container, sealed) — including hot exit, backup, undo/redo mapping and autosave atomicity. The WP24 dirty marker is an explicitly disposable shim.
- **Landed with triggers:** zoom was decided at WP26 start with a full mm↔px audit (closed); i18n infrastructure landed after the UI vocabulary freeze at WP31, with the per-app strings-module policy from WP24 onward (see the WP31 amendment below).

**Consequences.** The UX program runs as WP24–WP31 (UX-ROADMAP §4) under the same verification chain as D014/D015 (compile + full suite; corpus gate when Rust is touched; deterministic tests for new UI behaviours; one commit per WP, no push). D003 (no banded authoring), D006 (no ERP coupling), D010/D011 (runtime and PDF boundaries) and D015/D016 (format and MCP) are unchanged.

**Amendment (2026-11-10, WP24.5 confirmation) — the designer lifecycle targets `CustomEditorProvider`.** User directive: the platform owns dirty state, undo/redo, hot exit, backup and multi-view; the hand-rolled singleton is retired. The confirmation record fixes the mechanics:

| Surface | Closure |
|---|---|
| Selector | `*.rpts` and `*.rptz` custom editors, `priority: default`. The container form is the **manifest URI** (`<id>.rpts/<id>.rpts`); `openCustomDocument` detects it by path (`basename(dirname(uri)) === stem`) and loads manifest + assets + sample data. The same selector never opens the manifest as a file form because the document model resolves the container first. |
| Document model | One `CustomDocument` per resource: IR + assets + sample data + reportset form. File and container forms share the manifest URI; the sealed form is the `.rptz` URI. `supportsMultipleEditorsPerDocument: true`; every view receives document changes, selection and zoom stay view-local. |
| Undo/redo | One `CustomDocumentEditEvent` per canvas op, carrying `before`/`after` IR snapshots (documents are small; no inverse-op matrix) and a human label derived from the op. VS Code owns the stack; the webview's Ctrl+Z/Ctrl+Shift+Z relay to the workbench `undo`/`redo`. The internal `History` is retired on this path. |
| Hot exit / backup | `backupCustomDocument` serializes the whole reportset as `.rptz` bytes with the existing codec (manifest + assets + sample data); restore unpacks them. One backup artifact for all three forms, no second format. |
| Save | Validate through the v2 core before writing. Folder form: assets and `sample-data.json` first, manifest last (a partial write never points at missing companions); file and sealed forms write their single resource. `revertCustomDocument` reloads from disk. |
| Active editor | Sidebars (Props/Outline/Losses) follow the active custom editor via the webview panel's `onDidChangeViewState`; with no active designer they fall back to the saved working reportset. |
| Risks | Hot-exit/autosave/multi-view runtime behaviour is **proven in WP28 acceptance** (close/reload restore, undo/redo, two views, folder + sealed). Form conversions while open and working-set ambiguity keep their explicit commands; the provider rebinds or reopens, never guesses. |
| Fallback | `CustomTextEditorProvider` for the text `.rpts` form **only** if WP28 proves the custom editor cannot safely express the folder form; the sealed form stays on `CustomEditorProvider`. The fallback requires recorded evidence, not preference. |

**Amendment (2026-11-12, WP31 craft close) - localization boundary and the axe dev dependency.**

- **i18n (U5) is implemented with an explicit technical boundary.** The workbench manifest (`package.nls.json` / `package.nls.it.json`, 86 strings), the polished notification copy (`src/userCopy.ts`), host notifications/QuickPicks (`src/hostCopy.ts`), sidebar trees (`src/sidebar/sidebarCopy.ts`), block names/details/field labels/help/options (`src/blockCopy.ts`), the loss catalog (`src/lossCopy.ts`) and every guided fix form (`src/lossPatchForm.ts`) ship in English and Italian, as does every webview chrome string. Lower-layer exception text from the Rust cores and the pure reportset path model remains English by design (technical diagnostics, not UI copy); every UI key falls back to English, so the pass is incremental and cannot break the UI.
- **New dev dependency: `axe-core` 4.14.0 (MPL-2.0), dev-only.** It is used by `scripts/test-webviewA11y.mjs` to run WCAG A/AA on the real designer, preview, Props and Losses bundles; it is not shipped in the extension or the runtime. Size: ~1.3 MB installed, test-time only. Alternative considered and rejected: hand-written WCAG heuristics (no shared rule coverage, would drift). The gate requires zero critical violations; the shipped state also has zero serious findings.

## D018 — Coverage or error

**Status:** accepted (2026-11-18)

Every row of the closed construct catalog ([LOSS-MAP.md](LOSS-MAP.md) §3) ends in exactly one of two states:

1. **`Closed`** — the construct is in the IR and executed end to end by the designer, the exporters and the runtime (HTML, and PDF for the visual kinds).
2. **`OutOfScope`** — one of the four external boundaries, unchanged: `hostData` (SQL/connections stay with the host, D010), `fontLicense` (base-14 only, D011), `foreignRuntime` (a JVM, the CLR or `Packages.*`) and `nativeLibrary` (UFL/DLL).

`Open` is **not a state**: it is a defect with a catalog id and an occurrence. A construct that cannot be lowered is a **structured error** (typed code, node/path, message) surfaced by the importer, the designer, the exporters and the runtime — never a placeholder, a comment, an empty box or a silent omission. Decode and inference diagnostics are typed errors/warnings, not coverage states.

D014's output contract is superseded in its acceptance language: its ledger remains an import audit (which source construct was seen, where, and what decision was recorded), not an acceptance state. The coverage gate (`crates/rpt-import-core/tests/fidelity.rs` + [LOSS-MAP.md](LOSS-MAP.md) §3) requires **zero** `Open` rows on the pinned corpus - 68 catalog rows, 3 `OutOfScope`, 65 in the denominator and all 65 `Closed`; the doctrine gate (`extension/scripts/test-doctrine.mjs`) requires zero occurrences of the retired doctrine vocabulary. The four `OutOfScope` reasons are unchanged and closed: no fifth reason exists.

The neutral data model (D019, DM1) is a **new capability**, not a ledger closure: it describes shape, opens no connection and executes no query (D006/D010 stand); importing a model is not a reason to mark a data row closed, and it does not widen the boundaries.

## D020 — Authoring & delivery parity

**Status:** accepted (2026-12-16) — program WP32–WP42, plus WP43–WP49 quality/release follow-ups; plan `docs/production/D020-AUTHORING-DELIVERY.md` (internal)

The format and runtime core (D009–D019) is strong, but the authoring and delivery surfaces still assume an expert: `image.source` is typed by hand, `New reportset` writes a blank IR, project defaults live only in workspace settings, the runtime bundle loads Paged.js from a CDN, there is no build-all, render warnings stay in the output channel, unknown properties are dropped on save, the PDF has no bookmarks and commands are discoverable only through the palette.

D020 closes those gaps by taking **product patterns** observed in `tofilagman/report-designer` (asset picker, starter from sample data, nearest-wins project config with diagnostics and CodeLens, offline runtime bundle with a verify step, build-all with preflight and partial failure, render log, unknown-property round-trip, PDF outline) and re-deriving them against this IR and this architecture. It is an authoring/delivery program, not an architecture change.

**Scope (WP32–WP42):**

| WP | Deliverable |
|---|---|
| WP32 | This decision, the program plan, roadmap/UX/architecture pointers (docs only) |
| WP33 | Image asset pipeline: picker, copy into `assets/<slug>-<hash8>.<ext>`, dedupe by content, Problems diagnostics, PDF-safe formats |
| WP34 | Project config core `rpt-studio.toml`: nearest-wins walk-up, typed sections, line/column issues, no deploy/secrets |
| WP35 | Model-driven starter wizard: Blank / sample JSON / data model / starter template, built on D019 `rpt-model-core`, no parallel inference |
| WP36 | Config surfaces: effective config in commands, CodeLens on config/reportset files, native Problems diagnostics |
| WP37 | Offline runtime bundle: local Paged.js, `verifyRuntimeBundle` (HTML/PDF through the host wasm), corrected sample/README |
| WP38 | Build all: find reportsets, preflight (collisions, missing assets/sample, invalid IR), static site `export/site/<id>/`, partial-failure summary |
| WP39 | Preview render log: stages, timings, structured diagnostics, go-to-block |
| WP40 | Unknown-property round-trip: preserve or block the save explicitly; never silent loss; policy in FORMAT |
| WP41 | PDF outline and metadata: deterministic `/Outlines` from sections, `/Author`/`/Subject`/`/Keywords` from `meta` |
| WP42 | Integration gate and polish: README, TODO, UX roadmap, known limitations, final gate |
| WP43 | Quality follow-up: build-all dirty detection includes custom designer tabs and is scoped to the build root, save verification, target count, cancelled summary; `test:ci`/`test:browser` suite parity |
| WP44 | Quality follow-up: the runtime bundle carries the reportset assets (`assets.json`), the sample and verify pass them, and `verifyRuntimeBundle` renders the sealed copy from its packed assets |
| WP45 | Quality follow-up: `New reportset` creates in the Explorer folder or the active reportset's project folder (container points one level up), with the project config defaults resolved from that folder |
| WP46 | Release follow-up: `engines.vscode` and `@types/vscode` at `^1.140.0`; clean-profile install/list/uninstall smoke on VS Code 1.151.0 |
| WP47 | Quality follow-up: Build All asks for unsaved changes with a QuickPick (files listed, Save and Build/Cancel), saves only the listed editors and polls the dirty tabs instead of awaiting the hanging workbench save command |
| WP48 | Quality follow-up: Build All saves the live designer document through its provider (forced canonical save), re-scans after a legacy workspace-root promotion and builds the canonical file; the UI driver covers the custom-editor Props edit, the legacy promotion, Logs → Go to block and cancel/progress |
| WP49 | Reproducible UI smoke: `extension/scripts/ui-smoke/` + `npm run test:ui` (Playwright-core + `@vscode/test-electron` dev deps); Linux CI job under Xvfb with a cached VS Code and Electron libs |

**Dependencies and invariants.**

- D013 stands: the canvas is the single IR mutator; starters generate IR (no bands, no PageHeader/Detail/GroupFooter vocabulary), and no new surface mutates the IR outside the canvas.
- D018 stands: every new diagnostic is typed; an unsupported construct is a structured error, never a placeholder or a silent omission. New asset/bundle/build diagnostics carry codes.
- D019 stands: the data model is the binding source. The starter wizard projects `dataSources[].model` through the existing `rpt-model-core` parsers and DM3 helpers; there is no second inference in the UI.
- D010/D011 stand: no server, no HTTP, no Chrome, no API keys, no deploy target, no secrets. The runtime bundle is static and offline; the PDF is the WASM writer.
- D009 stands: format/runtime logic in Rust; host-only logic in `vscode`-free TS where testable.
- D015/D016 stand: `.rpts` v2 and `.rptz` remain the storage forms; assets ride the existing container/sealed codecs.
- No new runtime dependency without a decision note (license + size + alternative). TOML parsing uses `smol-toml`; the alternative (JSONC) is recorded in the plan.
- One WP = one commit `Complete WPn (D020): …`, only on a green chain; no push; no `git add -A`; user files stay untracked.

**Non-goals (explicit):** server/HTTP API, deploy target, API key/SecretStorage, Chrome/Puppeteer, BSON, a code-generating block builder (IR-first stands), arbitrary JS libraries in the render, a Node/CLI package (candidate D021), Marketplace publish. The comparison source contributes patterns only — never its architecture, code or UI text.

**Acceptance.** WP32–WP49 committed one per WP; baseline and final gate green (`npm run compile`, `npm test`, `cargo test`, fidelity, doctrine, budget, perf); `create_report` parity row green through WP35; `declare_data_source` stays partial (no D020 use case); zero new `Open` catalog rows; docs updated (D020, PROJECT-CONFIG, RUNTIME/PACKAGING, README); session report kept locally with the internal plan (not part of the public export).
