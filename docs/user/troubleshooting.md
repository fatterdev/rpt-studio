# Troubleshooting

Start with the action on the notification: every rpt-studio error offers one
(open the folder, open the designer, import a report or data model, show the
loss panel, show Problems, or run diagnostics). If you need to report a problem,
run the diagnostics command first.

## Run diagnostics

**rpt-studio: Diagnostics** (command palette, or the pulse icon in the Actions
and Problems view titles) collects:

- extension and VS Code versions, OS and toolchain (Node, Electron, Chromium,
  V8, supported format versions);
- the active reportset path and form (never its contents), `schemaVersion` and
  layout;
- the loss summary (total, open, `OutOfScope`, counts by catalog id);
- the last import report (`import-report.json`) — catalog ids, statuses,
  sources and notes, never payloads;
- the validation/binding findings (the Problems view);
- the structured host log and the log locations.

It writes the same data as a reviewable folder under the extension storage
(`diagnostics/rpt-studio-diagnostics-<stamp>/`, with a README, the Markdown
summary, versions, loss summary, binding diagnostics, `host.log` and a manifest
with hashes). The notification offers **Open bundle folder**; review every file
before attaching the folder to an issue.

It **redacts secrets** (`Password=`, `Pwd=`, `User ID=`, connection-string
values, bearer tokens, `scheme://user:password@host`, PEM private keys) and
never includes report bytes, sample data or images. It copies the result to the
clipboard and opens it as an untitled Markdown document.
It makes no network call.

Paste the block into a bug report. The issue template asks for it.

## Crash reporting

Crash reporting is **off by default** (`rpt-studio.crashReporting`). If you
enable it, an uncaught error writes one local file under the extension storage
(`crashes/`). It contains the error message and stack (known paths replaced by
`<path>`), the versions and the last log lines; it does not contain the report,
sample data or secrets. Nothing is sent automatically — attach the file to an
issue only after reviewing it.

## First checks

| Symptom | Action |
|---|---|
| “Open a folder first” | **Open Folder…** in the notification, or File → Open Folder |
| “No reportset found” | **Open Designer** (creates a reportset when none exists) or **Import a report…** |
| The Reportsets view is empty | **New reportset**, or open a folder that contains one |
| The designer will not open | Run **Diagnostics**; check the Problems view and the rpt-studio output channel |
| The canvas keeps the last good pages | Pagination failed; the warning names the error. Open the output channel for details |
| A save is refused | Validation errors block the save; open **Problems**, fix the block, save again |

## Import problems

| Message | Action |
|---|---|
| “Import failed — not a …” | Check the file type and the chosen import command |
| “Import failed — import.invalid-source” | The file is not that format, or it is an HTML document with a `.rpt` extension |
| “Import failed — import.no-body” / `import.empty-body` | The source has no printable body; nothing was written |
| “Imported … with N loss note(s)” | **Open import report** or **Show Losses**; resolve or accept each entry |
| A construct is missing | Find its catalog id in **Losses**; it is either closed or `OutOfScope` for one of the four boundaries |

The four boundaries and the non-report cases are explained in
[Known limitations](../KNOWN-LIMITATIONS.md).

## Data model and bindings

| Message | Action |
|---|---|
| “This reportset has no data model yet” | **Import Data Model…** |
| “Unsupported data model file” | Use JSON Schema, JSON, XSD, XML, CSV or TSV |
| “A data source with this id already exists” | Pick the existing source or choose another id |
| “The field is not in the selected block's scope” | Select a Repeat over its collection first |
| “Validation problems” | Open **Problems**; fix the path or the model |
| The sample data is invalid JSON | The editor opens it for repair; the data view keeps the last good data |

## Export and PDF

| Message | Action |
|---|---|
| “Export failed” | Open **Problems**; a construct could not be emitted (coverage or error) |
| “Runtime package is not built” | Development build: run `npm run build:runtime` |
| “Cannot save the PDF — …” | Read the structured error; unsupported constructs stop the PDF |
| PDF glyphs are `?` | The byte-direct writer is WinAnsi-only; use Print or the HTML path |
| The runtime bundle does not load | Serve it over HTTP; wasm modules are blocked on `file://` |

## Reportset forms and ambiguity

A reportset has one id and up to three forms: a single file (`orders.rpts`), a
folder (`orders.rpts/orders.rpts` plus companions) or a packed file
(`orders.rptz`). Two forms of the same id in one folder are an **ambiguity**:
the error offers **Resolve…**, which keeps one form and deletes the other.

- A packed reportset stores its sample data and model inside the `.rptz`.
  **Unpack .rptz to .rpts** to edit them as files.
- A legacy `report.rpts` / `report.rptstudio.json` is read-tolerated and never
  written. Saving promotes it to the current form.

## Logs

See [Log locations](logs.md). The extension writes structured lines and canvas
and pagination failures to the **rpt-studio** output channel; the workbench
keeps the extension host log and the per-extension log folder. The
`rpt-studio.logLevel` setting controls the level (`off`, `error`, `warn`,
`info`, `debug`).

## Before you open an issue

1. Run **rpt-studio: Diagnostics** and copy the block.
2. Note the exact command, the source format (if importing) and the reportset
   form.
3. If possible, attach a **neutral** reproduction (generic field names, no
   customer data, no proprietary report).
4. Do not attach secrets, connection strings or customer data.

Use the issue template in the repository. See
[Known limitations](../KNOWN-LIMITATIONS.md) and
[Migration notes](../MIGRATION.md) first.
