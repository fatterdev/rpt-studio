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

## D021 — Project/workspace with shared data model and sample data

**Status:** accepted (2026-12-23) — program W5 (plan: 2026-12-23 feedback remediation, internal). **Implementation status (2026-12-24): partially implemented.** W5.1/W5.2 core landed: `dataSources[].modelRef` (XOR inline `model`, model-id grammar, invariant 29) in `ir-schema-v2.json`/`rpts-v2.md` and core validation (`model.refInvalid`, `model.refInlineConflict`), plus the `vscode`-free project core `extension/src/project/workspace.ts` (`findProject`, `loadProjectModels`, `resolveReportModelRefs`, `restoreModelRefs`, `projectSampleData`, `samplePrecedence`, `scaffoldProject`) with its tests. W5.3–W5.6 host wiring/mapping/batch/fixture are landing or remaining: designer/export/bundle modelRef materialization, save-time `modelRef` restore, sample fallback, batch project scaffold, link/detach commands and the acceptance fixture are being finished in parallel. The contract below is authoritative; where it describes host behavior, treat that behavior as landing until the corresponding host integration lands.

rpt-studio is report-centric: every `.rpts` reportset owns its `dataSources[].model` and its own `sample-data.json`. Real legacy projects do not look like that. A Crystal corpus of ~5,100 `.rpt` reports shares one typed DataSet XSD (`DataSetDeckReport.xsd`) and one sample data set across hundreds of reports; the same legacy table names (`sp_*`) recur in every report. Embedding the model in each report duplicates it N times, lets copies drift, turns a model fix into a mass re-import, and leaves batch conversion and table→model mapping with no shared target: every report in a batch becomes its own island.

**Decision.** Introduce an **rpt-studio project** — a folder-scoped workspace entity distinct from the VS Code workspace (a VS Code workspace may hold several projects; a project opens unchanged in any VS Code folder, in the MCP server or in a plain checkout). The project's manifest is the existing **`rpt-studio.toml`** (D020), extended by giving the already-parsed `[data]` keys (`model_dir`, `sample_data`) real semantics. A project is the folder containing the nearest `rpt-studio.toml`; the project owns the shared data models under `[data] model_dir` (default `models/`), the shared sample data file `[data] sample_data` (default `sample-data.json`, project-relative) and the report members under it. A reportset with no `rpt-studio.toml` above it stays in **single-report mode**, unchanged.

### Storage contract — extend `rpt-studio.toml`, no second manifest (W5.1/W5.2 core landed)

A dedicated `rpt-project.json` was considered and rejected: two project-level files would compete for "what is the project", duplicate the nearest-wins walk and the config diagnostics, and split the D020 contract (`PROJECT-CONFIG.md`: reportset > `rpt-studio.toml` > workspace settings > built-in). The `[data]` keys already exist in the format v1 template and are already parsed by `extension/src/config/parse.ts` (`ConfigData.sampleData`, `ConfigData.modelDir`); they simply had no shared consumer. No new top-level section or version bump is required — the format stays `version = 1`, and additive keys stay forward-compatible.

```toml
# <project-root>/rpt-studio.toml — project manifest/config (D020 + D021)
version = 1

[data]
model_dir = "models"             # project-relative POSIX folder; default "models"
sample_data = "sample-data.json" # project-relative file; default "sample-data.json"

[defaults]                       # unchanged D020 sections
page_size = "A4"
orientation = "portrait"
```

Project paths are validated as **relative POSIX paths** (`[A-Za-z0-9][A-Za-z0-9 ._~-]*` segments joined by `/`, no leading `/`, no `..`, no drive letters, no backslashes); an invalid value is a located `config.value` error and disables the shared lookup for that project (loud, D018). Every lookup stays inside the project root (realpath containment; symlink escapes refused). This validation lives in the project core (`findProject` in `extension/src/project/workspace.ts`) and is wired into the host config surface as host integration lands.

**Project files (core landed).** `<project-root>/rpt-studio.toml` (`version = 1`) declares `[data] model_dir` (default `models`) and `[data] sample_data` (default `sample-data.json`) as project-relative POSIX paths. Each shared model is `models/<id>.model.json` (neutral D019 `{ "version": 1, "root": … }`; id `^[A-Za-z0-9_-]+$`). The workspace `.rpts` keeps `dataSources[].modelRef`; `resolveReportModelRefs` materializes the referenced model inline in a copy of the IR for validation, designer, preview, export and runtime, and saving restores the linked form with `restoreModelRefs` (or keeps the source IR). `.rptz` and the runtime bundle materialize the resolved inline model and drop `modelRef`, so sealed/bundle artifacts stay self-contained. Sample precedence, highest first: report override (container/sealed `sample-data.json`) > project `[data] sample_data` > deterministic model-generated sample on the resolved IR > nothing.

