# Known limitations

rpt-studio is explicit about what it does not do. The import contract is
**coverage or error** (D018): every catalogued construct either executes end to
end — designer, exporters and runtime — or is `OutOfScope` for one of four
external boundaries. `Open` is not an accepted state; it is a defect with a
catalog id. An unsupported construct becomes a structured error, never a
placeholder, a comment or a silent omission.

The full closed catalog is [docs/LOSS-MAP.md](LOSS-MAP.md). This page is the
user-facing summary.

## The four external boundaries

No fifth reason exists. A row marked `OutOfScope` names exactly one of these:

| Boundary | What it means | Examples | What you get |
|---|---|---|---|
| `hostData` | Data the host owns and the runtime must not execute | SQL statements, connection strings, host parameters, OLAP cubes, map layers | The construct is reported; the report never opens a connection |
| `fontLicense` | Fonts that cannot be embedded or redistributed | Vendor fonts, non-base-14 PDF fonts | Base-14 PDF output; the print path uses the fonts your browser/OS has |
| `foreignRuntime` | Code that needs another runtime | JVM, CLR, `Packages.*`, custom report items that call a .NET assembly | The construct is reported; nothing is guessed |
| `nativeLibrary` | Native code shipped with the source | Crystal UFLs, DLLs | The construct is reported; the importer does not load native code |

These boundaries are deliberate: the runtime is pure WASM, offline, with no
SQL execution and no font embedding. See
[DECISIONS.md](DECISIONS.md) D010/D011/D014/D018 and
[LOSS-MAP.md §1](LOSS-MAP.md).

## Closed shapes

A **closed** construct is not “close enough”: it lives in the IR and the
designer, the exporters and the runtime all execute it. Examples: positioned
frames and the grid, rich-text paragraphs and inline fields, grow-to-fit,
rotation, drop shadow, rounded corners, `ToText`/`CStr` patterns, numeric
presentation flags, group periods, conditional styles, charts, barcodes,
crosstabs, gauges, sparklines, maps and tables.

A construct is **not** closed by:

- saving the source text in the file (`payload-in-file`);
- writing a free-form `styleHints` key no consumer reads;
- collapsing a formula to its first field;
- replacing the construct with an empty box or a comment;
- marking a ring-1/ring-2 function `OutOfScope`.

The gate is `crates/rpt-import-core/tests/fidelity.rs` (zero `Open` on the
pinned corpus, no baseline) plus `extension/scripts/test-doctrine.mjs` (zero
retired-doctrine vocabulary). The catalog currently has 68 rows: 3
`OutOfScope`, 65 in scope, **65 closed, zero `Open`**.

## Non-report corpus cases

The real-corpus intake found 115 of 119 files importable. The four failures are
legitimate and documented, not bugs to “fix”:

| Case | What happens | Why |
|---|---|---|
| An HTML document named `.rpt` | The Crystal decoder rejects it with `import.invalid-source`; nothing is written | It is not a Crystal report, despite the extension |
| A report with no printable body | `import.no-body` / `import.empty-body`; nothing is written | Every section is empty or every subreport is suppressed; there is no report to render |

These are the only non-report shapes in the pinned corpus. A new shape gets a
neutral fixture and a typed diagnostic; it is never silently accepted.

## Other limitations

- **PDF (v2)** — base-14 fonts only (Times/Helvetica/Courier, not embedded), no
  kerning or OpenType shaping, `justify` renders left-aligned, non-WinAnsi
  characters become `?` with a `pdf.glyphs` warning. The print/Paged.js path is
  the fidelity path for complex typography. See [RUNTIME.md](RUNTIME.md).
- **Build-all host surface** — the scan, preflight, dirty-editor selection
  (custom designer tabs included), site writer and index are tested; the dirty
  prompt is a QuickPick that lists the files and saves the listed editors, and
  cancellation/progress are VS Code-host chrome. The automated UI smoke covers
  clean Build All, Bundle/Verify, a dirty text editor, a custom-editor Props
  edit (canonical and legacy promotion), preview Logs → Go to block and
  cancel/progress. The broader F5 canvas/RDL smoke remains manual.
- **Preview validation cost** — the preview validates the live document on every
  debounced render (the status must never call an invalid render valid); the
  render log reports the measured `validate` time.
- **Runtime bundle assets** — the bundle carries the reportset's external images
  in `assets.json`; its size grows with those images. Embedded `data:` images
  stay in the template and need no entry.
- **Paged.js preview** — needs a Chromium-class print engine; other Electron
  forks may paginate differently. The preview is the reference for page breaks.
- **Experimental importers** — FastReport, Stimulsoft and DevExpress cover their
  catalogued subsets with tests, but their formats have no complete public
  specification. Every unsupported construct is reported.
- **Subreports** — Crystal inlined subreports become real nodes; the non-Crystal
  importers lower a subreport to a visible placeholder with a diagnostic.
- **Data sources are inert** — the extension and runtime never connect, query or
  resolve host variables. Importing a data model describes shape only.
- **Marketplace** — the extension ships as a `.vsix` only; no marketplace
  publish, no auto-update channel.
- **Web clients** — use `@rpt-studio/runtime`; the VSIX contains the same web
  runtime under `runtime/dist`. The generated `export/runtime/` bundle ships
  Paged.js locally (`paged.polyfill.js`) and its sample runs with no network
  access; `[bundle] pagedjs = "cdn"` is an explicit opt-out. The WASM engine is
  pure and makes no network calls.
- **No telemetry, no crash reporting, no network calls** — diagnostics are
  local and redacted.
- **Performance budgets** — the packaging size budgets are enforced
  (`npm run test:budget`); the time/memory baseline is recorded and gated by
  `npm run test:perf` (cold start, canvas first render, re-chunk p95, large
  reportset open/save, HTML/PDF render, peak RSS) with a 1.15x/1.10x ratchet on
  the recorded machine and a portable `--ci` mode on the runner. The absolute
  numbers are machine-specific; see [PERFORMANCE.md](PERFORMANCE.md).

## What to do when you hit one

1. Find the catalog id in the **Losses** view or `import-report.json`.
2. Check the boundary above: if it is `OutOfScope`, the report is behaving as
   designed; the construct stays out of the IR.
3. If it is `Open` (a defect) or an unexpected structured error, run
   **rpt-studio: Diagnostics** and open an issue with the redacted block. See
   [Troubleshooting](user/troubleshooting.md).
4. Never attach a proprietary report. A neutral reproduction with generic field
   names is enough.
