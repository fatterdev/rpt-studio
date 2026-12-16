# Product

## One-liner

**rpt-studio** is a VS Code / Cursor extension to design print layouts visually and emit modern parametric templates — without Crystal-style banded authoring.

## Principles

1. **Anti-bands** — Sections, fields, and repeats; not PageHeader/Detail/GroupFooter as the work mode.
2. **IR first** — The editor speaks a neutral project IR; languages are exporters.
3. **Ready editor** — the paginated WYSIWYG canvas (D013) is shipped assembled in the Webview; Paged.js renders the paginated print preview (not a “build a pagebuilder” kit for end users).
4. **Multi-export** — Same project → Handlebars, Razor, Liquid, Vue, …
5. **Coverage or error** — Legacy → IR is complete or loud: every catalogued construct lowers and executes end to end, or is `OutOfScope` for one of the four external boundaries; an unsupported construct is a structured error, never a placeholder (D018, D014).
6. **ERP-agnostic** — No baked-in ERP schemas; consumers bring their field models.
7. **Templates in git** — Artefacts are text files next to application code.

## Personas

| Persona | Need |
|---------|------|
| Layout editor | Visual canvas, drag fields, preview structure |
| Developer | Diffable templates, exporters matching their stack |
| Integrator | Embeds the WASM runtime in their web app: template + data → PDF in the client |
| Migrator | Import `.rpt` / later `.rdl` as a starting point |

## Non-goals (MVP)

- Pixel-perfect Crystal clone
- Embedded PDF engine in the editor (client-side PDF is a separate runtime deliverable — see [RUNTIME.md](RUNTIME.md))
- Banded designer parity with Stimulsoft/FastReport
- Hosted SaaS multi-tenant product