**Shared models.** A project model is a **neutral D019 model file** `<model_dir>/<modelId>.model.json` (`{ "version": 1, "root": … }`, the exact `dataSources[].model` contract of `rpts-v2.md` §9.1). `modelId` matches `^[A-Za-z0-9_-]+$`; the file name is `<modelId>.model.json`, with no per-report copies. The original XSD / JSON Schema / XML / CSV is the *import input*: **Import Data Model into Project** will parse it once through `rpt-model-core` (`import_data_model`) and write the neutral model file deterministically (W5.3 host command landing; `scaffoldProject` core writes the manifest, model and optional sample with the manifest last). Keeping the neutral model as the project artifact — not the source XSD — means one contract for designer, MCP and runtime, no second parser path in the UI, hand-editable and diffable JSON, and D019's inert shape-only guarantee (D006/D010 unchanged: no connection, no query, no values). The model contract carries **shape only**: XSD `xs:unique`/`xs:key`/`xs:keyref` identity constraints and table relations/joins remain host-owned (D019 `data-model.md` §5 ignores them); rpt-studio never joins tables, and a relation feature would be its own decision. The model id is the file identity, not the model root name: bindings still use the model's `root.name` (`ReportDataSet.customers.name`).

**Report membership.** A reportset belongs to the project whose `rpt-studio.toml` is its **nearest** config (the D020 walk-up, bounded by the workspace root); nested projects shadow outer ones, so a report belongs to at most one project. The walk starts at the reportset's project folder (container forms point one level up, `projectRootPath`), so a config inside a reportset folder is never a project manifest. The project report list is **discovered by containment** (file, container, sealed and legacy forms; one id per report; `[build] root`/`skip` scope scans, W3 raises the scan cap), never a hand-maintained list that drifts on renames. A legacy `report.rpts` belongs like any other form (read-only, saving promotes it to the canonical file form). A report with `modelRef` outside a project is not in single-report mode: the reference is unresolved and loud (below).

### Model reference in `.rpts` — `dataSources[].modelRef` (W5.1/W5.2 core landed; host wiring landing)

The v2 data model lives on a data source (`dataSources[].model`, `rpts-v2.md` §9.1) and `fields[].sourceId`/`fields[].modelPath` resolve through that source. The accepted shared reference is the additive optional property **`dataSources[].modelRef`** (a model id string), not a new top-level registry. W5.1 landed it in `ir-schema-v2.json`, `rpts-v2.md` §9.1/§11 (invariant 29) and core validation:

```jsonc
"dataSources": [{
  "id": "sp_NoloVeicolo_Dettaglio",
  "kind": "sql",
  "query": "…",                          // inert documentation, unchanged
  "modelRef": "dataset-deck-report"      // → <project>/models/dataset-deck-report.model.json
}]
```

- **Why per source, not top level.** A report can have several sources with different models (the Crystal import produces six `sp_*` sources); each source binds its own `fields[].modelPath`, and a top-level `models` map plus a source→model link would add a second lookup place — against v2's node/source-local principle (D015). `modelRef` sits where `model` already is, and the inline fallback is the sibling property.
- **`model` xor `modelRef`.** A source carries an inline `model` **or** a `modelRef`, never both; core validation rejects both with the typed `model.refInlineConflict` error (landed, W5.1; a malformed id is `model.refInvalid`, invariant 29). Inline `model` remains the single-report and `.rptz` form (backward compatible, self-contained). A `modelRef` is a project-scoped link: valid only while the report is in a project that resolves it. A report copied out of its project fails loudly (`model.refUnresolved`), never silently keeps a stale shape; **Detach from project model** materializes the resolved model inline (explicit conversion, like `.rptz` promotion), and **Link to project model** replaces the inline model with a `modelRef` (explicit, undoable edit; W5.3 host commands landing).
- **Resolution.** `modelRef` resolves to `<project-root>/<data.model_dir>/<modelRef>.model.json`. Exact file name; a missing file is `model.refUnresolved`, an unreadable or invalid model file is `model.refInvalid` (both **errors** with the file path). There is no fallback chain to a farther config: the nearest project is the project (D020). The resolved model is materialized in memory as `dataSources[].model` before validation, binding diagnostics, sample generation, preview, export, bundle and pack; core Rust validation (`rpt-core::validate`) stays pure and sees the resolved IR (invariant 29, landed, checks only the local grammar: `modelRef` matches the id pattern and never coexists with `model`). The pure resolution and sample-precedence logic lives in `vscode`-free TS (`extension/src/project/workspace.ts` + `modelContract.ts`, landed with tests; shared by the extension host and the MCP server like `reportsetCore.ts` and `config/parse.ts`, with file IO at the boundary, D009). Host wiring (designer/preview/export/bundle materialization, save restore, sample fallback, Problems surfacing) is being finished in parallel (W5.2–W5.4).
- **Diagnostics (D018; core resolver landed, host surfacing landing).** Failures are typed in the core resolver: `model.refUnresolved`, `model.refInvalid`, `model.refInlineConflict` (errors), plus `sample.invalid` for an unreadable/invalid project sample. A report with an unresolved ref still opens and can render against provided data (the model is inert), but model-dependent commands (Validate Bindings, Generate Sample, mapping, pack/bundle/export sample resolution) fail with the typed error; nothing is silently dropped.

