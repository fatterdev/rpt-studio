# Import sources (10) + format feasibility

Goal: source → IR (approx layout + fields + repeat). Not pixel fidelity; not full formula engines.

| # | Source | Format | Format docs | Feasibility → IR |
|---|--------|--------|-------------|------------------|
| 1 | Crystal Reports | `.rpt` binary | No public SAP spec; RE (e.g. rpt-rs) | Medium–high *with* RE lib — **implemented**: `rpt-import-core` (+ wasm facade) on top of rpt-rs, loss ledger reported |
| 2 | SSRS | `.rdl` | [MS-RDL](https://learn.microsoft.com/en-us/openspecs/sql_server_protocols/ms-rdl/) + XSD | **High** — **implemented**: `rpt-import-core/src/rdl.rs` (+ wasm facade), mapping rules in [FORMAT.md](FORMAT.md) |
| 3 | JasperReports | `.jrxml` | Strong for ≤6.x; 7+ no public XSD | High on 6.x; medium on 7 — **implemented (≤6.x shape)**: `rpt-import-core/src/jrxml.rs` (+ wasm facade), mapping rules in [FORMAT.md](FORMAT.md) |
| 4 | Eclipse BIRT | `.rptdesign` | `design.xsd` + ROM upstream | **High** — **implemented**: `rpt-import-core/src/birt.rs` (+ wasm facade), mapping rules in [FORMAT.md](FORMAT.md) |
| 5 | FastReport .NET | `.frx` | XML examples in docs | Medium–high — **implemented (experimental)**: `rpt-import-core/src/frx.rs` (+ wasm facade) |
| 6 | Stimulsoft | `.mrt` XML/JSON | Load/save docs; no public full schema | Medium — **implemented (experimental, both XML and JSON serializations)**: `rpt-import-core/src/mrt.rs` (+ wasm facade); JSON converts into the XML model, conversion reported |
| 7 | DevExpress | `.repx` | XML serialization docs | Medium (version-fragile) — **implemented (experimental)**: `rpt-import-core/src/repx.rs` (+ wasm facade), verified against the `XtraReportsLayoutSerializer` shape |
| 8 | LL / ActiveReports / … | vendor | Weak public specs | Low |
| 9 | Our HBS/Liquid/HTML | text | Engine specs | **High** (round-trip) |
| 10 | Carbone markers | HTML/OOXML | `{d.*}` docs | Medium HTML; harder DOCX |

## Coverage (D014, D018)

Function coverage is a closed program (WP0–WP14, `EXECUTIVE-PLAN.md`): every catalogued construct either lowers into the IR end to end (designer, exporters and runtime — HTML and, for the visual kinds, PDF) or is `OutOfScope` for one of the four external boundaries ([LOSS-MAP.md](LOSS-MAP.md); the WP13 negative-closure review is §21 there). `Open` is not an accepted state: it is a defect with an id. CE6 closed the program: the gate (`crates/rpt-import-core/tests/fidelity.rs`) requires **zero** `Open` rows on the pinned corpus - 68 catalog rows, 3 `OutOfScope` (host-owned data, font licensing, foreign runtimes, native libraries), 65 in-scope rows, **65 closed (100%)**, 0 non-closed. The gate is re-pinned per import — imports never drop or approximate silently; an unsupported construct is a structured error. Rows are never deleted to raise the percentage: the seven decode rows are Closed as capability rows.

## Decode diagnostics (D018, CE4)

A decode decision is **not** a coverage state. The import reports it through one of two typed channels, both defined in `rpt-import-core`:

```jsonc
// ImportDiagnostic — a deterministic decision that does not fail the import.
{ "code": "decode.page-default", "severity": "warning", "sourceRef": "Page", "message": "…" }

// ImportError — a malformed source or an unsupported construct: nothing is produced.
{ "code": "import.no-body", "sourceRef": "Report", "message": "…" }
```

`ImportDiagnostic`s ride `ImportedProject::diagnostics` (omitted from the JSON when empty); they never enter `ir.losses`. An `ImportError` aborts the import — the host writes no file, so a broken source never produces a partial project. Nested subreport imports adopt both channels under a `subreport 'X': ` `sourceRef` prefix and keep their original codes and ledger `catalogId`s (provenance).

### Warnings (the import proceeds)

| code | meaning |
|---|---|
| `decode.stage` | reader-stage note from the Crystal decode library (`sourceRef` = `decoder-note-N`) |
| `decode.page-default` | an optional page setup/size is absent; the importer applies its documented default (RDL A4, BIRT letter, JRXML A4, FRX A4, MRT A4, REPX letter) |
| `decode.unit-default` | the optional Stimulsoft `ReportUnit` is absent; hundredths of an inch is assumed |
| `decode.chart-empty` | a source chart placement carries no definition (no type/category/series or no chart model); it lowers to the explicit empty chart (`chart: { empty: true }`) and renders the bare axes with the `chart.empty` warning |
| `decode.date-default` | the source stores no date format (the Crystal field uses the host Windows locale default); the neutral value renders raw — no source information is lost |
| `decode.field-type` | the source does not carry the field's value type (unknown/Blob); the neutral model reads it as string |
| `decode.field-ambiguous` | a case-insensitive source reference matches several declared names differing only by case; the reference stays unbound (never guessed) |
| `style.duplicate` | a style is declared more than once; the first declaration wins |
| `style.external` | a style reference misses the local sheet and the source declares an external provider (jrxml `<template>`, BIRT `<theme>`) |

### Errors (the import fails)

| code | meaning |
|---|---|
| `import.invalid-source` | the bytes cannot be decoded/parsed, the root element is wrong, or the source is not a report of that format |
| `import.no-body` | the required body element is absent (`Body`, `body`, `ReportPage`, `Pages`, `Bands`) |
| `import.empty-body` | the body element exists but mapped no content |
| `import.validation` | the produced document fails `rpt_core::v2::validate`; the caller receives nothing to write |
| `import.external-library` | an external library reference (BIRT `<libraries>`) cannot be resolved from the single source buffer |
| `import.unsupported-construct` | a recognized construct the importer cannot lower (a variable definition, a gauge without a value) |
| `decode.value-unparseable` | a present size/margin/number value cannot be parsed |
| `decode.value-unsupported` | a present value is outside a closed set (report unit, paper size, page type, pivot area, group union) |
| `decode.construct-unknown` | an unknown report item / control / band / component type |
| `decode.depth-exceeded` | the XML source nests deeper than the importer's parser-stack cap (128); the import fails before the recursive parser runs, never with a stack overflow |
| `decode.construct-incomplete` | a required sub-element or expression is missing or empty (text field without expression, tablix without body, gauge without a pointer, empty formula body) |
| `decode.reference-unknown` | a source reference names an undeclared variable or field |
| `style.parent-unknown` | a style declares a parent that does not exist |
| `style.cycle` | a style parent chain is cyclic |
| `style.reference-unknown` | an element names a style the report does not declare (and no external provider exists) |

## Producer contract (WP18)

The seven importers emit `schemaVersion "2"` **directly** (`rpt_core::v2::ProjectIr`): `data`/`repeat`/`condition`/`hideWhen`/`totalId` are inline on the node, `image.source` is a self-contained `data:` URI when the source carries bytes, and a source that declares a query/command keeps it **inert** in `dataSources[]` (rpts-v2 §9). No v1 registry (`bindings`, `repeats`, `conditions`, `visibilities`, `assets`, `assetId`) is produced or serialized; the v0/v1 model remains only as the reader/migration destination for legacy files. `import-report.json` is the same loss ledger, now carried in the v2 `ir.losses`.

## Priority

1. MVP: Crystal `.rpt` + optional HBS/HTML re-import  
2. v0.x: **RDL** — done (`rpt-studio.importRdl`, wasm facade, committed neutral sample)  
3. v1: **JRXML 6.x** — done (`rpt-studio.importJrxml`, wasm facade, committed neutral sample); **BIRT** — done (`rpt-studio.importBirt`, same shape)  
4. Experimental: **FRX, MRT (XML + JSON), REPX** — done (`rpt-studio.importFrx` / `rpt-studio.importMrt` / `rpt-studio.importRepx`, committed neutral samples)  

## Identifier case semantics (D023)

The engine is exact/case-sensitive; only import handles case-insensitivity, and the rule is per importer:

| Importer | Source identifier case rule | Import behavior |
|---|---|---|
| Crystal Reports (`.rpt`) | case-insensitive (confirmed) | canonicalizes table/column references to the declared model case, scope-aware (loop alias inside a repeat, model root outside); case-only ambiguity stays unresolved, never guessed |
| FastReport .NET (`.frx`) | case-insensitive (confirmed: data items/aliases/parameters resolve ignoring case) | canonicalizes source/column references to the declared source id + declared column case; case-only ambiguity stays unresolved |
| Stimulsoft (`.mrt`) | depends on `ScriptLanguage` (`<ScriptLanguage>`, JSON `ScriptLanguage`): `VB`/`VisualBasic`/`Basic` are case-insensitive; `CSharp`, `Platform`, `JavaScript`, `Blockly` and missing/unknown are case-sensitive | canonicalizes only for VB/Basic (exact-first, unique CI; ambiguity unresolved); exact-only for C#/Platform/JavaScript/Blockly/missing (a case mismatch is a usage-declared column, never silently mapped) |
| SSRS (`.rdl`) | case-sensitive (confirmed via MS-RDL: `Field.Name`/dataset identifiers are case-sensitive) | exact-only; no silent mapping |
| JasperReports (`.jrxml`) | case-sensitive (Java expressions/field names) | exact-only; no silent mapping |
| BIRT (`.rptdesign`) | case-sensitive (IBM BIRT docs: identifiers and data-set field names are case-sensitive) | exact-only; no silent mapping |
| DevExpress (`.repx`) | field/data-member identifiers are case-sensitive (the operator language is case-insensitive) | exact-only for field/column/source references; no silent mapping |

The emitted IR is canonical exact-case. Existing pre-fix converted files with non-canonical bindings require re-import; the engine has no case-insensitive fallback ([D023](DECISIONS.md)).

## Batch workflows

Three extension commands orchestrate multiple files; all batching lives in the extension host (`extension/src/batch.ts` + `extension/src/batchRun.ts`) and reuses the same stateless wasm boundary — no Rust changes, no CLI ([D009](DECISIONS.md)).

| Command | Input | Output |
|---------|-------|--------|
| `rpt-studio.batchImport` | files or a folder of legacy reports (all supported extensions) | one project per source: `<batchDir>/<stem>/<stem>.rpts` + `import-report.json` + `loss-ledger.md` |
| `rpt-studio.batchExport` | multi-select projects (workspace root + `<batchDir>/*/`) × multi-select exporters | `<projectDir>/export/<exporterId>/` per project × exporter |
| `rpt-studio.batchConvert` | files or a folder of legacy reports × multi-select exporters | project IR + templates in one pass (`<batchDir>/<stem>/<stem>.rpts` + `export/<exporterId>/`) |

Conventions:

- **Source picker**: **Batch Import** and **Batch Convert** offer *Select files…* (multi-select dialog) or *Select folder…* (recursively collects every supported report extension in deterministic sorted order, skipping `node_modules`, `.git` and hidden folders). Picked URIs are de-duplicated before the run.
- **Routing**: files are routed to an importer by extension (`.rpt`→crystal, `.rdl`, `.jrxml`, `.rptdesign`, `.frx`, `.mrt`, `.repx`); unknown extensions fall back to probing every importer in order. Unrecognized files fail that entry, not the batch.
- **Collision-safe output stems**: a basename stem that occurs once keeps the historical layout `<batchDir>/<stem>/<stem>.rpts` (`report` is reserved and becomes `report-import`). Duplicate basenames (compared case-insensitively, as on Windows/macOS) get a deterministic `-<hash8>` suffix (first 8 hex chars of sha256 of the normalized source path) so two `report.rdl`/`report.jrxml` sources never overwrite each other or prompt mid-run; a rare hash collision gets another hash attempt. Unique stems always keep the historical folder name.
- **Overwrite policy**: when a target already exists, one modal prompt decides for the whole run (Overwrite all / Skip all / Ask each); cancelling the prompt aborts the run. Skipped entries are recorded, not silently dropped.
- **Persistent run directory**: every run lives in `<batchDir>/runs/<runId>/`:
  - `run.json` — `schemaVersion: 1`, `id`, `kind` (`import | export | convert`), `status` (`running | completed | cancelled | failed`), `startedAt`, `finishedAt?`, `cancelled?`, `planned?`, `counts: { files, succeeded, skipped, failed, entries, losses }` (updated at start, after every entry and at the end);
  - `entries.jsonl` — one JSON line appended per processed file/exporter so an interrupted run stays readable (a crash-truncated last line is ignored on read). Entry schema: `{ source, sourcePath?, kind, importer?, exporter?, ok, skipped?, target?, error?, lossCount?, losses?: [{ catalogId, status, count }], elapsedMs? }`. `sourcePath` is the workspace-relative stable key used for resume and distinct-file aggregation, `losses` is the per-source `catalogId`+`status` breakdown, and `elapsedMs` is the wall time of the unit.
- **Resume**: when the latest run of the same kind is not `completed` and has completed work, the command offers *Resume previous run* or *Start new*. Resume skips completed sources (no failed entry and at least one successful entry) and completed `(kind, source, exporter)` entries — useful for a partially failed convert/export — while skipped and failed entries are retried. Resume is explicit opt-in; a fresh run never skips.
- **Summary**: the final notification and the **Batch runs** view count **distinct files** (`files`, `succeeded`, `skipped`, `failed` — a convert source exported to N targets is one file), keep the raw exporter row count in `entries`, aggregate losses once per source into a `lossCatalog` breakdown by `catalogId` + `status`, and list failed entries/errors. `run.json` counts are recomputed from the entries.
- **Batch runs sidebar view**: **Batch runs** (`rptStudio.batchRuns`) lists runs newest first with kind, status, counts and a failed-count badge. Expanding a run shows its summary, the aggregated **Losses** breakdown, **Failures** and every **Entries** row; *Open Batch Run* opens `run.json` (or `entries.jsonl`), *Open Batch Entry* opens the entry target file when it exists, otherwise the run JSON. The view refreshes on run-file changes and via **rpt-studio: Refresh Batch Runs**.
- **Progress + cancellation**: runs execute under a cancellable progress notification (per-file progress with name/index/total and running succeeded/failed counts); cancellation stops the loop, terminates the active import worker, marks the run `cancelled`, keeps the partial `run.json`/`entries.jsonl`, and still writes the legacy report.
- **Worker isolation + per-file timeout**: batch import/convert run probe/import for the vendored-wasm importers in a dedicated `node:worker_threads` worker (same vendored `rpt-import` wasm), so synchronous wasm no longer blocks progress or Cancel. Each file job has a per-file timeout: `rpt-studio.batchTimeoutMs` (default `30000` ms, minimum `1000`) with `RPT_STUDIO_BATCH_TIMEOUT_MS` environment override (positive integer; invalid values fall back to the setting/default). On timeout the worker is terminated and that file's entry fails with `import timed out after N ms (rpt-studio.batchTimeoutMs)`; the run continues with a fresh worker. The worker is reused across files and disposed at finish. When the worker is unavailable (`worker_threads` missing, vendored wasm path missing, `RPT_STUDIO_BATCH_WORKER=0|false|off|disabled`, init error, or a non-worker importer/test double), the executor falls back to the in-process importer (single-item imports stay in-process).
- **Large workspaces**: workspace reportset discovery caps each pattern (`.rpts`, `.rptz`, `.rptstudio.json`) at `10000` results, overridable with `RPT_STUDIO_SCAN_LIMIT` (positive integer; invalid falls back to `10000`); reaching the cap shows one explicit warning naming the limit and env var. Reportsets tree entries load their IR lazily on first access, so the scan itself does not parse every reportset.
- **Legacy report projection**: each run also writes the deterministic `batch-import-report.json` / `batch-convert-report.json` under `<batchDir>/`, `batch-export-report.json` at the workspace root — `{ startedAt, finishedAt, cancelled?, entries[] }` using the same entry schema (compatibility projection; the run directory is the primary record).
- **Project creation**: batch convert creating a project with shared model/sample is W5.5 host wiring (`scaffoldProject` core landed; current W3 batch run layout does not create a project yet; [D021](DECISIONS.md)).
- The workspace-root `report.rpts` stays the designer's active project; batch projects are independent folders (opening one in the designer is a separate follow-up).
