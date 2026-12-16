# Print and PDF

There are two output paths from the same report:

1. **Preview → Print** — the browser/Electron print pipeline with Paged.js
   pagination. Highest typographic fidelity.
2. **Preview → Save PDF** — a byte-direct, deterministic PDF written by the
   WASM runtime (`renderToPdf`), no print dialog.

## Open the preview

Run **rpt-studio: Preview (Paged.js)** (editor title eye button, Reportsets
title bar, or command palette). The preview tab renders real page sheets with
the sample data and follows the designer live. The toolbar has page navigation,
**Logs**, **Print** and **Save PDF**.

**Logs** opens the render log: the pipeline stages (`load`, `validate`,
`resolve`, `render`, `paginate`, `pdf`), their measured milliseconds, and every
runtime diagnostic with its code and block. **Go to block** selects the block
in the designer, **Copy diagnostics** copies the redacted lines and **Open
output channel** shows the host log.

## Print

**Print** opens the workbench/browser print dialog. Choose the printer or
“Save as PDF” in the dialog. This path uses the same page setup (`@page` size,
margins, headers/footers) as the designer and is the reference for complex
typography.

## Save PDF

**Save PDF** writes a PDF through the runtime engine. The writer is
deterministic and byte-direct: the same report and data produce the same bytes
within a pinned toolchain.

Known limits of the byte-direct writer (v2):

- PDF base-14 fonts only (Times/Helvetica/Courier, not embedded).
- No kerning or OpenType shaping; `justify` renders left-aligned.
- Non-WinAnsi characters become `?` with a `pdf.glyphs` warning.
- Images and other visual kinds follow the runtime's documented PDF coverage;
  an unsupported construct stops the PDF and reports a structured error instead
  of writing a partial file.

When exact typography matters, use **Print** (the Paged.js path) or render the
HTML in a browser. See [docs/RUNTIME.md](../RUNTIME.md) for the full PDF
contract.

## Page numbers and running headers

- `{page}` and `{pages}` tokens resolve against the paginator.
- Running headers and footers are `pageSetup.runningHeader` /
  `runningFooter`; the designer, exporters and runtime execute the same
  templates.
- `showPageNumbers` is the simple form; explicit templates win when both are
  present.

## The runtime bundle

`export/runtime/index.html` renders the report in a browser and offers **Print /
PDF** and **Download PDF**. It is the same engine as the preview, without the
editor. Serve the folder over HTTP; see [Export](export.md#runtime-bundle).

## Troubleshooting

| Symptom | Action |
|---|---|
| Page breaks differ from the designer | Check the page setup and the preview; Paged.js needs a Chromium-class print engine |
| PDF has `?` for some characters | The byte-direct writer is WinAnsi-only; use Print or the HTML path |
| PDF did not save | Read the error code in the notification; unsupported constructs stop the render |
| Print dialog is empty | Wait for the preview pages to finish chunking, then retry |
| The preview is stale | It follows the designer; save the report and reopen the preview |

See [Known limitations](../KNOWN-LIMITATIONS.md) and
[Troubleshooting](troubleshooting.md).