### Sample data — shared default, per-report override (W5.2 core landed; W5.3 host commands landing)

`[data] sample_data` names the project's shared sample file (a JSON object like today's `sample-data.json`, keyed by model root names). Precedence, highest first:

1. **Report override** — the reportset's own container companion `sample-data.json` (existing contract; requires container form). A sealed `.rptz` carries its own embedded `sample-data.json` and is self-contained.
2. **Project sample** — `<project-root>/<data.sample_data>` when it exists. File-form reports inside a project can use it without being promoted to a container.
3. **Model-generated sample** — `model_sample_data` over the resolved models (deterministic, D019 `data-model.md` §10), computed on the resolved IR (not the raw one, so `modelRef` models participate).
4. Nothing — the data view is empty and the runtime warns as today.

Commands will be explicit about which file they write (W5.3 host commands landing): **Generate Sample Data from Model** on a report writes the report's override (today's behaviour); **Generate Project Sample** writes `[data] sample_data` from the project models once (merging root names; a collision is `model.sample-collision`); **Edit Sample Data** opens the effective file and labels it (override vs project) — editing a shared sample affects every report that has no override. Generated project samples are neutral shape witnesses; real business samples in a shared file are user data and follow the repository's privacy/ignore policy (the product never uploads or executes them, D010/D011).

### Pack, export, runtime bundle, backup (W5.4 host wiring landing)

Every consumer receives the **resolved IR** (models materialized in memory by `resolveReportModelRefs`; the workspace `.rpts` keeps `modelRef`, and saving restores it with `restoreModelRefs` or keeps the source IR). Host wiring for designer, export, bundle and pack is being finished in parallel (W5.4). The artifacts themselves stay self-contained:

- **`.rptz` pack** resolves `modelRef` to the inline `model` and writes the sealed manifest **without** `modelRef`. This amends D016's "manifest byte-identical" rule for referenced-model reports: byte-identity holds for self-contained manifests, while sealing a `modelRef` report materializes the referenced model once (deterministically) so the container stays one self-contained file and needs no new entry kind or `containerVersion` bump (`rptz.md` v1 allows only `report.rpts`, `sample-data.json` and `assets/*`). The sealed manifest is plain v2 with inline models, so older readers see no unknown property. Unpacking yields the self-contained `.rpts`; **Link to project model** re-links it if desired. The workspace `.rpts` is never rewritten by packing.
- **Runtime bundle** (`rpt-studio.bundleRuntime`, `buildAll`): `template.rpts` and `template.rptz` carry the resolved (materialized) manifest; the embedded sample uses the precedence above (override > project > model) and is embedded in `index.html`, so the bundle folder is standalone. `verifyRuntimeBundle` renders the resolved template with that sample and needs no project.
- **Exporters** (Handlebars / Razor / Liquid / Vue) and **sample data** run on the resolved IR; emitted templates contain no project paths and no model copies (templates are code; the model is shape validation and sample data only).
- **Custom editor hot-exit backup** packs the resolved manifest plus the effective sample into the `.rptz` backup, so a restore outside the project still renders.
- **MCP** sees the same project resolution through the shared `vscode`-free resolver; project-scoped operations (list reports, link model, sample precedence) are project-aware.

### Batch convert creates a project; mapping persistence (W4) — batch host wiring landing (W5.5); W4 mapping landed

**Batch convert** will create the project at its run/output root (W5.5 host wiring landing; the `scaffoldProject` core landed and the current W3 batch run layout does not create a project yet): it will write `rpt-studio.toml` (minimal `version = 1`, `[data] model_dir = "models"`, `sample_data = "sample-data.json"`, plus workspace `[defaults]`), `models/<modelId>.model.json` when a reference model is chosen at batch start or created from the first report (W4), `sample-data.json` generated from that model, and each converted report linked via `dataSources[].modelRef` after mapping. Reports that cannot be mapped yet keep their inline models (loud, never a silent link) and are relinked when the W4 wizard applies the mapping; distinct legacy models may also be imported as additional project models if the user declines a shared target. The batch run directory (W3 `<batchDir>/runs/<runId>/`) is resumable, so the project manifest will be written idempotently at run start once batch wiring lands.

