# rpt-studio user guide

rpt-studio is a visual report designer for VS Code and Cursor. You design on
real page sheets, keep the layout in one neutral project file (`.rpts`), import
legacy reports, export templates for your stack, and render HTML or PDF from the
client runtime.

This guide is the first-run path and the support surface. The specifications
stay in [`docs/`](../); the pages here are task-oriented.

## Start here

| Page | What it answers |
|---|---|
| [Install](install.md) | Requirements, installing the VSIX, upgrading, privacy |
| [Your first report](first-report.md) | Create a page, add blocks, bind fields, save, preview |
| [Import a legacy report](import.md) | Crystal, SSRS, Jasper, BIRT, FastReport, Stimulsoft, DevExpress |
| [Data model](data-model.md) | JSON Schema, XSD, CSV, samples, bindings and validation |
| [Export](export.md) | Handlebars, Razor, Liquid, Vue and the runtime bundle |
| [Print and PDF](print-pdf.md) | Paginated preview, browser print and the byte-direct PDF writer |
| [Troubleshooting](troubleshooting.md) | What to do when a command fails; the diagnostics command |
| [Log locations](logs.md) | Where the extension and the workbench write logs |
| [FAQ](faq.md) | Short answers about scope, data, telemetry and formats |
| [Project configuration](../PROJECT-CONFIG.md) | `rpt-studio.toml`: defaults, exporter, bundle/build folders, locale |
| [Sample gallery](samples.md) | The neutral fixtures in `samples/` and what each one exercises |

Supporting reference:

- [Known limitations](../KNOWN-LIMITATIONS.md) — the four external boundaries,
  `OutOfScope` shapes and the non-report corpus cases.
- [Migration notes](../MIGRATION.md) — v0/v1 → v2, D014/D015/D016 → D018.
- [Loss catalog](../LOSS-MAP.md) — every catalogued construct and its closure.
- [Format spec](../formats/rpts-v2.md) and [container spec](../formats/rptz.md).

## The one-minute version

1. Install the `.vsix` and reload the window.
2. Open a folder, then run **rpt-studio: New Reportset**.
3. Drag a Text block from the **Toolbox**, double-click it and type.
4. Add a Field block and bind it from **Data & bindings** (or import a data
   model first).
5. **Ctrl+S** saves. **Preview (Paged.js)** checks the page breaks.
6. **Export As…** writes a template project; **Save PDF** writes a PDF from the
   preview toolbar.

If something fails, run **rpt-studio: Diagnostics** and attach the redacted
block to your issue. See [Troubleshooting](troubleshooting.md).
