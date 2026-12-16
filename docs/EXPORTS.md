# Export targets (shortlist of 10)

Criterion: real use in print / HTML→PDF / email docs + clean map from IR (field / loop / if).

| # | Target | Notes |
|---|--------|-------|
| 1 | **Handlebars** | Lingua franca; Node + Handlebars.Net |
| 2 | **Liquid** | Docs/CMS; Fluid on .NET |
| 3 | **Razor** | ASP.NET prints |
| 4 | **Scriban** | .NET file templates without MVC |
| 5 | **Nunjucks / Jinja2** | JS/Python HTML reports |
| 6 | **EJS** | Simple Node HTML→PDF |
| 7 | **Vue template** | SPA print views |
| 8 | **Thymeleaf** | Java Spring |
| 9 | **Twig** | PHP Symfony |
| 10 | **MJML** (± HBS/Liquid) | Responsive email/docs |

**MVP:** Handlebars + Razor. **Shipped:** Handlebars, Razor, Liquid, Vue (SFC).

Out of top 10 on purpose: Mustache (⊂ HBS), Angular/Svelte, FreeMarker/Pug, Carbone/DOCX, JRXML/RDL (banded). PDF runtime is excluded as an export *target* — it exists instead as a separate client-side interpreter ([RUNTIME.md](RUNTIME.md), D010).

## Exporter contract (Rust core, wasm facade)

Exporters live in the Rust workspace (`crates/rpt-export-core`, [D009](DECISIONS.md)); `rpt-export-wasm` exposes them to the extension host, and the TS registry (`extension/src/exporters/`) is a thin shell. The TS baseline (`exporters/`, commit 11429ce) was the reference implementation until the port reached byte-identical parity; it has been removed.

```ts
interface ExportedFile { path: string; content: string }

// D018 / CE5: the structured result. `ok: false` ⇒ `files` is empty and
// `errors` carries { code, severity, nodeId?, path?, fieldPath?, message }.
interface ExportResult {
  ok: boolean;
  files: ExportedFile[];
  warnings: Diagnostic[];
  errors: Diagnostic[];
}

interface Exporter {
  id: string;
  name: string;
  export(ir: ProjectIR, options?: ExportOptions): ExportResult;
}
```

**Input schema (D015 / WP19).** `rpt-export-wasm::export_report` reads the file with the v2 reader: `schemaVersion "2"` is consumed directly, `"0"`/`"1"` migrate in memory, any other version is refused loudly. The Rust core exposes one output shape through two entry points: `export(&ProjectIr, …)` for legacy documents (the registry path) and `export_v2(&v2::ProjectIr, assets, …)` / `export_loaded(&v2::Loaded, …)` for v2 documents. The v2 path builds the engine dictionaries from the inline model — `node.data` (`rs-expr`), `node.hideWhen` (`rs-visibility`), `node.repeat.filter` (`rs-filter`), `node.totalId` (`rs-total`), `fields[].format` (`rs-format`), inline `runs[]` (`rs-run`), `node.barcode`/`crosstab`/`chart` — and never reads the v1 `bindings`/`repeats`/`conditions`/`visibilities`/`totals[].nodeIds` registries. `gridRef`, `behavior`, inert roles, `label` and `notes` produce no output: the grid is authoring metadata, overflow/anchor semantics stay with the host rendering engine. A v1 document and its in-memory v2 migration export byte-identical templates (the parity gate lives in `crates/rpt-export-core/tests/`).

**D018 — coverage or error (2026-11-18, CE5).** An exporter never substitutes a comment, an empty string or a silently dropped node for a construct it cannot emit: `export_report` returns `{ ok, files, warnings, errors }`, an unsupported construct is an `errors` entry and `files` is empty (no partial export). The strict pre-validation walks the resolved tree (group bands and table cells included) before any file is produced. Missing optional sample values are not an export concern: the generated template evaluates values at render time (the runtime renders the explicit empty value with a `value.missing` warning).

Common conventions (implemented in `exporters/core/`):