**Mapping persistence (W4, implemented).** The table→collection / field→path mapping is a **project artifact** stored next to the model: `<model_dir>/<modelId>.mapping.json` (`version: 1`, `targetSourceId`, `targetModelId?`, `tableMap`, `fieldMap`; source names canonicalized to the declared case by the importer/mapping — D023: the engine is exact and case-insensitive matching is an import/mapping-side correction, never evaluation-time — target paths canonical to the model, leaf kind verified). The host command **rpt-studio: Map Report to Data Model…** (`extension/src/mappingCommand.ts`) plans the mapping through the pure `modelMapping.ts` engine, summarizes mapped/unmapped/ambiguous/type findings, applies partial or complete mappings as one undoable edit (D013: the host/canvas edit path, never a second mutator), and writes `<model_dir>/<targetModelId>.mapping.json` when the report belongs to a project. It is inert JSON (no SQL, no connections), shared across the reports of the project and reapplied by the W4 wizard on re-import and save. In single-report mode the command still applies a mapping in-session (one undo step), but persistence requires a project; no report-level mapping companion is added to `.rptz`.

### Migration and backward compatibility

- Existing reportsets with inline `dataSources[].model` and their own `sample-data.json` continue to load, validate, render, export, pack and save **unchanged**; `schemaVersion` stays `"2"` (additive optional `modelRef`; `ir-schema-v2.json`, `rpts-v2.md` §9.1/§11 and invariant 29 landed, W5.1). Documents without models are untouched.
- Existing `rpt-studio.toml` files remain valid v1; the `[data]` keys are parsed and validated by the project core (`findProject`, `projectSampleData`, `samplePrecedence` landed, W5.2; host wiring landing). No new TOML keys and no version bump.
- Existing `.rptz` files stay readable; new sealed files from project reports carry inline models (self-contained, clean for older readers) once the W5.4 host materialization lands.
- Existing batch output (`imports/<stem>/...`) is not rewritten; batch project scaffold core (`scaffoldProject`) landed, batch host wiring lands with W5.5. An explicit **Create Project** command can wrap an existing folder later (W5.3).
- No mass migration: as host wiring lands, a project adopts reports by placing `rpt-studio.toml`, `models/` and `sample-data.json` above them and linking (`Link to project model`) or converting at batch time.

### What remains single-report mode

No `rpt-studio.toml` above the reportset (or a report outside a project): the reportset owns its inline `dataSources[].model` and container `sample-data.json`; `.rpts` file/container/sealed rules, commands and UI are unchanged; `modelRef` is not usable there (typed error), and mapping persistence across re-import requires a project. A project with one report is just the smallest project; creating a project is opt-in except batch convert once W5.5 batch wiring lands.

### Invariants respected (design constraints for W5.1–W5.6)

- **D013:** the canvas/host designer edit path remains the single IR mutator; link/unlink/mapping are host-applied, undoable edits on the open document (`applyOp`), never direct IR writes from a sidebar. Project files (model JSON, sample JSON, TOML) are not design IR and are written atomically by project commands.
- **D018:** every new failure is typed (`model.refUnresolved`, `model.refInvalid`, `model.refInlineConflict`); no silent fallback to a farther config, a stale copy or a guessed model; `.rptz` and the runtime bundle stay self-contained.
- **D019:** project models are neutral inert shape only; the existing `rpt-model-core` parsers are the single import path; no values, connections or queries; XSD relations stay host-owned.
- **D020:** the project manifest is `rpt-studio.toml`, nearest-wins, no merge, with located config diagnostics; existing parity surfaces (commands, CodeLens, Problems) extend to project actions.
- **D010/D011:** no server, no network, no database; local files only; the runtime stays pure and offline.
- **D016:** the `.rptz` container layout is unchanged; sealing a `modelRef` report materializes the model in the manifest (documented amendment of byte-identity for referenced reports only).

### Alternatives considered

| Alternative | Why rejected |
|---|---|
| Dedicated project manifest (`rpt-project.json`/`.toml`) | Second project-level file and precedence; duplicates D020's nearest-wins config and its already-present `[data]` keys. |
| Keep per-report embedded models only (status quo) | N copies drift; a model fix is a mass re-import; batch and mapping have no shared target. |
| Project = VS Code workspace / multi-root folder | Editor concept, not portable; one workspace can hold many projects and a project must open from any workspace, MCP or checkout. |
| Top-level `models` registry + top-level `modelRef` | Extra indirection and a second lookup place; a report's model belongs to its data source (v2 §9.1), and a report can have several sources. |
| Model as a `.rptz` container entry | rptz v1 entry grammar allows only `report.rpts`, `sample-data.json` and `assets/*`; it would bump `containerVersion` and force every runtime/host to resolve external models; inline materialization keeps sealed artifacts self-contained. |
| Project model = original XSD parsed at load | Second parser path in the UI/host; slower and non-deterministic across parsers; neutral `.model.json` is the D019 contract and is diffable/editable. |
| Symlink/relative sample file inside each reportset | Not portable (Windows) and breaks reportset form rules; project config path plus container override is explicit. |

