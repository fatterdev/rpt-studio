# Import a legacy report

The importers lower a legacy report into the neutral project IR. The result is a
new reportset you can edit on the page, export and render — not a screenshot of
the source.

## Supported formats

| Command | Source | Status |
|---|---|---|
| **Import Crystal Report** | Crystal Reports `.rpt` | Implemented (binary decode via `rpt-rs`; no official SAP schema) |
| **Import SSRS Report** | SSRS `.rdl` | Implemented (best-documented format) |
| **Import JasperReports Report** | JasperReports `.jrxml` | Implemented for the ≤6.x shape; 7+ has no public XSD |
| **Import BIRT Report Design** | Eclipse BIRT `.rptdesign` | Implemented |
| **Import FastReport Report** | FastReport .NET `.frx` | Experimental |
| **Import Stimulsoft Report** | Stimulsoft `.mrt` (XML and JSON) | Experimental |
| **Import DevExpress Report** | DevExpress `.repx` | Experimental (version-fragile) |

“Experimental” means the importer covers its catalogued subset with tests, but
the vendor format has no complete public specification. Every unsupported
construct is a structured diagnostic; it is never a silent placeholder.

Identifier case is handled at import (D023): **Crystal Reports** and
**FastReport (`.frx`)** are case-insensitive and canonicalize references to the
declared case; **Stimulsoft (`.mrt`)** canonicalizes only when `ScriptLanguage`
is VB/Basic and is exact for C#/Platform/JavaScript/Blockly/missing; **SSRS/RDL**,
**JasperReports/JRXML**, **BIRT** and **DevExpress/REPX** are exact and never
silently map case mismatches. The engine itself is case-sensitive; re-import
files converted before this rule.

## Coverage or error

This is the contract (D018):

- A construct is either **lowered into the IR** and executed by the designer,
  the exporters and the runtime, or it is **`OutOfScope`** for one of the four
  external boundaries:
  - `hostData` — SQL, connections, host parameters the runtime must not execute.
  - `fontLicense` — fonts that cannot be embedded or redistributed.
  - `foreignRuntime` — a JVM, the CLR, `Packages.*`.
  - `nativeLibrary` — a UFL or DLL.
- `Open` is not a state. If an importer sees a construct it cannot lower, the
  import **fails loudly** with a typed error and writes nothing. A partially
  written project is never produced.
- A decode decision that does not fail the import is a typed warning (for
  example a documented page-size default), not a coverage gap.

The full closed catalog is [docs/LOSS-MAP.md](../LOSS-MAP.md). The user-facing
summary is [Known limitations](../KNOWN-LIMITATIONS.md).

## Import a file

1. Open a folder in the workbench.
2. Run the import command for the source format and pick the file.
3. The importer writes `<stem>/<stem>.rpts` and `import-report.json` beside it,
   marks the reportset current and opens it in the designer.
4. If the import produced loss notes, the notification offers **Open import
   report** and **Show Losses**. The **Losses** view lists every entry with its
   status, provenance and, when available, a guided fix.

The source file is not modified. Re-importing over the same stem asks before
overwriting. Recorded decisions from the previous file are replayed when their
occurrence returns; orphaned decisions stay in the ledger.

## Read the ledger

- **Losses view** — filters by status, catalog id and importer; jump to the
  block; resolve with a guided form or a JSON patch.
- `import-report.json` — the same loss array, machine-readable.
- `loss-ledger.md` — a deterministic Markdown projection written beside the
  report. It includes the schema, the counts and the per-row decisions.

`payload` fields hold source text for constructs that need a decision. They are
diagnostics, not report content. The diagnostics command never includes them.

## Batch import and convert

- **Batch Import Legacy Reports…** — pick files or a folder (recursive); each
  source becomes one project folder under the batch folder
  (`rpt-studio.batchDir`, default `imports/`).
- **Batch Convert Legacy Reports…** — import and export in one pass.
- **Batch Export Projects…** — export several reportsets to several exporters.

Every run is recorded incrementally in `<batchDir>/runs/<runId>/`: `run.json`
(status, counts, timestamps) and `entries.jsonl` (one entry per processed
file/exporter, with `sourcePath`, the `losses` breakdown and `elapsedMs`). An
interrupted run stays readable and the next command offers **Resume previous
run** (completed files and exporter entries are skipped; failed and skipped
ones are retried) or **Start new**. Duplicate source basenames get a
deterministic `-<hash8>` suffix instead of overwriting each other; unique stems
keep the historical `<batchDir>/<stem>/<stem>.rpts` layout. The summary counts
distinct files (not exporter rows) with a loss breakdown, and the **Batch runs**
sidebar view shows each run's summary, aggregated losses, failures and
entries. Cancelling stops the run and keeps the partial record. A compatibility
`batch-*-report.json` envelope is still written.

Batch imports run in a worker thread with a per-file timeout:
`rpt-studio.batchTimeoutMs` (default `30000` ms, minimum `1000`, overridable by
the `RPT_STUDIO_BATCH_TIMEOUT_MS` environment variable). A timed-out file fails
its own entry with a timeout message while the run continues with a fresh
worker; when the worker is unavailable the importer falls back in-process. In
large workspaces the Reportsets scan caps each pattern at `10000` results
(`RPT_STUDIO_SCAN_LIMIT` override) and loads reportset IR lazily. See
[docs/IMPORTS.md](../IMPORTS.md) for routing, overwrite, entry schema and the
per-importer case rules.

## When the source is not a report

Two corpus cases are legitimate failures, not bugs:

- **An HTML document with a `.rpt` extension** — the Crystal decoder rejects
  it (`import.invalid-source`). The import writes nothing.
- **A report with no printable body** — every section is empty or every
  subreport is suppressed (`import.no-body` / `import.empty-body`). There is
  nothing to render, so there is no report to write.

The other common errors:

| Error | Meaning | What to do |
|---|---|---|
| `import.invalid-source` | The bytes are not that format, or the root element is wrong | Check the file and the chosen import command |
| `import.no-body` | The required body element is absent | The source is not a printable report |
| `import.empty-body` | The body mapped no content | The source is empty by construction |
| `import.validation` | The lowered document fails the v2 validator | Report it with the diagnostics block |
| `import.unsupported-construct` | A recognized construct the importer cannot lower | Report it; the import wrote nothing |
| `import.external-library` | A referenced library cannot be resolved from one file | Import a self-contained source |

## Next

- Bind the imported fields: [Data model](data-model.md).
- Check what stayed out of scope: [Known limitations](../KNOWN-LIMITATIONS.md).
- Export the result: [Export](export.md).
