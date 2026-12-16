# @rpt-studio/runtime

Client runtime for **rpt-studio** `.rpts` templates: a WASM interpreter of the
rpt-studio template format ([FORMAT spec](../../docs/FORMAT.md)) that web hosts
embed to render reports entirely in the client — template + data → HTML or
byte-direct PDF, no server-side rendering step, data never leaves the page.

## Install / embed

```sh
npm install @rpt-studio/runtime
```

```ts
import { createRuntime } from "@rpt-studio/runtime";

const runtime = await createRuntime();
console.log(runtime.supportedFormatVersions); // ["0","1","2"]

const result = runtime.renderToHtml(template, data);
if (!result.ok) {
  // D018 / CE5: an unsupported construct stops the render; `html` is empty and
  // `errors` carries { code, nodeId, path, message } entries.
  console.error(result.errors);
} else {
  document.body.innerHTML = result.html;
  // result.warnings — optional values that were absent (`value.missing`), …
}

// Byte-direct PDF (v2): deterministic, no print pipeline.
const pdf = runtime.renderToPdf(template, data);
if (pdf.ok) {
  // pdf.bytes: Uint8Array (PDF 1.4, base-14 fonts)
}
// pdf.warnings / pdf.errors: the same structured contract as the HTML path
```

Hosts without file-URL `fetch` (Node, SSR) pass the engine bytes directly:

```ts
const runtime = await createRuntime({ wasm: readFileSync("dist/rpt-runtime.wasm") });
```

### Sealed reportsets (`.rptz`)

A `.rptz` is the whole reportset — manifest + referenced assets + sample data —
in one sealed file. The decode happens inside the WASM module; JS only parses
JSON and never decompresses anything:

```ts
const bytes = new Uint8Array(await (await fetch("./orders.rptz")).arrayBuffer());
const loaded = runtime.loadBytes(bytes);

loaded.template;   // parsed .rpts document (exact manifest text, parsed)
loaded.assets;     // path -> base64 bytes (ready for RenderOptions.assets)
loaded.sampleData; // sample-data.json when the container carries one

const html = loaded.renderToHtml(loaded.sampleData ?? data);
// caller-supplied options.assets win over the container's entries:
const pdf = loaded.renderToPdf(data, { assets: { "assets/logo.png": customBytes } });
```

`loadBytes` rejects loudly on a corrupt container, an unsupported
`containerVersion` or an invalid embedded manifest — it never guesses.

## Contract

| Piece | Shape |
|-------|-------|
| `supportedFormatVersions` | `string[]` — gate `.rpts` files per the format compatibility policy |
| `renderToHtml(template, data, options?)` | `{ ok, html, warnings, errors }` — paginated-ready HTML (`@page` conventions identical to the Paged.js preview); `ok: false` ⇒ `html` is empty |
| `RenderOptions.assets` | `Record<string, Uint8Array \| string>` - v2 external image assets (`image.source` path → bytes); embedded `data:` URIs need no entry, a declared source that does not resolve is an `image.asset` error |
| `renderToPdf(template, data, options?)` | `{ ok, bytes, warnings, errors }` — byte-direct PDF 1.4 (v2): base-14 fonts, deterministic, Latin/WinAnsi text |
| `sampleData(template)` | deterministic sample data derived from the template fields (mirrors the exporters) |
| `loadBytes(bytes)` | `.rptz` → `LoadedReportset` (`template`, `assets`, `sampleData`, bound `renderToHtml`/`renderToPdf`); decode inside the WASM module, no JS compression |
| `computeTotals(template, data)` | report-scope totals keyed by total id (`docs/FORMAT.md` §Totals) — the map the exported templates' engine calls resolve against; page-scope buckets are computed by the positioned renderer, group scope needs repeat groups |

- `template` is a parsed `.rpts` document (JSON); `data` is your payload — plain
  JSON, engine-agnostic.
- **Structured diagnostics (D018 / CE5)**: every signal is
  `{ code, severity, nodeId?, path?, fieldPath?, message }`. An unsupported
  construct is an `error` and `ok` is false; an absent **optional** value is the
  explicit empty value with a `value.missing` warning; an absent **required**
  value (declared by the data model, D019) is a `value.required` error. The code
  table lives in [docs/RUNTIME.md](../../docs/RUNTIME.md#diagnostic-codes-d018--ce5).
- PDF: two paths, one evaluation contract — `renderToHtml` + Paged.js + browser
  print for browser-class fidelity, `renderToPdf` for byte-direct output with
  base-14 fonts (non-WinAnsi characters render as `?` with a `pdf.glyphs`
  warning). See [RUNTIME.md](../../docs/RUNTIME.md).

## Guarantees

- **Pure**: no network calls, no telemetry, no persistence.
- **Format-aware**: refuses `schemaVersion` values outside `supportedFormatVersions`.
- **Strict**: an unsupported construct is an `errors` entry and `ok: false` —
  never a placeholder; optional absent values render explicitly empty with a
  `value.missing` warning.

The deployable single-page bundle (`rpt-studio: Bundle Runtime` in the extension)
emits the same engine plus a runnable `index.html` sample.

## License

Apache-2.0 — see [LICENSE](LICENSE).