### Consequences and risks

- **Good (W5.1/W5.2 core landed; host wiring landing):** one model file and one sample per project; editing the shared model updates every linked report's diagnostics, data view and export sample on the next load; batch and W4 mapping share one target; sealed artifacts stay self-contained; single-report flows are untouched.
- **Materialized copies at the boundary:** sealing or bundling a `modelRef` report produces a manifest that differs from the workspace `.rpts` (models inlined, `modelRef` dropped). This is intentional and must be documented in `rptz.md` and `RUNTIME.md`; the core resolver tests pin the contract and host wiring lands in W5.4.
- **Broken links are loud:** moving a `.rpts` out of its project or renaming a model file yields `model.refUnresolved` in Problems; no stale-shape fallback. Detach and relink are explicit commands.
- **Shared blast radius:** an invalid model file breaks model-dependent checks for every linked report (reported per report, with the file path); model files are validated on load and cached by mtime/hash for large projects.
- **Large projects:** discovery is containment-based; the W3 hardening raised the workspace scan cap to 10000 per pattern with `RPT_STUDIO_SCAN_LIMIT` override and lazy IR loading in the Reportsets tree; the project index must never eagerly parse every report or model.
- **Case and portability:** model ids and file names are exact; paths are POSIX-relative; Windows case-insensitive filesystems can shadow `Model.json` and `model.json` — diagnostics on case mismatch, tests on Windows and POSIX.
- **Sample privacy:** a shared sample may be real data; generated model samples are neutral and preferred in git; user data stays local (D010).
- **`.rptz` byte-identity:** D016's "manifest is never rewritten by the container" holds for self-contained manifests; the packer materializes `modelRef` before sealing — an explicit, documented exception, not a silent rewrite of the workspace file.

### Implementation phases (W5, tied to the remediation plan)

| Phase | Scope | Exit test |
|---|---|---|
| **W5.1 Format and config contract — landed (core)** | `ir-schema-v2.json` `dataSources[].modelRef` (xor `model`, id grammar); `rpts-v2.md` §9.1/§11 invariant 29 plus `rpt-core::validate` (`model.refInvalid`, `model.refInlineConflict`) and the TS mirror; `[data] model_dir`/`sample_data` relative-path validation and diagnostics in the project core (`findProject`); docs (`PROJECT-CONFIG.md`, `rpts-v2.md`, `user/data-model.md`). | schema, validate and project-core tests green (`test-projectWorkspace.mjs`); `test-docs` green. |
| **W5.2 Project resolver and sample precedence — core landed; host wiring landing** | `vscode`-free project core `extension/src/project/workspace.ts` + `modelContract.ts` (shared host/MCP): nearest config = project root, report membership, `modelRef` → `<model_dir>/<id>.model.json`, typed `model.ref*`/`sample.invalid` diagnostics, resolved IR (`resolveReportModelRefs`/`restoreModelRefs`), sample precedence (`projectSampleData`/`samplePrecedence`) override > project `[data] sample_data` > model-generated; host wiring of materialization/save restore/sample fallback in designer/export/bundle/preview/MCP landing in parallel. | two reports share one model and sample; editing the shared model reflects in both; override wins; a missing/invalid ref is loud. |
| **W5.3 Project authoring and linking — host wiring landing/remaining** | Create project manifest (`scaffoldProject` core landed); Import Model into Project (writes `models/<id>.model.json` via `rpt-model-core`); Link / Detach / relink report via undoable designer edit (`applyOp`); Generate Project Sample; Edit Sample Data labels the effective source; project-aware Reportsets and MCP listing. | link/unlink preserves bindings and diagnostics; link is one undo step; a project sample edit reflects in unlinked reports. |
| **W5.4 Materialization at boundaries — host wiring landing** | Pack `.rptz` resolves `modelRef` → inline `model` (no `modelRef`); runtime bundle `template.rpts`/`template.rptz` plus embedded sample; hot-exit backup; exporters and sample on the resolved IR; `rptz.md`/`RUNTIME.md` amendment. | `.rptz` and bundle folder render/validate outside the project; self-contained manifests stay byte-identical to the workspace `.rpts`. |
| **W5.5 Batch project and mapping persistence (with W3/W4) — W4 mapping landed; batch project wiring landing** | Batch convert writes the project (`rpt-studio.toml`, `models/`, sample), reference model at start or from the first report, links reports via `modelRef` after mapping; W4 mapping stored at `<model_dir>/<id>.mapping.json` by the landed command (reapply-on-reimport wiring landing); unmapped reports keep inline models loudly. | a batch of 2+ reports shares one model, sample and mapping; mapping survives re-import and save; collision-free paths. |
| **W5.6 Acceptance fixture and docs (with W7) — remaining** | Neutral fixture: N reports, one shared model (typed DataSet XSD), stored-procedure-style root arrays, mixed case, page-header bindings, override vs shared sample; E2E import → map → batch → preview/runtime → export; update `KNOWN-LIMITATIONS.md`, `MIGRATION.md` if needed, `user/data-model.md`, changelog. | `cargo test`, `npm test`, `test-docs` green; the fixture demonstrates no per-report model duplication. |

