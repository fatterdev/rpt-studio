<p align="center">
  <img src="assets/banner.png" alt="rpt-studio — Unbind the bands. Open-source visual report designer for VS Code." width="100%">
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue.svg"></a>
  <img alt="Platform" src="https://img.shields.io/badge/platform-VS%20Code%20%7C%20Cursor-007ACC?logo=visualstudiocode&logoColor=white">
  <img alt="Core" src="https://img.shields.io/badge/core-Rust%20%2B%20WASM-dea584?logo=rust&logoColor=white">
  <img alt="PRs welcome" src="https://img.shields.io/badge/PRs-welcome-brightgreen.svg">
</p>

# rpt-studio

**Design reports without the bands.** rpt-studio is an open-source visual report designer for VS Code and Cursor: a paginated WYSIWYG canvas for print-grade layouts, an engine-neutral project IR, legacy report import, multi-target template export, and a client runtime that renders your documents as HTML or PDF — straight from the browser.

No `PageHeader`. No `Detail` section. No `GroupFooter` mental model. You design on real page sheets; the IR keeps it neutral; the plugins take it anywhere.

<p align="center">
  <img src="assets/screenshots/designer.png" alt="rpt-studio designer: paginated WYSIWYG canvas with rulers, grid and the selected block" width="82%">
</p>

<p align="center">
  <img src="assets/screenshots/preview.png" alt="rpt-studio print preview with page navigation, Print and Save PDF" width="82%">
</p>

## How it works

```text
 Crystal .rpt ────┐                     ┌─▶ Handlebars
 SSRS .rdl ───────┤                     ├─▶ Razor
 Jasper .jrxml ───┤      engine-        ├─▶ Liquid
 BIRT .rptdesign ─┼─▶  neutral IR ──────┼─▶ Vue
 FastReport .frx ─┤      (.rpts)        │
 Stimulsoft .mrt ─┤                     └─▶ @rpt-studio/runtime ─▶ HTML + PDF
 DevExpress .repx─┘
```

One project format ([`.rpts`](docs/FORMAT.md)). Many destinations.

## Feature matrix

| Import (legacy → IR) | Designer | Export (IR → templates) | Client runtime |
|---|---|---|---|
| Crystal Reports `.rpt` | Paginated WYSIWYG canvas | Handlebars | `.rpts` → HTML (print/Paged.js ready) |
| SSRS `.rdl` | Fields, repeats, conditionals | Razor | Deterministic PDF writer (base-14 fonts) |
| JasperReports `.jrxml` * | Rulers, grid, smart guides | Liquid | Deployable one-file client bundle |
| Eclipse BIRT `.rptdesign` * | Subreport inlining | Vue | `@rpt-studio/runtime` npm package |
| FastReport `.frx` * | Batch import / export / convert | | |
| Stimulsoft `.mrt` * | | | |
| DevExpress `.repx` * | | | |

\* experimental importers; every import writes its **loss ledger** — a catalogued construct either lowers into the IR (the designer, the exporters and the runtime execute it) or carries an `open`/`outOfScope` entry with its source payload. Carrying the source text is not coverage ([catalog](docs/LOSS-MAP.md), D014).

## Quick start

```bash
git clone https://github.com/fatterdev/rpt-studio.git
cd rpt-studio/extension
npm install
npm run build:wasm        # node-target wasm the extension host loads
npm run build:wasm:web    # web runtime + @rpt-studio/runtime bundle
npm run compile
```

The compiled wasm packages and the webview/runtime bundles are generated build
artifacts — they are not tracked in git, so a fresh clone builds them with the
steps above (details in the [implementation guide](docs/IMPLEMENTATION.md) §16).

1. Open the repo in VS Code / Cursor and launch the **Extension Development Host** (`F5`).
2. Command palette → **rpt-studio: New Reportset**, then **rpt-studio: Open Designer**.
3. Build your layout on the canvas: sections, fields, repeats, conditionals.
4. **rpt-studio: Preview (Paged.js)** for paginated print output.
5. **rpt-studio: Export As…** to generate Handlebars / Razor / Liquid / Vue templates — or **Bundle Runtime** to get a self-contained client HTML that renders the report itself.

Working from legacy reports? **rpt-studio: Import Crystal Report (.rpt)** (or `.rdl`, `.jrxml`, `.rptdesign`, `.frx`, `.mrt`, `.repx`) pulls them into IR — with a full loss ledger: browse it in the **Losses** sidebar (filter, jump, resolve with the row's capability) and read the deterministic `loss-ledger.md` beside the project. **Batch Import / Export / Convert** handle whole folders.

## Repo layout

```text
extension/                  VS Code extension: commands, designer host, sidebars
  webview/                  Paginated WYSIWYG canvas + Paged.js preview tab
  runtime/                  @rpt-studio/runtime npm glue (web-target WASM)
crates/                     Rust workspace (compiled to WASM)
  rpt-core/                 IR types
  rpt-import-core/ -wasm/   Legacy → IR importers
  rpt-export-core/ -wasm/   IR → template exporters
  rpt-runtime-core/ -wasm/  .rpts → HTML/PDF client engine
samples/                    Neutral fixtures — no proprietary reports
docs/                       Specs and product decisions
```

## Documentation

- [Implementation guide](docs/IMPLEMENTATION.md) - every feature and how it is built
- [Product & principles](docs/PRODUCT.md) - why no bands, what neutrality means
- [Architecture](docs/ARCHITECTURE.md) - IR, plugins, wasm facades
- [.rpts format spec](docs/FORMAT.md) - the project file, contract + conformance tests
- [Import catalog](docs/IMPORTS.md) / [Export catalog](docs/EXPORTS.md)
- [Runtime](docs/RUNTIME.md) - client rendering, PDF writer
- [MCP server](docs/MCP.md) - agent surface, tools and resources
- [Decisions log](docs/DECISIONS.md) / [Roadmap](docs/ROADMAP.md)

## What it is not

- **Not a banded report engine** — Crystal/Stimulsoft/FastReport-style *authoring* is explicitly rejected
- **Not coupled** to any ERP, XSD, or typed DataSet
- **Not a desktop app** — it lives in your editor; output lives on the web
- **Not fake fidelity** — imports document their losses instead of pretending

## Status

MVP working and end-to-end tested (import → designer → export → runtime). The UI ships in **English and Italian**, the webviews pass an axe WCAG A/AA gate, and the print preview includes Print and Save PDF. v0.x, pre-marketplace: expect churn in the IR schema until v1. See the [roadmap](docs/ROADMAP.md).

**Function coverage (D014):** on the pinned corpus, **49 of 65** in-scope catalog rows are closed end to end (75%) — the remainder are honest decode/inference diagnostics (12), constructs no capability claims yet (2) and two documented sample notes (unused variable definitions; empty chart shells). The gate is a Rust test (`crates/rpt-import-core/tests/fidelity.rs`); the ledger rides in the `.rpts` file and `loss-ledger.md` projects it deterministically — full accounting and the per-row review in the [loss catalog](docs/LOSS-MAP.md).

## License

Licensed under the Apache License, Version 2.0 — see [LICENSE](LICENSE) and [NOTICE](NOTICE). © 2026 fatterdev.

Redistributions of the project or of derivative works must retain the license text and the attribution notices contained in [`NOTICE`](NOTICE) (Apache-2.0 §4). The rpt-studio name and logo are not covered by that grant (§6).