- The IR document tree is resolved into a schema-neutral `ExportDocument` before rendering: v0/v1 documents resolve against `bindings`/`repeats`/`conditions`, v2 documents resolve the inline `data`/`repeat`/`condition`/`hideWhen`/`totalId` fields. Both produce the same resolved node tree.
- **Unbound field** → `field.unbound` error. **Repeat without `collectionPath`** → `repeat.collection` error. **Conditional without a `conditions` entry** (or with an unsupported operator) → `condition.unbound` / `condition.operator` error. **Unresolved visibility guard** → `visibility.failed` error. **Image with a declared but unresolvable source** → `image.asset` error. **Container inside a table cell** → `table.cell` error. The export fails and emits no files; there is no placeholder.
- `styleHints` → inline `style` attribute (the shared closed-struct generator `rpt-export-core::css`): font family/size/weight/style, decorations, casing, color/background, per-side borders, padding, alignment, letter/line spacing, break modes, plus the PR3 positioned tokens (`dropShadow` → `box-shadow`, `cornerRadius` → `border-radius`; `textRotation` rides the positioned box transform and `canGrow` the leaf auto height). Unknown keys are hard read errors; no field is silently dropped.
- `pageSetup` → `@page` CSS, reusing the same generator as the Paged.js preview (`extension/src/ir.ts`): size, margins, running header/footer margin boxes, page counter.
- Sample data (`sample-data.json`, Handlebars) — deterministic values from `fields[]`/`repeats[]` plus `reportName` = `meta.name`, so the running header `{{reportName}}` resolves.

### Handlebars (`id: handlebars`)

Files: `report.hbs`, `sample-data.json`, `README.md`.

| IR | Output |
|----|--------|
| section | `<section class="rs-section" data-node-id="…">` |
| text | `<p class="rs-text">…</p>` — HTML-escaped literal; template expressions typed into Text blocks are **not** evaluated (use Field nodes) |
| text (runs) | inline rich runs — `<span style="…">` per styled run, `<br>` per `"\n"` break; paragraphs render as block `<span class="rs-paragraph" style="line-height:…; margin-left:…; text-indent:…">` wrappers; an inline dynamic run emits `{{rs-run "textNodeId#runIndex"}}` (engine call, see note) |
| field (bound) | `{{field.path}}` (auto-escaped) |
| repeat | `{{#each collection as |alias|}} … {{/each}}` (alias fallback `item`) |
| conditional | `{{#if path}}` / `{{#unless path}}` / `{{#if (eq path "value")}}` — `eq`/`ne` helpers must be registered (see note) |
| visibility | `{{#unless (rs-visibility "nodeId")}} … {{/unless}}` — the `rs-visibility` helper must be registered (see note) |
| group bands | `{{#if (rs-group-start "groupId")}} … {{/if}}` (header) / `{{#if (rs-group-end "groupId")}} … {{/if}}` (footer) — the helpers must be registered (see note) |
| pageSetup | `@page` block inside the template's `<style>` |

**Condition helpers:** plain Handlebars has no comparison operators. `truthy`/`falsy` map to the native `{{#if}}`/`{{#unless}}` blocks; `equals`/`notEquals` compile to `(eq …)`/`(ne …)` subexpressions that require registered helpers (the generated README ships the snippet):

```js
Handlebars.registerHelper('eq', (a, b) => a === b);
Handlebars.registerHelper('ne', (a, b) => a !== b);
```

Without them, compilation fails loudly (missing helper) — conditions never silently pass.

### Razor (`id: razor`)

Files: `Report.cshtml`, `ReportModel.cs`, `README.md`. Targets .NET 6+.

| IR | Output |
|----|--------|
| section / text | same HTML structure as Handlebars |
| text (runs) | the same inline run/paragraph HTML; an inline dynamic run emits `@Model.Runs["textNodeId#runIndex"]` — the generated model declares `Dictionary<string, object> Runs` when the report carries dynamic runs |
| field (top-level) | `@Model.Customer.Name` |
| field (inside repeat) | `@item.Sku` (loop alias) |
| repeat | `@foreach (var item in Model.Items) { … }` |
| conditional | `@if (Model.X)` / `@if (!(Model.X))` / `@if (Model.X == "paid")`; number literals carry the decimal `m` suffix |
| visibility | `@if (!(Model.Visibilities["nodeId"])) { … }` — `Model.Visibilities` is `Dictionary<string, bool>` (see note) |
| group bands | `@if (Model.GroupStarts["groupId"]) { … }` (header) / `@if (Model.GroupEnds["groupId"]) { … }` (footer) — per-row `Dictionary<string, bool>` (see note) |
| pageSetup | `@page` emitted as `@@page` etc. (Razor escaping); `{{reportName}}` → `@Model.ReportName` |