**Non-blocking follow-ups:** optional `[project] name`/exclusions, a relation/join feature (new decision), project-level rename/move tooling. None block W5.1–W5.5.

## D022 — Crystal report/page-scope fields over root arrays: first-row evaluation

**Status:** accepted (2026-12-23) — W0.7 follow-up (plan: 2026-12-23 feedback remediation, internal); key-lookup rule amended by D023 (the root-array first-row semantics is unchanged)

**Context.** After the case-insensitive binding fix (W0), a fresh import of the Crystal sample (`samples/crystal/report.rpt`) validates with 0 binding diagnostics, but rendering it with `model_sample_data` still emits 70 `value.missing` warnings. All 32 `fieldPath`-bound field nodes and the 3 dynamic runs on `Text1` sit in the `pageHeader` section and bind to columns of root-array tables (`sp_NoloVeicolo_Dettaglio.targa`, `sp_Azienda_Dettagli.RagioneSociale`, …); the 4 expression field nodes calling `field("sp_Azienda_Dettagli.…")` silently render empty. The model path contract (`rpts-v2.md` §9.1 invariant 27; `resolveModelPath` in `extension/src/modelTree.ts`) descends an array into its `item` without consuming a segment, so `root.column` is a valid leaf path at report scope. The runtime data-path walk (`rpt-runtime-core::eval::resolve_path`, `rpt-expr::cursor::resolve_dynamic`, `extension/webview/src/shared/renderIr.ts::walk`) only accepts a numeric index on a JSON array or a Repeat alias. Crystal evaluates database fields placed in a page/report header against the first record of the table; legacy stored-procedure reports normally return one row per table, so the page header is expected to show row 1.

**Decision.** A data-root path walk over a **root array** with a non-numeric column segment reads **element 0** (first row). This is an additive clarification of the shared evaluation contract (`FORMAT.md` §Evaluation semantics, `rpts-v2.md` §12); no schema or IR change.

**Exact semantics.**

- **Data-root walk.** When no enclosing Repeat alias matches the head segment, the walk starts at the data root. At any segment that addresses a JSON array:
  - a segment that parses as a non-negative integer is an explicit index (`root.0.column`, `root.1.column`) — unchanged;
  - a non-numeric segment selects element 0 of the array and the **same** segment continues the walk against that element (`root.column` → `data[root][0][column]`; element 0 must be an object, otherwise no value);
  - an empty array, a missing key or a non-container value at that point resolves to no value — existing `value.missing` (optional) / `value.required` (required) semantics apply; nothing is invented.
- **Key lookup is exact/case-sensitive (D023 — supersedes the W0 case-insensitive fallback).** A key or segment that differs only by case resolves to no value; the Crystal importer canonicalizes legacy references to the declared case at import. The root-array first-row rule itself is unchanged.
- **Repeat aliases are unchanged.** Inside a Repeat the loop alias resolves the current row first (alias-relative paths such as `line.sku` are untouched); an unmatched head segment falls through to the data-root walk and gets the same first-row rule. Repeat `collectionPath` resolution keeps its contract: the path must resolve to an array (a root-array collection path still yields the array for iteration).
- **Scope of application.** Applies wherever the shared data-path walk is used: `field` nodes, dynamic `runs`, `conditional` paths, guards evaluated on data paths, and totals/crosstab/chart/variable paths where they resolve through the shared root walk; `rpt-expr` `field("root.column")` in Rhai scripts gets the same rule. Row-relative resolution inside totals/crosstab/chart is unchanged (the alias or collection head is stripped and the path resolves against the active row).
- **No new diagnostic.** A root-array column bound at report/page scope is legal under the contract and already passes binding diagnostics; the designer Fields panel may still create a Repeat when iteration is intended.

**Affected consumers.** Runtime HTML and PDF (`rpt-runtime-core::eval::resolve_path`, used by `render.rs`, `positioned.rs`, `layout.rs`), expressions (`rpt-expr::cursor::resolve_dynamic` / `resolve_on_row`), and the designer/preview TS renderer (`extension/webview/src/shared/renderIr.ts::walk`). Exporter sample-data resolution and host engines are bound by `FORMAT.md`: emitted templates keep the authored path, and hosts using native template semantics must implement the documented first-row rule or a host helper. Rust and TS mirrors change together so diagnostics, data view, preview, HTML/PDF and export sample data agree.

**Consequences and limitations.**

