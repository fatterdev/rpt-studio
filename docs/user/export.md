# Export

The exporters turn the project IR into template sources for the stack you
already run, or into a deployable client runtime.

## Targets

| Exporter | Output | Notes |
|---|---|---|
| Handlebars | `report.hbs`, `sample-data.json`, `README.md` | Helpers for conditions, runs, groups, filters and visibility are documented in the generated README |
| Razor | `Report.cshtml`, `ReportModel.cs`, `README.md` | Namespace from `rpt-studio.razorModelNamespace` (default `RptStudio.Reports`) |
| Liquid | `report.liquid`, `sample-data.json`, `README.md` | Shopify-Liquid-compatible (Fluid, liquidjs) |
| Vue | `Report.vue`, `README.md` | Vue 3 `<script setup>`, data as a typed `model` prop |

The target catalog and the per-construct mapping are in
[docs/EXPORTS.md](../EXPORTS.md).

## Export a report

1. Open the reportset in the designer (or select it in the Reportsets view).
2. Run **rpt-studio: Export As…**.
3. Pick the target. The output goes to `export/<exporter-id>/` under the
   workspace root.
4. The result notification offers **Open file** and **Open folder**.

To skip the picker, set `rpt-studio.defaultExporter` to `handlebars`, `razor`,
`liquid` or `vue`.

Export is **coverage or error**: a construct the exporter cannot emit is a
structured error and the export writes no partial files. It never substitutes a
comment, an empty string or a dropped node. Missing optional sample values are
not an export concern — the template evaluates them at render time and the
runtime reports a `value.missing` warning.

## Runtime bundle

**rpt-studio: Bundle Runtime** writes a deployable client runtime:

```text
export/runtime/
  rpt-runtime.js       ESM glue
  rpt-runtime.wasm     the web-target runtime
  pageTokens.js        page-token handler for Paged.js
  paged.polyfill.js    local Paged.js (offline sample)
  template.rpts        the report manifest
  template.rptz        the same report as a sealed container
  assets.json          the reportset's external images (path -> base64)
  index.html           a runnable sample
  README.md            versions and usage
```

Serve the folder over HTTP (a `file://` URL cannot load the wasm module) and
open `index.html`. The bundle ships Paged.js locally (`paged.polyfill.js`), so
the sample runs with no network access; the WASM engine itself is pure and makes
no network calls. **rpt-studio: Verify Runtime Bundle** renders the bundled
template with `assets.json` and its sealed copy through the host engine and
reports pages, PDF bytes and diagnostics.

For web clients, use the `@rpt-studio/runtime` npm package. It exposes the same
engine with `renderToHtml`, `renderToPdf` and `loadBytes`. See
[docs/RUNTIME.md](../RUNTIME.md).

## Batch export

**rpt-studio: Batch Export Projects…** exports several reportsets to several
targets. **Batch Convert Legacy Reports…** imports and exports in one pass. Each
run is recorded incrementally in `<batchDir>/runs/<runId>/run.json` +
`entries.jsonl` (one entry per project × exporter with `sourcePath`, `losses`
and `elapsedMs`), can be resumed when interrupted (completed exporter entries
are skipped, failed/skipped ones retried), and summarizes per distinct file
with a loss breakdown. Batch convert imports run in a worker thread with a
per-file timeout (`rpt-studio.batchTimeoutMs`, default `30000` ms, minimum
`1000`; `RPT_STUDIO_BATCH_TIMEOUT_MS` overrides) and fall back in-process when
the worker is unavailable; a timed-out file fails its own entry while the run
continues. The **Batch runs** sidebar view shows each run's summary,
aggregated losses, failures and entries; a compatibility
`batch-*-report.json` envelope is still written. See
[Import](import.md#batch-import-and-convert) and
[docs/IMPORTS.md](../IMPORTS.md).

## Consuming the output

- Handlebars and Liquid are template sources: render them with your engine and
  provide the data shape in `sample-data.json`.
- Razor is a normal ASP.NET view plus a generated model. Add the namespace to
  your project and pass the model.
- Vue is a single-file component; pass the report data as `model`.
- The runtime bundle is self-contained: no template engine, no server-side
  rendering, no data leaves the browser.

The generated README in each output folder lists the exact helper names, model
properties and warnings for that target.

## Troubleshooting

| Symptom | Action |
|---|---|
| “Export failed — …” | Open **Problems**; fix the reported construct and retry |
| The export wrote no files | A construct could not be emitted (coverage or error); read the error code |
| “Runtime package is not built” | A development build only: run `npm run build:runtime` in the repository |
| The bundle does not load from `file://` | Serve it over HTTP; browsers block wasm modules on `file://` |
| A field is blank in the template | Bind it, or check the data path in the sample |

See [Troubleshooting](troubleshooting.md).