Model generation (`ReportModel.cs`): `ReportName` + field paths grouped into nested POCOs (`customer.name` → `Customer.Name`), repeats → `List<T>` from the loop alias (`items as item` → `List<Item> Items`), nested collections under an outer alias nest on the item class. Leaf types: string→`string`, number→`decimal`, date→`DateTime`, boolean→`bool`. Namespace: `rpt-studio.razorModelNamespace` setting (default `RptStudio.Reports`).

### Liquid (`id: liquid`)

Files: `report.liquid`, `sample-data.json`, `README.md`. Targets Shopify-Liquid-compatible runtimes (Fluid on .NET, liquidjs on Node).

| IR | Output |
|----|--------|
| section / text | same HTML structure as Handlebars |
| text (runs) | the same inline run/paragraph HTML; an inline dynamic run emits `{{ runs["textNodeId#runIndex"] }}` — the host injects the engine-resolved `runs` map |
| field (bound) | `{{field.path}}` — Liquid output is **not** auto-escaped; add `| escape` if source data may contain HTML |
| repeat | `{% for alias in collection %} … {% endfor %}` |
| conditional | `{% if path %}` / `{% unless path %}` / `{% if path == "value" %}` / `{% if path != "value" %}` — native Liquid semantics, no helper registration |
| visibility | `{% unless visibilities["nodeId"] %} … {% endunless %}` — the engine-computed `visibilities` map (see note) |
| group bands | `{% if groupStarts["groupId"] %} … {% endif %}` (header) / `{% if groupEnds["groupId"] %} … {% endif %}` (footer) — the per-row maps (see note) |
| pageSetup | `@page` block inside the template's `<style>` |

### Vue (`id: vue`)

Files: `Report.vue`, `README.md`. Single-file component for Vue 3 `<script setup>` apps; the component receives the report data as a typed `model` prop (same shape as the `sample-data.json` convention).

| IR | Output |
|----|--------|
| section / text | same HTML structure as Handlebars; Text nodes carry `v-pre` so typed template expressions stay literal |
| text (runs) | the same inline run/paragraph HTML; an inline dynamic run emits `{{ runs['textNodeId#runIndex'] }}` and drops `v-pre` on that text node (the host passes the engine-resolved `runs` prop) |
| field (bound) | `{{model.customer.name}}` (alias scope inside repeats: `{{item.sku}}`) — Vue interpolation is auto-escaped |
| repeat | `v-for="(item, itemIndex) in model.items" :key="itemIndex"` |
| conditional | `v-if="model.x"` / `v-if="!(model.x)"` / `v-if="model.x === 'paid'"` / `v-if="model.x !== 'paid'"` |
| visibility | `<template v-if="!(visibilities['nodeId'])"> … </template>` — the engine-computed `visibilities` prop (see note) |
| group bands | `<template v-if="groupStarts['groupId']"> … </template>` (header) / `<template v-if="groupEnds['groupId']"> … </template>` (footer) — the per-row props (see note) |
| pageSetup | `@page` CSS inside the SFC `<style>`; `{{reportName}}` resolves to the literal IR `meta.name` at export time (Vue styles are static) |

Interfaces in `<script setup>` mirror the IR field paths verbatim (`customer.name` → `Customer.name`) — declare fields in the IR so types stay accurate.

### Rich runs and paragraphs (all exporters)