- Fixes the Crystal sample: 70 `value.missing` → 0, and the 4 expression fields render row-1 values.
- Works for every importer that emits root-array columns outside a Repeat (typed DataSet, JSON and CSV models too), closing the gap between model-path validation and runtime data resolution.
- **First row of the dataset, not "first row of the page".** Crystal's page-header "first record of the page" nuance is approximated by element 0; deterministic and sufficient for single-row stored-procedure tables. Per-page values would be a separate decision.
- A forgotten Repeat over a genuinely multi-row root array in a header shows row 1 instead of warning; that is the documented semantics, not a defect.
- Numeric index segments remain explicit and unchanged; empty arrays stay missing/required.
- No new IO, evaluation surface or security impact; one branch in the walker (O(1)).

**Alternatives rejected.**

- *Importer wraps/creates a row scope or rewrites paths with an explicit index (`root.0.column`)*: the page header binds six different root arrays at once (no single row scope covers it), wrapping the header in a Repeat duplicates it per row, index-in-path is not expressible in `fields[].modelPath` (invariant 27) and host template engines index differently; it fixes only one importer.
- *Keep the strict contract and add a diagnostic/transform*: the report stays unrenderable (70 warnings, or 70 errors on a report Crystal renders), and 5,100 legacy reports would each need a transform; it also contradicts the model path contract that already accepts these bindings.

**Tests and docs.** Unit tests for the root walk (row 0, explicit numeric index, empty array, case-mismatched keys resolving to nothing per D023, alias-first inside a Repeat) in `rpt-runtime-core` and `rpt-expr`; HTML + PDF render tests with a positioned `pageHeader` root-array field and dynamic run across pages; designer data-view mirror test (`renderIr.ts`); exporter sample-data parity test; local-only regression on `samples/crystal/report.rpt` (render with `model_sample_data` → 0 errors, 0 `value.missing`, header values equal row 1). Docs: `FORMAT.md` §Evaluation semantics, `rpts-v2.md` §12, `user/data-model.md` binding wording.

## D023 — Case sensitivity: exact engine, importer-side canonicalization

