# Roadmap

## Phase 0 — Bootstrap (now)

- [x] Repo docs, layout, decisions, handoff
- [x] Empty private GitHub remote + first push (user-owned credentials)
- [x] Extension stub (`package.json`, commands shell, F5 tasks)
- [x] IR v0 JSON sketch (`docs/ir-schema.json` + blank fixture)

## Phase 1 — MVP

- [x] Designer canvas: Section + Field + Repeat (Puck at MVP; replaced by the D013 paginated WYSIWYG canvas)
- [x] Paged.js paginated preview (separate command)
- [x] Save / open IR project in workspace
- [x] Exporters: Handlebars, Razor (TS baseline)
- [x] Rust workspace + `rpt-core` IR types (serde, ≡ ir-schema.json)
- [x] `rpt-import-core` + `rpt-import-wasm`: `.rpt` → IR seed
- [x] `rpt-studio.importCrystal` command (wasm, lazy-loaded)
- [x] Real-report smoke path (`samples/crystal/`: `.rpt` files stay local-only via `.gitignore` — no unsanitized binary fixtures in the repo; CI skips when absent)

## Phase 2

- [x] Port exporters to Rust (`rpt-export-core` + wasm, parity vs TS, then remove TS)
- [x] Exporters: Liquid, Vue
- [x] Conditional block in UI
- [x] Format spec: `docs/FORMAT.md` (`.rpts` identity, versioning, evaluation semantics)
- [x] Importer: SSRS RDL (`rpt-import-core/src/rdl.rs` + wasm facade + `rpt-studio.importRdl`; neutral sample committed)
- [x] Client runtime: `rpt-runtime-core` + `rpt-runtime-wasm` (`.rpts` + data → HTML, conventions shared with exporters)
- [x] `@rpt-studio/runtime` package + `rpt-studio.bundleRuntime` command (deployable client bundle)

## Phase 3

- [x] Importer: JasperReports JRXML 6.x (`rpt-import-core/src/jrxml.rs` + wasm facade + `rpt-studio.importJrxml`; neutral sample committed)
- [x] Importer: Eclipse BIRT (`.rptdesign`) (`rpt-import-core/src/birt.rs` + wasm facade + `rpt-studio.importBirt`; neutral sample committed)
- [x] Experimental importers: FastReport FRX (`rpt-import-core/src/frx.rs`, `rpt-studio.importFrx`) + Stimulsoft MRT XML and JSON forms (`rpt-import-core/src/mrt.rs`, `rpt-studio.importMrt`) + DevExpress REPX (`rpt-import-core/src/repx.rs`, `rpt-studio.importRepx`); all with committed neutral samples
- [x] Runtime v2: pure-WASM PDF writer (`renderToPdf`, byte-direct)
- [x] Rename workspace project files to `.rpts` (format identity; legacy `report.rptstudio.json` stays readable)
- [x] Batch workflows: `batchImport` / `batchExport` / `batchConvert` commands (per-project folders under `batchDir`, aggregated batch reports, progress + cancellation; `extension/src/batch.ts`)
- [x] D014 function coverage: loss ledger + closed catalog (WP0–WP14) — 65/65 in-scope rows closed on the pinned corpus (CE6), gate in `crates/rpt-import-core/tests/fidelity.rs`, per-row review in [LOSS-MAP.md](LOSS-MAP.md) §21
- [ ] VS Marketplace publish when stable

## Phase 4 — User-friendliness parity (D017)

- [x] WP24–WP31: user-friendly as the MCP surface is AI-friendly — parity gate,
      direct-manipulation authoring, trust, clarity, craft. Operational plan:
      `UX-ROADMAP.md` (internal). WP31 (wave 4 “Craft”) closed the program:
      the parity matrix is green, the axe WCAG A/AA gate passes on all webview
      apps, and English + Italian ship for the manifest, notifications and
      webview chrome.

## Phase 5 — Authoring & delivery parity (D020)

Program: `docs/production/D020-AUTHORING-DELIVERY.md` (internal) ·
decision: [DECISIONS.md](DECISIONS.md) D020. Product patterns re-derived from
`tofilagman/report-designer` (asset picker, starter wizard, project config,
offline bundle, build-all, render log, round-trip, PDF outline) — never its
server/Chrome/BSON architecture.

- [x] WP32 — D020 decision and program skeleton (docs only)
- [ ] WP33 — image asset pipeline (picker, `assets/`, dedupe, Problems)
- [ ] WP34 — project config core (`rpt-studio.toml`, nearest-wins, line/column)
- [ ] WP35 — model-driven starter wizard (Blank / sample / model / template)
- [ ] WP36 — config surfaces, CodeLens, native diagnostics
- [x] WP37 — offline runtime bundle + `verifyRuntimeBundle`
- [x] WP38 — build all reportsets (preflight, static site, partial failure)
- [x] WP39 — preview render log (stages, timings, diagnostics)
- [x] WP40 — unknown-property round-trip (preserve or block, never silent)
- [x] WP41 — PDF outline and metadata
- [x] WP42 — integration gate and polish