A `text` node with `runs[]` emits the shared HTML shape: `<span style="…">` per
styled run, `<br>` per `"\n"` break, and — when any run carries `paragraph` —
one block `<span class="rs-paragraph" style="display: block; line-height:…;
margin-left:…; margin-right:…; text-indent:…">` per paragraph. An inline
dynamic run (`fieldPath`/`expr`) is an **engine call**, never a placeholder:
Handlebars `{{rs-run "textNodeId#runIndex"}}`, Razor
`Model.Runs["textNodeId#runIndex"]`, Liquid `runs["textNodeId#runIndex"]`, Vue
`runs['textNodeId#runIndex']` (the key is the 0-based run index inside that
text node). The host resolves the run with the same field/expr binding rules
the runtime applies (the field's declared format included) and fills the
dictionary/prop; the generated Razor model declares `Runs` and the Vue SFC
declares the `runs` prop only when the report carries dynamic runs. Without
the helper/map the target fails loudly — a dynamic run never silently blanks
or falls back to literal text.

### Conditional semantics (all exporters)

`conditions[]` entries reference `conditional` nodes; children render when the guard holds. Inside a repeat the condition path follows the loop-alias-first rule, exactly like fields. A conditional without a `conditions` entry — or with an operator the target idiom cannot express (unknown operators from newer producers share the same `schemaVersion`) — is a structured export error (`condition.unbound` / `condition.operator`); the exporter never invents data and never blanks silently.

### Visibility semantics (all exporters)

`visibilities[]` guards (docs/FORMAT.md §Visibility, D014 / WP7) hide the node where the guard script evaluates truthy (suppress semantics). The exporter wraps the node in the target's if-construct around an **engine call** — never the source formula: Handlebars `{{rs-visibility "nodeId"}}` inside `{{#unless}}` (the helper evaluates the guard script by node id on the runtime's expression engine; missing helper = loud failure), Razor `Model.Visibilities` (`Dictionary<string, bool>`, carried by the generated model when the report declares guards), Liquid/Vue `visibilities` map/prop keyed by node id. A guard the import could not lower (`expr: null`) is a structured `visibility.failed` export error — the node is never emitted with a placeholder.

### Group semantics (all exporters)

`repeats[].groups[]` bands (docs/FORMAT.md §Groups, D014 / WP8) emit **inside the row template** — headers in nesting order before the row, footers innermost-first after it — each wrapped in the target's group-start/end construct around an **engine call** (the group id), never the key expression: Handlebars `rs-group-start`/`rs-group-end` helpers, Razor `Model.GroupStarts`/`Model.GroupEnds` (`Dictionary<string, bool>`, carried by the generated model when the report declares groups), Liquid/Vue `groupStarts`/`groupEnds` maps/props. The host computes the per-row booleans with the same break rules the runtime paginator applies (rows ordered by the group keys, `sortDir` per key, consecutive-row key change opens/closes the group): a header renders on the row that opens the group, a footer on the row that closes it. Without the maps/helpers the groups never render — loud, never silently flat.

### Filter semantics (all exporters)

`repeats[].filter` (docs/FORMAT.md §Filters, D014 / WP11) emits **inside the row template**: the row content wraps in the target's if-construct around an **engine call** by repeat id — never the source record selection: Handlebars `{{#if (rs-filter "repeatId")}}` (the helper evaluates the repeat's lowered script for the current row scope; missing helper = loud failure), Razor `@if (Model.Filters["repeatId"])` (`Dictionary<string, bool>`, carried by the generated model when the report declares filters), Liquid `{% if filters["repeatId"] %}`, Vue `<template v-if="filters['repeatId']">`. The host computes the per-row booleans with the same selection rules the runtime applies (the script evaluates truthy → the row renders); an unfiltered repeat emits no wrapper. Group bands stay outside the filter — the record selection happens before grouping.

Tests: `npm test` inside `extension/` (includes the exporter checks against the wasm core).

## Runtime ≠ exporter

Exporters emit template **sources** for foreign engines (Handlebars, Razor, …) to run in someone else's stack. The runtime is the **engine of the rpt-studio format itself**: a WASM interpreter of `.rpts` that consumers embed in web clients — template + data → HTML/PDF, entirely in the browser. It shares the IR→HTML conventions of `exporters/core/` (one core, two delivery shells: exporters emit files, the runtime executes). Spec: [RUNTIME.md](RUNTIME.md) · Decision: [DECISIONS.md](DECISIONS.md) D010.