**Status:** accepted (2026-12-23) — supersedes the case-insensitive lookup rule introduced by W0 (the W0 binding fix and D022's key-lookup bullet); D022's root-array first-row semantics is unchanged

**Context.** Legacy Crystal Reports sources are case-insensitive: a report can declare `sp_NoloVeicolo_Dettaglio.targa` in the model while its formulas and fields reference `sp_noloveicolo_dettaglio.targa` (or another case). W0 answered that by making the engine resolve paths case-insensitively (exact-first, then a unique ASCII case-insensitive fallback, ambiguity refused) across runtime, expressions, formatter, designer and exporters. That mixes two concerns: an **import correction** (mapping a case-insensitive legacy reference onto the declared model case) and **evaluation semantics**. A forgiving engine hides non-canonical IR, lets the same document resolve differently from case-sensitive host template engines (Handlebars, Razor, Liquid, Vue and host data models are exact), turns ambiguity into evaluation-time guessing, and does not guarantee canonical emitted IR.

**Decision.** The **engine is case-sensitive**: every path and key lookup matches **exactly**, with no case-insensitive fallback. Only **import** handles case-insensitivity as an import correction: an importer whose legacy source language is case-insensitive canonicalizes table/field references to the declared case at import, so the emitted IR is canonical exact-case and the case-sensitive engine resolves it. Importers whose source format is case-sensitive preserve exact matching and must not silently map case mismatches. Existing pre-fix converted files require re-import; the engine adds no fallback.

**Engine contract.**
- **Exact only.** Runtime HTML/PDF (`rpt-runtime-core` path walk), expressions (`rpt-expr` `field()`/`param()`), the formatter (`rpt_core::field_format_for` and its TS mirror), designer diagnostics/data view/preview (`modelTree.ts`, `renderIr.ts`), exporters and model validation (`rpt-core::validate`) compare object keys and path segments case-sensitively. A key or segment that differs only by case resolves to no value (`value.missing` / `value.required` as applicable), never a guessed match.
- **Root arrays unchanged.** D022's root-array first-row rule stays exactly as accepted (`root.column` reads element 0 when no Repeat alias matches; numeric segments index explicitly; empty array stays missing; Repeat aliases unchanged); the key lookup applied to the selected element is exact like every other lookup.
- **Canonical IR.** `fields[].path`, node `fieldPath`, `repeat.collectionPath`, `condition.fieldPath`, group keys, `totals[].fieldPath` and `fields[].modelPath` are canonical declared-case names. `modelPath` is validated exactly by `rpt-core::validate` (rpts-v2 §9.1 invariant 27). Exported `sample-data.json` and emitted templates use the canonical declared keys.
- **Diagnostics (D018).** A non-canonical binding in an existing IR is a typed binding error in Problems (`binding.pathUnknown`, `binding.scopeUnknown` or `binding.collectionUnknown`, as applicable) and resolves to missing at render; the engine does not silently repair it.

**Per-importer semantics (implemented).**
- **Crystal Reports (confirmed case-insensitive):** canonicalize table/column references to the declared model case at import, scope-aware: inside a repeat the loop alias stays the scope head (`command.name`), outside a repeat the model root is used (`Command.name`). The importer resolves each source reference against the declared schema; a source reference matching several declared names that differ only by case is **ambiguous** and stays unresolved (never guessed); an unknown reference keeps the existing import diagnostic/loss handling.
- **FRX / FastReport .NET (confirmed case-insensitive):** FastReport resolves data items, source aliases, columns and parameters case-insensitively (`Report.cachedDataItems` invariant-culture ignore-case; `Dictionary.FindByAlias`/`ColumnCollection.FindByAlias`); canonicalize source/column references to the declared source id and declared column case at import. A case-only ambiguous reference stays unresolved (never guessed); unknown references keep their existing handling.
- **MRT / Stimulsoft (language-dependent):** the report's `ScriptLanguage` decides the identifier case rule — `VB` / `VisualBasic` (also `Basic`) are case-insensitive and canonicalize references to the declared source/column case (exact-first, unique CI; ambiguity stays unresolved, never guessed); `CSharp` (default for new reports), `Platform` (legacy C# on .NET), `JavaScript`, `Blockly`, and missing/unknown values are case-sensitive and stay exact-only (a case mismatch is a usage-declared column, never silently mapped).
- **RDL / SSRS (confirmed case-sensitive):** field, dataset and tablix identifiers are case-sensitive (MS-RDL: `Field.Name` is a case-sensitive identifier; SSRS rejects wrong-case `Fields!` references). Preserve exact matching; never silently map case mismatches.
- **JRXML / JasperReports (confirmed case-sensitive):** Java expression/field names are case-sensitive; exact-only, no silent mapping.
- **BIRT (confirmed case-sensitive):** identifiers and data-set field names are case-sensitive (IBM BIRT documentation: `row["quantityOrdered"]` is an error when the column is `quantityOrdered`-different case); exact-only, no silent mapping.
- **REPX / DevExpress (confirmed case-sensitive for field identifiers):** the expression operator language is case-insensitive, but field/data-member identifiers are case-sensitive; exact-only for field/column/source references, no silent mapping.
- **General rule:** only an importer whose source semantics are case-insensitive canonicalizes; the canonicalization target is the declared model/schema case; ambiguity handling belongs to the importer (unresolved/structured error, never a guess); an importer never rewrites declared model names to lowercase or to the source case.

**Consequences.**
- **Old converted files require re-import.** Any `.rpts` produced before this fix whose bindings are non-canonical (lowercase or alias case, or any path that only resolved through the case-insensitive fallback) is no longer repaired by the engine: Problems reports a binding error and the runtime renders `value.missing`. Re-importing the legacy source with the canonicalizing importer produces canonical exact-case IR. There is no compatibility shim or engine fallback.
- **Cross-consumer parity:** runtime HTML/PDF, designer, expressions, formatter, exporters and foreign host engines share one exact rule; emitted templates behave the same in case-sensitive template engines.
- **Importers carry the complexity:** the implemented per-importer rule is Crystal and FastReport (FRX) case-insensitive canonicalized; Stimulsoft (MRT) canonicalized only for VB/Basic `ScriptLanguage`; RDL/SSRS, JRXML, BIRT and DevExpress/REPX exact; ambiguity is an import-time unresolved/error, not an evaluation guess.
- **Tests:** importer tests cover canonicalization from mixed/lowercase Crystal, FRX and VB/Basic MRT sources and ambiguous references; RDL/JRXML/BIRT/REPX and C#/Platform/JavaScript/Blockly/missing-MRT tests assert exact-only matching; engine tests assert exact-only behavior (a case-mismatched key resolves to no value, no fallback); existing W0 case-insensitive lookup tests are retired/rewritten; D022 root-array tests keep first-row behavior with exact key matching.
- **Docs:** `FORMAT.md` §Evaluation semantics (case-sensitive rule, D022 unchanged), `rpts-v2.md` §9.1/§12/invariant 27, `user/data-model.md`; implementation follows in code/test work.

**Alternatives rejected.**
- *Case-insensitive fallback in the engine (the W0 approach):* hides non-canonical IR, makes evaluation depend on per-consumer implementation, diverges from case-sensitive exporters/host engines, turns ambiguity into runtime guessing, and leaves the IR non-canonical.
- *Importer leaves source case as-is and engine exact:* breaks the confirmed Crystal legacy case (lowercase references against CamelCase models) and fails migration.
- *Importer lowercases/normalizes everything to one case:* would rewrite declared model/sample keys and lose the schema's declared case; canonicalizing to the declared case is the stable target.
- *Per-document or per-consumer case-insensitive flag:* creates two evaluation contracts and export/runtime drift; not worth the configuration surface.
