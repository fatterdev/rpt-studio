# Changelog

All notable changes to the rpt-studio VS Code extension are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the project adheres to [Semantic Versioning](https://semver.org/).

## [0.2.1] - 2026-12-17

Marketplace-ready packaging release: the extension README documents the VS Code
Marketplace and Open VSX install paths, uses absolute documentation links and
refreshed product screenshots. No runtime or format changes.

## [0.2.0] - 2026-12-16

D020 — authoring & delivery parity (WP32–WP49): the authoring and delivery host
surfaces over the existing cores, plus the reproducible UI smoke in CI. First
published release.

### Added

- Image asset pipeline: picker, content-addressed `assets/<name>-<hash8>.<ext>`,
  dedupe, replace/reveal/delete, `asset.missing`/`asset.encoding` diagnostics and
  the empty-Image in-place picker.
- Project configuration `rpt-studio.toml`: nearest-wins walk-up, typed sections,
  line/column Problems, CodeLens, and precedence over workspace settings.
- Model-driven starter wizard: Blank / From sample JSON / From data model / From
  starter template, built on the D019 model with no parallel inference.
- Offline runtime bundle (local Paged.js) with **Verify Runtime Bundle**
  (pages/PDF bytes/warnings/errors, sealed-template check).
- **Build All**: preflight on output collisions, `export/site/<id>/` per report,
  optional byte-direct PDFs, `export/site/index.html`, cancellable progress and a
  partial-failure summary.
- Preview **Logs** tab: stages, measured timings, runtime diagnostics,
  **Go to block**, **Copy diagnostics**, **Open output channel**.
- PDF outlines and metadata: deterministic `/Outlines` from sections,
  `/Author`/`/Subject`/`/Keywords` from `meta`, no timestamp.
- **New reportset** creates in the Explorer folder or the active reportset's
  project folder (a container points one level up), with the project config
  defaults resolved from that folder.

### Changed

- Saving a file that carries unknown v2 properties now asks for explicit
  confirmation (count + paths) before the canonical writer drops them.
- **Build All** now detects unsaved changes in the custom designer tabs (not
  only text documents), scopes the save prompt to the build root, shows the
  reportset count in the target picker and distinguishes a cancelled run in the
  summary. The unsaved-changes prompt is a QuickPick that lists the files and
  saves only the listed editors; it no longer blocks on the workbench save
  command. A custom designer is saved through its provider (forced canonical
  save), and a legacy workspace-root reportset promoted by the save is
  re-scanned and built as the canonical file.
- The runtime bundle now carries the reportset's external images in
  `assets.json`; the sample and **Verify Runtime Bundle** pass them to the
  engine, and Verify also renders the sealed `template.rptz` from its packed
  assets.
- Minimum VS Code/Cursor version is **1.140** (`engines.vscode` and
  `@types/vscode`).

### Fixed

- CodeLens document selectors are scoped to the `file` scheme, removing the
  VS Code “document selector without scheme” warning on activation.

## [0.1.0] - 2026-11-22

Production-readiness release candidate. The D018 coverage-or-error program and
the D019 neutral data model are complete; the real Crystal corpus is closed at
zero `Open` rows and the release gates (CI, packaging, security, performance,
save/load, observability) are in place. The extension is not yet published to a
marketplace.

### Added

- Real-corpus coverage closure: rich-text paragraphs and inline field/formula
  references, layout behavior tokens (`canGrow`, `textRotation`, drop shadow,
  corner radius), `ToText`/`CStr` format patterns and numeric presentation
  flags, weekday/bracketed-negative date tokens, group periods
  (day/week/month/quarter/year) and conditional styles. The 119-report Crystal
  corpus drops from 1,659 to **zero `Open`** rows; 115/119 reports import and
  validate (the four remaining files are two HTML documents and two reports
  with no printable body).
- Neutral data model (D019): JSON Schema/sample, XSD/XML, CSV/TSV and dataset
  descriptor ingestion, model explorer, drag-to-bind, deterministic sample
  generation, binding diagnostics and MCP `import_data_model`.
- Production gates: a GitHub Actions matrix on Ubuntu, Windows and macOS with
  cargo/npm/wasm caching; packaging size budgets; a security baseline (strict
  webview CSP, closed host-message schemas, `.rptz` guard matrix + bounded
  mutation harness, shared secret redaction, CycloneDX SBOM); recorded
  performance baselines with a ratchet; a save/load/revert/undo matrix, atomic
  saves, crash recovery and importer fuzzing; user/contributor docs, onboarding,
  empty states, English/Italian copy, keyboard journey and a diagnostics
  command; structured host logs, an opt-in local crash report and a
  reproducible release manifest.
- CI, release engineering and support docs: `docs/CI.md`, `docs/RELEASING.md`,
  `docs/PACKAGING.md`, `docs/PERFORMANCE.md`, `docs/SECURITY.md`,
  `docs/OBSERVABILITY.md`, `docs/SAVE-LOAD.md` and `docs/KNOWN-LIMITATIONS.md`.

### Changed

- The clippy gate is warning-free with **no item-level exceptions**: the 31
  temporary `#[allow(...)]` attributes were removed by grouping long
  signatures into private context structs and giving `open_enum!` a
  per-variant attribute slot so `#[default]` derives.
- The positioned PDF now paints every node's own background and borders
  (leaves included), not only containers, and executes the layout behavior
  tokens through the shared paginator.
- Extension, `@rpt-studio/runtime` and the Rust workspace versions move
  together to `0.1.0`.

## [0.0.1] - 2026-11-19

First release candidate. The `.rpts` v2 format and the neutral data model are
stable; the extension is not yet published to a marketplace.

### Added

- Paginated WYSIWYG designer (custom editor for `.rpts` and `.rptz`), with
  page sheets, rulers, snapping, smart guides, inline text editing and a
  Design ⇄ Data view.
- Legacy import: Crystal `.rpt`, SSRS `.rdl`, JasperReports `.jrxml`, BIRT
  `.rptdesign`, FastReport `.frx`, Stimulsoft `.mrt`, DevExpress `.repx` —
  coverage-or-error, with a typed loss ledger.
- Exports: Handlebars, Razor, Liquid and Vue under `export/<id>/`.
- Paged print preview with browser print and byte-direct PDF from the WASM
  runtime; `bundleRuntime` emits a deployable client runtime bundle.
- Reportset forms (folder, container, sealed `.rptz`), sample data, neutral
  data model (JSON Schema/sample, XSD/XML, CSV, dataset descriptor) and
  drag-to-bind.
- MCP stdio server (`dist/mcp-server.cjs`) with six tools and `reports://`
  resources, contributed through `rpt-studio.mcp`.
- English and Italian workbench/webview copy; axe accessibility gate.

### Changed

- Packaging is reproducible from a clean tree (`npm run package` builds the
  node/web WASM, host, webview and VSIX in order) and ships no development
  dependencies, source maps, lockfiles or duplicate WASM copies.
- Webview bundles are minified in release builds; one web runtime WASM copy
  (`runtime/dist/rpt-runtime.wasm`) serves the designer, preview, tests and
  the `bundleRuntime` command.
- Size budgets (`npm run test:budget`) fail the release when the VSIX, WASM
  bundles, webview bundles or host bundles regress beyond 5 %.

### Fixed

- Data-less image placements keep their empty box plus a `value.missing`
  warning (the PR5 closure) instead of being dropped.

[0.0.1]: https://github.com/fatterdev/rpt-studio/releases/tag/v0.0.1
[0.1.0]: https://github.com/fatterdev/rpt-studio/releases/tag/v0.1.0
