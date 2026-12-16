# FAQ

## Is this a banded report designer?

No. There is no `PageHeader`, `Detail` or `GroupFooter` authoring model. You
design on page sheets; the IR stores sections, fields, repeats, conditionals,
groups and visual kinds. A section can carry a page-header/footer role, but it is
metadata on a section, not the mental model.

## Does it connect to my database?

No. Data sources are declarative and inert: a query or command text is kept as
documentation, never executed. The runtime renders the report against the data
you pass to it. Host-owned data (SQL, connections, host parameters) is one of the
four `OutOfScope` boundaries.

## Does it send telemetry or make network calls?

No telemetry, no crash reporting, no account, no network call from the extension
or the runtime. The runtime bundle ships Paged.js locally, so its sample runs
offline; the WASM engine itself is pure. See
[Install § Privacy](install.md#privacy).

## Which formats can I import?

Crystal `.rpt`, SSRS `.rdl`, JasperReports `.jrxml` (≤6.x), BIRT `.rptdesign`,
FastReport `.frx`, Stimulsoft `.mrt` and DevExpress `.repx`. See
[Import](import.md). The importers are coverage-or-error: a construct is either
lowered and executed, or it is a structured diagnostic.

## Why does the Losses view exist?

It is the import audit. It records which source construct was seen, where, and
what decision was made. A closed construct is real report content. An
`OutOfScope` construct is one of the four external boundaries. `Open` is a
defect with a catalog id, not an accepted state. See
[Known limitations](../KNOWN-LIMITATIONS.md).

## Can I edit the `.rpts` file by hand?

Yes. It is a JSON document with a published schema
([docs/formats/ir-schema-v2.json](../formats/ir-schema-v2.json)) and a semantic
spec ([docs/formats/rpts-v2.md](../formats/rpts-v2.md)). The designer writes
stable key order and validates on save; an invalid document is refused loudly.
For a packed `.rptz`, use the MCP server or unpack it first.

## Which exporters are supported?

Handlebars, Razor, Liquid and Vue, plus the deployable client runtime. See
[Export](export.md) and [docs/EXPORTS.md](../EXPORTS.md).

## What about PDF?

The preview has two paths: **Print** (browser/Paged.js, highest fidelity) and
**Save PDF** (deterministic byte-direct writer, base-14 fonts, WinAnsi text).
The runtime can also render PDF in web clients. See
[Print and PDF](print-pdf.md).

## Does it work in Cursor?

Yes. The extension targets VS Code 1.90+ and Cursor; the workbench surface is
the same. A Chromium-class print engine is needed for the Paged.js preview.

## Is there a marketplace listing?

Not yet. The extension ships as a `.vsix`; there is no marketplace publish, no
auto-update channel and no version bump in this release. See the
[roadmap](../ROADMAP.md).

## What does "coverage or error" mean?

Every catalogued construct either executes end to end (designer, exporters,
runtime) or is `OutOfScope` for one of the four external boundaries. An
unsupported construct is a structured error, never a placeholder or a silent
omission. The gate is a Rust test over the pinned corpus plus a doctrine test;
see [docs/LOSS-MAP.md](../LOSS-MAP.md).

## Where are the logs?

[Log locations](logs.md).

## How do I report a bug?

Run **rpt-studio: Diagnostics**, copy the redacted block, and open a bug report
with the template. See [Troubleshooting](troubleshooting.md).
