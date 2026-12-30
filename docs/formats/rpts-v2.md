# rpt-studio template format v2 — the semantic `.rpts`

`schemaVersion: "2"` — the AI-semantic reshape of the rpt-studio project IR.
The normative machine shape is [`ir-schema-v2.json`](ir-schema-v2.json);
this document defines identity, semantics and invariants, the same split
`docs/FORMAT.md` uses for v0/v1.

## 1. Why v2 — design goals

v2 exists because the format gained a first-class consumer class: **AI agents
managing the report lifecycle end to end** (MCP tools, direct file editing by
LLMs). Against that goal, v0/v1 had five structural frictions:

| v0/v1 friction | v2 answer |
|---|---|
| Side-table registries (`bindings[]`, `repeats[]`, `conditions[]`, `visibilities[]`, `totals[].nodeIds`) keyed by `nodeId`: an edit must coordinate up to six structures with cross-registry invariants | **Registries are inlined on the node** (`data`, `repeat`, `condition`, `hideWhen`, `totalId`). One node = one place to read and patch |
| Opaque ids and no intent: a model had to infer purpose from content | Optional `label` and `notes` on every node; `description` on fields; `version`/`author` in `meta` |
| Raw millimetre frames only: continuous-unit arithmetic is where LLMs hallucinate geometry | **Grid layer**: `pageSetup.grid.columns` + per-node `gridRef {col, span}`, coherent with `frame` at micrometre precision |
| Overflow/anchoring behavior implicit (documented prose, not expressible per node) | `behavior { overflow, anchor }` per node, defaults = the v1 runtime semantics |
| No provenance for imported banded documents beyond two roles | `role` extended with inert semantic roles (`reportHeader`…`detail`) |

The band vocabulary of the legacy engines is **not** reintroduced as an
authoring model (D003 stands): roles are metadata, sections remain the only
containers, and the designer stays IR-native.

## 2. Identity and the reportset

- Extension **`.rpts`**, single JSON object, UTF-8, `additionalProperties: false` at every level.
- The pre-rename name `report.rptstudio.json` is still accepted on load; saving always writes the current forms (§2.1).
- Source of truth for a reportset. The sealed alternative (`.rptz`) is defined in [`rptz.md`](rptz.md) and carries a v2 document.
- Encoding: JSON. Serialization is not normative beyond the schema; the designer writes pretty-printed JSON with stable key order (serde declaration order) so git diffs stay meaningful.
- **`$schema`** (optional): the canonical schema URL
  (`https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json`).
  Producers write it; readers ignore its value (informational — editors and
  AI agents use it to fetch the contract).

### 2.1 Reportset layout — three forms, one id

A reportset is one of three forms. The **id is the stem** (`orders`), so the
same report exists as `orders.rpts`, `orders.rpts/` or `orders.rptz`:

```text
reports/
  orders.rpts            ← FILE form: self-contained; zero external companions
  orders.rpts/           ← CONTAINER form: external companions
    orders.rpts          ← the manifest (same stem as the folder)
    assets/              ← external image assets (convention, §5.6)
    sample-data.json     ← preview data for the designer data view (optional)
  orders.rptz            ← SEALED form: one file containing the reportset ([rptz.md](rptz.md))
```

Rules (normative for tooling):

- **File vs container share the name** `orders.rpts`; a filesystem cannot hold
  both, so the form is simply the entry type — no ambiguity is possible there.
- **File form = zero external companions.** Embedded `data:` URI images are
  allowed (they are self-contained). The moment a companion is needed (an
  external asset file, sample data), the reportset is **promoted to the
  container form** — a visible, explicit operation (the manifest moves into
  `orders.rpts/`); never a silent filesystem trick.
- **Container manifest stem-match**: the folder `orders.rpts/` must contain the
  manifest `orders.rpts`. A missing or differently named manifest is a loud
  error.
- **Ambiguity** is only possible against the sealed form: `orders.rpts` (file
  or folder) and `orders.rptz` in the same parent are the same id in two forms
  — a loud error with an explicit resolution command. The product never writes
  both.
- **Demotion** (container → file) exists only as an explicit command, never
  automatically (removing assets from a document does not delete files).
- **`sample-data.json`** (dash form; the legacy `sample.data.json` name is
  read-tolerated, never written) is preview data, not template content; it
  never enters the IR.
- **Legacy layout** `<folder>/report.rpts` (and `report.rptstudio.json`) stays
  readable, never written; new reportsets always use the forms above.
- `loss-ledger.md` is a generated projection written beside the manifest; it is
  not part of the reportset's canonical file set (never packed into `.rptz`).

## 3. Versioning and compatibility

- `schemaVersion` is the **only** version field of the IR. `"2"` is the semantic version; `"0"` (flow) and `"1"` (positioned) are legacy.
- **v2 decouples `schemaVersion` from `layout`.** A v2 document is `"2"` with an explicit `layout: "flow" | "positioned"` (default `flow`). The v0/v1 coupling (flow ⇔ `"0"`, positioned ⇔ `"1"`) is retired with the versions it belonged to.
- Readers accept `"0"`, `"1"` and `"2"`; older files are migrated **in memory** (§10) and validated as v2. Producers write `"2"` only.
- Readers refuse any `schemaVersion` they do not support — fail loudly, never guess.
- Additive changes (new optional property, new enum value) stay on `"2"`; readers tolerate unknown optional properties, and an unknown enum value or an unsupported construct is a typed diagnostic, never a silent degradation (D018; the strict surface landed in CE5). Breaking changes bump to `"3"`.
- The `.rptz` `containerVersion` is independent (see `rptz.md` §11).

## 4. Top-level shape

```jsonc
{
  "$schema": "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json",
  "schemaVersion": "2",
  "layout": "positioned",                 // "flow" | "positioned" (default "flow")
  "meta": {
    "name": "Invoice",
    "description": "Sales invoice, Q3",
    "version": "1.0.0",                  // free-form, semver recommended
    "author": "rpt-studio MCP agent",    // human or agent
    "importer": "crystal"                // the importer that produced the file (loss panel filter)
  },
  "pageSetup": {
    "size": "A4",                         // preset | {width, height} mm
    "margins": { "top": 20, "right": 15, "bottom": 20, "left": 15 },
    "columns": 1,                         // paginator columns (positioned-only)
    "grid": { "columns": 12 },            // AI-facing grid (positioned-only)
    "runningHeader": "Invoice {page} / {pages}",
    "showPageNumbers": true
  },
  "dataSources": [                        // declarative, inert — never executed
    { "id": "crm", "kind": "sql", "query": "SELECT …", "description": "Production orders" }
  ],
  "fields": [
    { "path": "invoice.customer.name", "type": "string", "label": "Customer",
      "description": "Legal name", "sourceId": "crm" }
  ],
  "document": { "…": "node tree, §5" },
  "totals": [ { "id": "totalQtySum", "kind": "sum", "fieldPath": "line.Qty", "scope": "report" } ],
  "losses": [],                           // ledger, unchanged from v1
  "decisions": []
}
```

`$schema`, `layout`, `dataSources`, `totals`, `losses` and `decisions` are
optional in the schema (readers tolerate absence); producers always write them
(`$schema` included).

## 5. Node model

Every node of the `document` tree carries:

| Property | Applies to | Meaning |
|---|---|---|
| `id` | all (required) | `^[A-Za-z0-9_-]+$`, globally unique. **Semantic ids are the norm**: kebab-case, intent-revealing (`invoice-title`, `line-qty`) |
| `kind` | all (required) | `section` \| `text` \| `field` \| `repeat` \| `conditional` \| `image` \| `table` \| `checkbox` \| `barcode` \| `crosstab` \| `chart` |
| `label` | all | Human/AI-facing display name. Not rendered; used by outlines, MCP semantic views and props panels |
| `notes` | all | Free annotation channel — typically AI-to-AI editing guidance ("do not break across pages") |
| `text` | `text` | Literal text. Template syntax typed here is **never** evaluated (v1 rule unchanged) |
| `runs` | `text` | Rich content alternative to `text`: `[{text, style?}]`, exactly one of the two (§5.4) |
| `children` | containers | Ordered children; z-order is sibling order |
| `styleHints` | all | Closed style struct (v1 keys: `fontFamily`, `fontSize` pt, `bold`, `italic`, `underline`, `strike`, `textTransform` `uppercase\|lowercase\|capitalize`, `color`, `background`, `borderTop/Right/Bottom/Left`, `padding`, `hAlign`, `vAlign`, `letterSpacing`, `lineHeight`, `breakBefore`, `breakAfter`, `keepWithNext`; PR3 positioned tokens: `canGrow`, `textRotation` `0\|90\|180\|270`, `dropShadow`, `cornerRadius` mm) - never a free map |
| `frame` | positioned-only (required there) | `{x, y, width, height}` in mm — the rendering truth |
| `gridRef` | positioned-only | `{col, span}` — the AI-facing intent, coherent with `frame` (§7) |
| `role` | sections, positioned-only | Semantic role (§6) |
| `behavior` | positioned-only | `{overflow, anchor}` (§8) |
| `data` | `field`, `checkbox`, `barcode` | The node's data source: `{fieldPath}` **xor** `{expr {lang, source}}` (§5.1) |
| `totalId` | `field` | Declares the node a display node of the named total |
| `repeat` | `repeat` | `{collectionPath, alias, groups?, filter?}` (§5.5) |
| `condition` | `conditional` | `{fieldPath, operator, value?}` (§5.2) |
| `hideWhen` | all | Visibility guard: `{lang, source}` or `null` — hidden where the script evaluates truthy (§5.3) |
| `styleWhen` | all | Conditional styles (PR5): ordered `{condition, style}` rules; the first truthy condition overlays `styleHints` (§5.7) |
| `image` | `image` | `{source, fit?}` — optional: an image node without `image` is a legal placement without data (§5.6) |
| `table` | `table` | `{columns, rows[{cells}]}` — the grid definition (§5.7) |
| `checkbox` | `checkbox` | The closed empty def (§5.8) |
| `barcode` | `barcode` | `{symbology}` (§5.8) |
| `crosstab` | `crosstab` | The closed pivot def (§5.8) |
| `chart` | `chart` | The closed chart def (§5.8) |

### 5.1 Node data sources — one node, one source

```jsonc
{ "id": "line-qty", "kind": "field", "label": "Quantity",
  "data": { "fieldPath": "line.Qty" } }

{ "id": "line-gross", "kind": "field", "label": "Gross w/ discount",
  "data": { "expr": { "lang": "rhai", "source": "field(\"line.Qty\") * field(\"line.Price\") * (1 - field(\"line.DiscPct\") / 100)" } } }

{ "id": "qty-total", "kind": "field", "label": "Total quantity",
  "totalId": "totalQtySum" }
```

Rules (invariants 4–5): `data.fieldPath` xor `data.expr`, never both —
exactly one data source per node; a `totalId` node carries **no** `data`
(the total is its source); `data.expr.lang` is `"rhai"` for this producer
(open set for future engines, documented degradation on unknown). A `field` node
with neither `data` nor `totalId` is unbound -> the empty-value rule
(v1 unchanged). The value-bearing leaves `checkbox` and `barcode` (§5.8)
resolve their value through the same `data` property — the v1 bindings
registry is gone; `totalId` remains field-only. Path resolution, expression
evaluation and the Rhai contract are unchanged from `docs/FORMAT.md`
§Expressions.

### 5.2 Conditional guards

`condition.operator` is an open string: `truthy`, `falsy`, `equals`,
`notEquals` are known today (with the v1 scalar-value rules); unknown values
are preserved in the file, and a consumer that cannot execute one reports a
`condition.operator` error (D018 / CE5) - never a silent fallback. `else`
branches and numeric comparators remain the next additive candidates - same
version, no bump.

`condition` is the **declarative** guard of a conditional container;
`hideWhen` (§5.3) is the **evaluated-script** guard of any node. Two
mechanisms, one purpose each; the expression engine is the same Rhai contract.

### 5.3 Visibility guards — `hideWhen`

The per-node form of the v1 `visibilities[]` registry. The node (and, for
containers, its whole subtree) is **hidden where the guard script evaluates
truthy** (suppress semantics — the sources carry suppress-shaped guards:
Crystal `Suppress` and RDL `Hidden` lower direct, jrxml `printWhenExpression`
lowers negated).

```jsonc
{ "id": "legacy-block", "kind": "section",
  "hideWhen": { "lang": "rhai", "source": "field(\"Command.name\") == \"x\"" } }

{ "id": "unresolved", "kind": "text", "text": "…",
  "hideWhen": null }        // guard exists but could not be lowered → stays hidden
```

Rules (invariant 20): absence → always visible; `hideWhen: null` marks a guard
the import could not lower - the node stays **hidden** and the render fails with
a `visibility.failed` error (D018 / CE5); the ledger keeps the `Open` row with
the source payload (the structure stays for the author to fix). A guard script
that **fails** at evaluation is a `visibility.failed` error too. Placement
semantics are v1's (evaluated where the node is placed; the positioned
paginator evaluates at placement).

### 5.4 Text content — `runs`

A `text` node carries **either** the plain `text` string **or** `runs[]` —
exactly one (invariant 16). One entry per run: `{ text?, style?, fieldPath?,
expr?, paragraph? }`, where `"\n"` as a run's text is the line-break marker.
A run is **literal xor dynamic** (PR2): `text` for the content, or exactly one
of `fieldPath` (a data path resolved loop-alias-first) / `expr` (the lowered
Rhai binding) with no literal fallback — the value renders in the run's slot
and keeps the paragraph flow. `style` is the closed `RunStyle` subset:
`fontFamily`, `fontSize` (pt), `bold`, `italic`, `underline`, `strike`,
`color`, `letterSpacing` (mm) — unknown keys are a hard read error.
`paragraph` rides the first run of a paragraph (the first run of the list or
the first run after a `"\n"`): `lineSpacing` is exactly one of `multiple`
(positive ratio) or `exact` (positive mm pitch), `indent` is
`{left?, right?, firstLine?}` in mm (`firstLine` signed). Semantics are v1's
(`docs/FORMAT.md` §Runs).

### 5.5 Repeat groups and filters

`repeat.groups[]` is the ordered group level list (outermost first) — the
WP8 evaluated form, **the single representation** (the early flat `groupBy`
draft is superseded: it could not express sort direction, header reprints or
bands, and two representations of one thing is the friction v2 removes).

```jsonc
{ "id": "lines", "kind": "repeat", "role": "detail",
  "repeat": {
    "collectionPath": "invoice.lines", "alias": "line",
    "groups": [
      { "id": "byRegion", "keyPath": "line.region", "sortDir": "asc" },
      { "id": "byMonth", "keyPath": "line.date", "period": "month", "sortDir": "asc" },
      { "id": "byProduct", "keyPath": "line.product", "repeatHeader": true,
        "header": { "id": "group-header", "kind": "section", "frame": {…}, "children": [ … ] } }
    ],
    "filter": { "lang": "rhai", "source": "field(\"line.Qty\") > 0" }
  },
  "children": [ /* one repeat row */ ] }
```

- **Groups** (invariant 23): one entry per level, `{id, keyPath, period?,
  sortDir?, repeatHeader?, header?, footer?}`. `period` is the closed
  `day | week | month | quarter | year` bucket (PR5): the key value must be an
  ISO date string and is bucketed to its period start before sorting and
  breaking (week starts Sunday, quarter starts Jan/Apr/Jul/Oct 1, dates are
  timezone-free; a non-date value is an import error). The positioned paginator
  stable-sorts the row source by the keys and breaks at key change; bands are
  full nodes with global ids, repeat-box-relative frames and **no role**;
  nested repeats with groups render flat + `groupsUnsupported`. Groups are
  **positioned-only** (a flow document carrying groups fails validation).
  Semantics: v1 `docs/FORMAT.md` §Groups, unchanged plus §Period bucketing.
- **Filter** (invariant 24): the lowered Rhai script of the source record
  selection; a row stays in the repeat's row source where the script is
  truthy. Selection is the row source for every consumer (paginator, flow
  chunker, totals, crosstab/chart walks); a failed script drops the row and
  warns `filterFailed`. Works in flow and positioned. An unlowered selection
  keeps the `Open` ledger row and the repeat renders the full
  collection.

### 5.6 Image nodes — hybrid sources

```jsonc
{ "id": "logo", "kind": "image", "label": "Company logo",
  "image": { "source": "assets/company-logo.png", "fit": "contain" } }

{ "id": "seal", "kind": "image",
  "image": { "source": "data:image/png;base64,iVBORw0KGgo…", "fit": "contain" } }
```

- `source` is **either** a relative path from the `.rpts` file **or** a
  `data:` URI (base64, `image/*`). One field, two schemes; the discriminator
  is the `data:` prefix (invariant 15). The engine handles both forms in every
  consumer.
- `fit`: `contain` (default) | `cover` | `fill` — the CSS `object-fit`
  vocabulary (`fill` distorts to the box, exactly like CSS).
- **External assets** live as files beside the `.rpts`, by convention under
  `assets/`; the path grammar allows other relative paths (no leading `/`, no
  `..`, no drive letters, no backslashes). The same path may be referenced by
  multiple image nodes (one file, many placements); the uniqueness rule below
  applies to **distinct** paths, and two different casings of one path are
  ambiguous on case-insensitive filesystems. **Naming rule for producers**
  (importers, conversions): use the **sanitized original source name**
  (`Company Logo.PNG` → `assets/company-logo.png`); when the source carries no
  name, fall back to `assets/img-<12hex sha256>.<ext>`; dedup by content (same
  bytes = one file, first name wins); name collisions with different content
  get `-2`, `-3`. The **node's `label` carries the original name as a trace**
  whenever one exists. Extension: from the original name when recognized,
  otherwise from the media type; bytes always decide the decode (magic
  numbers), the extension is a hint.
- Recognized media types / extensions: `png`, `jpg`/`jpeg`, `gif`, `webp`,
  `bmp`, `svg` (`image/svg+xml`). HTML renders all; the PDF writer renders
  JPEG/PNG/BMP XObjects and degrades the rest with `unsupportedImage`.
- A **placement without data** is legal: an `image` node without the `image`
  property (the source carried a reference but no bytes — classpath, URL,
  runtime field) renders the empty box + `value.missing` warning and has
  **no ledger row** (v1 rule unchanged).
- Missing bytes at render time are a missing optional value: the empty box
  renders with a `value.missing` warning; a declared asset id that does not
  resolve is an `image.asset` error. Never a broken render, never silent
  (invariant 15).
- Embedded (`data:` URI) sources are part of the document (self-contained
  file form); converting between embedded and external forms is an explicit
  conversion (§2.1, `rptz.md` §9), never a silent rewrite.

### 5.7 Table nodes

`node.table` is the grid definition; cell subtrees are full nodes (invariant
17), unchanged from v1 `docs/FORMAT.md` §Tables:

```jsonc
{ "id": "grid", "kind": "table",
  "table": {
    "columns": [20, 40],                       // mm, one entry per column
    "rows": [ { "cells": [
      { "children": [ /* leaf nodes: text/field/image */ ],
        "colSpan": 2, "rowSpan": 1,
        "styleHints": { "bold": true, "background": "#eef" } } ] } ] } }
```

Cells auto-place at the first free column; collisions and overflows are
producer lies (validate rejects); cell content is leaf content; default cell
padding 0.75pt. Page-break semantics: v1 unchanged.

### 5.8 Leaf kinds — checkbox, barcode, crosstab, chart

The four closed leaf kinds are unchanged from v1 (semantics, validation and
consumer contracts in `docs/FORMAT.md` §Checkbox/§Barcode/§Crosstab/§Chart).
v2 only inlines their value source on the node (`data`/`totalId`, §5.1) — the
v1 registries are gone:

- **checkbox** `{}` — the boolean value resolves through the node's `data`;
  only a JSON boolean decides the state (`checkboxFailed` otherwise). No static
  checked state.
- **barcode** `{ "symbology": "code128" | "code39" | "ean13" | "qr" }` — the
  value resolves through `data`; geometry and encoders are v1's.
- **crosstab** `{ rowKeyPath, colKeyPath, measurePath, agg, totals?,
  grid?, suppressEmptyRows?, suppressEmptyColumns? }` — the closed 1×1×1
  pivot; matrix computed at render time.
- **chart** `{ kind: "bar" | "line" | "pie", categoryPath, series[{path, agg}],
  empty? }` - closed shape; points aggregated at render time; pie = exactly one
  series. `empty: true` (D018 / CE6) is the explicit empty chart: the source
  declared a placement with no definition, `categoryPath`/`series` are empty,
  the runtime draws the bare axes and warns `chart.empty`.

### 5.7 Conditional styles — `styleWhen`

`styleWhen` is the per-node conditional-style list (PR5): ordered
`{condition, style}` rules. The **first** rule whose `condition` evaluates
truthy overlays its `style` on `styleHints`; when no rule matches the static
style is the whole style. The overlay is per property (a rule that sets only
`background` keeps the base font and borders; border sides merge field by
field). The condition is the same closed Rhai expression shape as `hideWhen`
(§5.3) and is evaluated at the node's placement with the active loop scopes and
print state.

```jsonc
{ "id": "amount", "kind": "field", "data": { "fieldPath": "item.amount" },
  "styleWhen": [
    { "condition": { "lang": "rhai", "source": "field(\"item.amount\") > 10" },
      "style": { "background": "#ff0000" } },
    { "condition": { "lang": "rhai", "source": "true" },
      "style": { "background": "#00ff00" } } ] }
```

Rules: a rule whose script fails warns `styleWhen.failed` and the next rule is
tried (the base style remains when none matches); a rule style must declare at
least one property. A source formula that does not lower keeps its
`loss.style.conditional` `Open` row with the source payload and no rule is
written (the base style applies unconditionally — the ledger says why). The
runtime (HTML + PDF) and the designer data view execute the first-match overlay;
the exporters emit the target's engine call (`rs-style-when` /
`Model.StyleWhen` / `styleWhen`) inside the node's `style` attribute. Importer
coverage: Crystal `Display_String` lowers to the field value expression; the
closed literal-color shapes of `Back_Color`/`Font_Color`/`Fore_Color` lower to
rules; `Graphic_Location` on a picture (and the decoded `location_formula`) is
the documented data-less placement: the placement stays, static bytes are
ignored, the runtime keeps the empty box + warning, and no `loss.kind.image`
row is emitted.

## 6. Section roles

| Role | Class | Semantics |
|---|---|---|
| `pageHeader` / `pageFooter` | **behavioral** (v1) | The positioned paginator stamps the section on every page — header at the top of the content box, footer anchored at the bottom |
| `reportHeader`, `reportFooter` | inert | Provenance of imported report-level bands; navigation hint |
| `groupHeader`, `groupFooter` | inert | Provenance of imported group bands; pairs with `repeat.groups[]` (§5.5) |
| `detail` | inert | Provenance of the imported detail band |

Inert roles have **no evaluation semantics** in any consumer: they carry
banded provenance explicitly (importers), give AI agents stable anchors
("the `groupHeader` section of the customer group") and label the outline.
The designer never *authors* by bands (D003/D013): inserting a section and
tagging a role are two independent operations. One role per section
(invariant 13); the group bands attached to `repeat.groups[]` carry no role
(they are not part of the document tree, invariant 23).

## 7. Grid layer — `pageSetup.grid` and `gridRef`

The grid is the **discrete X-coordinate vocabulary** for AI authoring; the
`frame` stays the single rendering truth (D014 honored: the grid never
introduces a second geometry, it is a checked projection of the first).

- `pageSetup.grid = { "columns": N }`, N ≥ 1 (positioned documents only;
  recommended 12). Absent = the document declares no grid and no node may
  carry `gridRef`.
- `gridRef = { "col": c, "span": s }` on a node: c ≥ 0, s ≥ 1, c + s ≤ N.
  It covers **only** `frame.x` and `frame.width`; vertical placement stays
  millimetres (the Y axis is isolated per section, which is what roles give
  you — the band model's isolation without its vocabulary).

**Derivation (normative, micrometre-exact).** For a node whose parent content
box has width `W_um` (root: page content box = page size − margins; nested:
`parent.frame.width` − `padding.left` − `padding.right`, all in µm):

```
frame.x     = µm→mm( round( W_um × c / N ) )
frame.width = µm→mm( round( W_um × s / N ) )
```

`µm→mm` expresses the value at 3 decimals (the `rpt-core::units` quantum).

**Coherence rule (validate).** When a node carries `gridRef`, its `frame.x`
and `frame.width` must equal the derived values **exactly** — same integer
formula, same result, no tolerance. Any mismatch means the file lies about
one of the two and is rejected loudly, with the expected values in the error
(§13, actionable validation).

**Precedence.** `gridRef` is the authoring intent: when both exist, tools
treat `frame.x`/`frame.width` as derived and recompute them from `gridRef`
on write. A node with `gridRef` always carries the matching frame; a node
without `gridRef` is simply not grid-aligned (imported mm-precise geometry
stays explicit - the producer never fabricates a `gridRef`).

## 8. Behavior — `overflow` and `anchor`

Explicit per-node form of the implicit v1 positioned semantics; defaults
equal the v1 behavior, so a v1-migrated document renders identically without
carrying `behavior` at all.

| Key | Values | Default | Meaning |
|---|---|---|---|
| `overflow` | `wrap` \| `truncate` | `wrap` | `wrap`: content wraps within `frame.width` and participates in the stack push (v1 semantics). `truncate`: content clips at `frame.height`; no push, and the clip is declared — no `positionedOverflow` warning |
| `anchor` | `float` \| `fixed` | `float` | `float`: the node participates in the sibling stack (placement `y` shifts with preceding growth — v1 semantics). `fixed`: `y` is absolute in the parent content box, exempt from stack pushes |

Unknown `behavior` values degrade to the documented fallback: the consumer applies the defaults
and emits a warning, never a hard failure (the additive-enum rule), and
`validate` reports them as warnings (invariant 14).

### 8.1 Layout behavior tokens (PR3)

Four `styleHints` tokens execute the positioned layout behavior; all are
positioned-only (a flow document carrying one fails `style.positioned-only`):

| Key | Values | Meaning |
|---|---|---|
| `canGrow` | boolean | Grow-to-fit height: the runtime measures text/field content with the shared wrap metrics, an image's intrinsic aspect height at the frame width, or a container's children extent, and grows the frame; following body siblings/rows shift and the paginator breaks on the grown height. Valid on `text`/`field`/`image`/`section`/`repeat`/`conditional` only; never with `overflow: truncate` or a 90/270 rotation |
| `textRotation` | `0` \| `90` \| `180` \| `270` | Degrees counter-clockwise on text/field leaves; HTML rotates the swapped content box, the PDF applies the same text matrix |
| `dropShadow` | boolean | The documented preset: 1.5 mm offset right/down, no blur, 35% black; HTML `box-shadow`, PDF a translucent fill behind the box |
| `cornerRadius` | mm ≥ 0 | Square radius clamped to the box half-extents; HTML `border-radius`, PDF a rounded rectangle path |

The Crystal importer lowers the source constructs into these tokens
(`TextRotationAngle`, `EnableCanGrow`, `HasDropShadow`, the box corner
ellipse); an out-of-set value keeps its `Open` ledger row with the payload —
never a silent snap. The other importers map their own equivalents as their
formats are covered (an unmapped construct keeps its `Open` row).

## 9. Data sources and fields

`dataSources[]` is **declarative and inert**: `id`, `kind` (open set — `sql`,
`nosql`, `rest`, `file`, …), `description`, and optionally the source's
query/endpoint text **as documentation**. A source may also carry a neutral
data model inline (`model`) or a project-scoped model reference (`modelRef`),
never both (§9.1). rpt-studio never executes it, never opens a connection,
never resolves a host (D006/D010 unchanged — data stays with the host). What it
buys: the AI agent sees the data contract in-file; importers stop discarding
source queries and declare them instead.

`fields[]` carries `path`, `type` (`string`/`number`/`date`/`boolean`),
`label`, `description` (human/AI-facing), `sourceId` (must resolve to a
`dataSources[].id`), the display `format` (`{kind: number|date|boolean,
pattern, suppressIfZero?, reverseSign?}` — the closed token grammar of
`docs/FORMAT.md` §Formatting; the two PR4 flags execute in the shared
formatter) and the parameter contract `prompt`/`default`/`multi` (v1 semantics
unchanged).
Paths stay non-empty and unique.

### 9.1 Data model (`dataSources[].model` / `modelRef`, D019 + D021)

A data source may carry a **neutral data model**: the declared shape of the
data it provides. The model is **inert** — it opens no connection, executes no
query and holds no values (D006/D010 unchanged) — and it is **optional**: a
document without a model reads, validates, writes and renders exactly as
before.

The model lives either inline on the source (`dataSources[].model`, the
single-report and `.rptz` form) or in the project's shared model folder as a
**project model reference** (`dataSources[].modelRef`, D021). The two are
mutually exclusive on one data source; absent both is legal.

```jsonc
"dataSources": [{
  "id": "orders",
  "kind": "json",                 // open documentation set: json | xml | xsd | csv | dataset | …
  "description": "Orders API",
  "query": "GET /orders",         // documentation only, never executed
  "model": {
    "version": 1,
    "root": {
      "name": "order",
      "kind": "object",
      "label": "Order",
      "children": [
        { "name": "@id", "kind": "number", "sourcePath": "/id" },
        { "name": "customer", "kind": "object", "children": [
          { "name": "name", "kind": "string", "label": "Customer name" }
        ]},
        { "name": "lines", "kind": "array", "item": {
          "name": "line",
          "kind": "object",
          "children": [
            { "name": "sku", "kind": "string" },
            { "name": "qty", "kind": "number", "nullable": true }
          ]
        }}
      ]
    }
  }
}]
```

**Node shape.** Every node is `{name, kind, label?, description?, nullable?,
sourcePath?, children?, item?}`:

| Property | Rule |
|---|---|
| `name` | Required segment name; `^[A-Za-z_@][A-Za-z0-9_@-]*$` or the reserved XML text segment `#text`; never contains `.`; unique among its siblings |
| `kind` | Closed set: `object \| array \| string \| number \| date \| boolean \| mixed` (model version 1). An unknown value is a **hard read error**, never a silent fallback |
| `label`, `description` | Optional human/AI-facing text; no evaluation semantics |
| `nullable` | Optional, leaves only: the value may be null/absent. Containers carry no nullable flag (their presence is governed by the parent's `children`/`item`) |
| `sourcePath` | Optional free-form provenance (JSON Pointer or XPath); non-empty when present; never interpreted |
| `children` | `object` only, non-empty; the named members |
| `item` | `array` only; the element shape. The item is a full node with its own `name` (the element name, not a path segment) |

**Structural invariants** (enforced by `validate`, invariant 26): an `object`
requires non-empty `children` and carries no `item`; an `array` requires `item`
and carries no `children`; a leaf carries neither; the root name is non-empty;
sibling names are unique; the nesting depth is at most 32 (root = 1); the model
contract version is 1. Readers default an absent `version` to 1; producers
always write it.

**Project model reference (`dataSources[].modelRef`, D021).** Instead of an
inline copy, a source may reference a shared project model by **model id**:

```jsonc
"dataSources": [{
  "id": "sp_NoloVeicolo_Dettaglio",
  "kind": "sql",
  "query": "…",                       // inert documentation, never executed
  "modelRef": "dataset-deck-report"   // → <project-root>/models/dataset-deck-report.model.json
}]
```

- `modelRef` is a model id matching `^[A-Za-z0-9_-]+$`, not a path. It resolves
  to `<project-root>/<data.model_dir>/<modelRef>.model.json` in the nearest
  project (`rpt-studio.toml`, D020/D021; default `model_dir` is `models`). The
  model's `root.name` (not the file id) remains the head of `fields[].modelPath`.
- `model` xor `modelRef`: a source carrying both is rejected with the hard
  error `model.refInlineConflict`; a malformed id is rejected with
  `model.refInvalid` (invariant 29). Core validation is local and pure: when a
  source carries `modelRef` without an inline model, `fields[].modelPath` is
  validated on the **resolved** IR after the host materializes the referenced
  model into `dataSources[].model` (and drops `modelRef` in memory).
- Resolution is host-level (the `vscode`-free project core
  `extension/src/project/workspace.ts`: `findProject`, `loadProjectModels`,
  `resolveReportModelRefs`, `restoreModelRefs`; host wiring landing): a
  reference outside a project or with a missing model file is
  `model.refUnresolved`; an unreadable, non-JSON or contract-violating model
  file is `model.refInvalid` (errors carrying the file path). There is no
  fallback to a farther config or a stale inline copy. A report with an
  unresolved reference still opens and renders against provided data (the
  model is inert); model-dependent commands fail with the typed error. The
  workspace `.rpts` keeps `modelRef`: designer, validation, export and runtime
  receive the resolved IR with the model materialized inline in memory, saving
  restores `modelRef` (`restoreModelRefs` or the source IR), and `.rptz`/runtime
  bundle artifacts materialize the inline model and drop `modelRef` so they
  stay self-contained. Sample precedence: report override (container/sealed
  `sample-data.json`) > project `[data] sample_data` (default
  `sample-data.json`) > model-generated sample on the resolved IR > nothing.

**Root arrays.** An array at the root is represented by a root node
`kind: "array"` with an explicit name chosen at import (default `data`), so the
sample stays a JSON object keyed by the root name. Path evaluation over a root
array follows the first-row rule of §12 (D022): `root.column` reads element 0
when no Repeat alias matches, while a non-negative numeric segment is a
0-based element index (`root.0.column` = element 0, `root.1.column` =
element 1) and Repeat aliases keep working.

**XML mapping.** Attributes become `@name` children, element text becomes a
`#text` leaf, repeated elements become an `array` whose `item` is the element
shape, and mixed content is a parser error (never a guessed shape). The path
grammar carries both segments: `order.@id` and `order.#text` resolve like any
other child.

**Projection into `fields[]`** (invariant 27): the model is the structural
source; `fields[]` is the bindable view. `fields[].path` is the runtime binding
path: inside a repeat it is relative to the loop alias (`item.sku`), outside a
repeat it uses the model root (`Command.name`). Binding lookup at evaluation
time is **exact/case-sensitive** (D023, `FORMAT.md` §Evaluation semantics): the
engine has no case-insensitive fallback, so a path that differs only by case
resolves to nothing. Case-insensitivity is an **import-side correction** with
an implemented per-importer rule: **Crystal Reports** and **FastReport (FRX)**
are case-insensitive and canonicalize table/column bindings to the declared
model case (scope-aware); **Stimulsoft (MRT)** canonicalizes only when
`ScriptLanguage` is VB/Basic (`VB`, `VisualBasic`, `Basic`) and is exact for
`CSharp`, `Platform`, `JavaScript`, `Blockly`, or missing/unknown;
**SSRS/RDL**, **JasperReports/JRXML**, **BIRT** and **DevExpress/REPX**
preserve exact matching (field identifiers are case-sensitive; REPX operators
are case-insensitive but field identifiers are exact) and must not silently
map case mismatches; an ambiguous source reference stays unresolved / is an
importer error, never a guess. Binding paths may carry a 0-based numeric
segment for array element access (`table.0.column` reads element 0,
`table.1.column` element 1); binding validation accepts that form, while
`fields[].modelPath` stays the index-free model leaf (`table.column`).
`fields[].modelPath` is the absolute path in
the model of the field's `sourceId` (`order.lines.sku`), written in the
model's canonical declared names: it requires `sourceId`, resolves **exactly**
(case-sensitive — no case folding) through `children` and array `item`s, and
must end at a leaf whose kind matches the field `type` (`mixed` accepts any
type; every other kind requires the exact match). Core validation enforces
this canonical `modelPath` contract exactly (`rpt-core::validate`,
`crates/rpt-core/src/v2/validate.rs`). One model leaf may back several aliases
(`item.sku`, `line.sku`) with the same `modelPath`, and the display format may
differ per alias. An array of scalars has no named leaf: it is bound through
the repeat alias, never through `modelPath`. `modelPath` is optional and
validated only when present; a document without a model keeps its `fields[]`
semantics unchanged.

## 10. Migration (v0/v1 → v2)

In-memory, deterministic, lossless. The parity requirement is normative:
`renderToHtml(v1 file)` and `renderToHtml(migrated v2)` produce the same
output and warnings (assets resolve from the in-memory bytes carried by the
migration; see the asset row).

| v0/v1 | v2 |
|---|---|
| `bindings[i] → node.data` (fieldPath, or expr with the empty path) | `node.data = {fieldPath}` **xor** `{expr}` on the referenced value-bearing leaf (`field`, `checkbox` or `barcode`) |
| `repeats[i]` | `node.repeat = {collectionPath, alias, groups, filter}` on the referenced `repeat` node (groups/filter were already node-local) |
| `conditions[i]` | `node.condition` on the referenced `conditional` node |
| `visibilities[i]` | `node.hideWhen` (`expr: null` → `hideWhen: null`) |
| `totals[i].nodeIds[k]` | `totalId = totals[i].id` on each display node; `nodeIds` removed from the total |
| `assets[]` + `node.assetId` | `node.image = {source: "assets/<assetId>.<ext>", fit: "contain"}`; the bytes ride the session's in-memory asset map (the host materializes them as files on save/import; a missing file at render degrades with `missingAsset`) |
| `schemaVersion` "0"/"1" + implied layout | `"2"` + explicit `layout` (the v0/v1 ⇄ layout coupling is retired) |
| `$schema` absent | added by producers (informational) |
| — | `groupBy` (the early flat draft) never shipped: `groups[]` is the evaluated form (§5.5) |
| — | `dataSources[]`, `fields.description/sourceId`, `meta.version/author`, inert roles, `behavior`, `gridRef` are **never fabricated** — they appear only when a real source provides them (importers) or an author sets them |

The loss ledger (`losses[]`/`decisions[]`), evaluation semantics, totals
accumulation semantics, expression contract and page-setup semantics are
unchanged — v2 reorganizes *where* the data lives, not *what* it means.
Legacy node payloads (`runs`, `table`, `checkbox`, `barcode`, `crosstab`,
`chart`, `styleHints`, `fields.format/prompt/default/multi`) migrate 1:1.

## 11. Invariants (normative — enforced by `rpt-core::validate`)

| # | Invariant |
|---|---|
| 1 | `schemaVersion` ∈ supported set; new writes are `"2"`; `layout` ∈ {`flow`, `positioned`}, default `flow` |
| 2 | Node ids match `^[A-Za-z0-9_-]+$` and are globally unique across the document tree, group bands and table cell subtrees |
| 3 | Kind payloads: `text` carries `text` **xor** non-empty `runs`; `image` may carry `image` (source required when present); `table`/`checkbox`/`barcode`/`crosstab`/`chart` carry their def; leaf kinds carry no `children`; only `section`/`repeat`/`conditional` carry `children` |
| 4 | A value-bearing leaf (`field`, `checkbox`, `barcode`) carries at most one data source: `data` with `fieldPath` xor `expr` (never both; `expr.lang` is a supported engine — `"rhai"` for this producer); only `field` may carry `totalId`, and then no `data` |
| 5 | `totalId` references an existing `totals[].id`; a `totalId` node is `kind: "field"` and carries no `data` |
| 6 | `repeat.collectionPath`/`alias` non-empty when `repeat` is present; group entries: id pattern + unique within the repeat, `keyPath` non-empty, `sortDir` in the enum |
| 7 | `condition.fieldPath` non-empty; `equals`/`notEquals` carry a scalar `value`; `truthy`/`falsy` carry none; unknown operators are preserved and reported as warnings |
| 8 | `fields[]` paths non-empty and unique; `type` in the enum; `sourceId` (when present) resolves to a `dataSources[].id`; `format.pattern` speaks the closed token grammar; `suppressIfZero`/`reverseSign` are booleans; `prompt` non-empty when present; `default` is a scalar; `multi` is boolean |
| 9 | `dataSources[].id` non-empty (`^[A-Za-z0-9_-]+$`) and unique; `kind` non-empty |
| 10 | `pageSetup.margins` ≥ 0; `size` is a preset or `{width, height}` mm; `columns` ≥ 1 and `grid.columns` ≥ 1 (positioned-only) |
| 11 | `positioned` ⇔ every node of the tree (group bands and cell subtrees included) carries `frame` and may carry `role`/`gridRef`/`behavior`; `flow` ⇔ no `frame`, no `role`, no `gridRef`, no `behavior`, no `pageSetup.columns`, no `pageSetup.grid` |
| 12 | `gridRef`: `col ≥ 0`, `span ≥ 1`, `col + span ≤ grid.columns`; only when `pageSetup.grid` exists; `frame.x`/`frame.width` equal the µm-derived values exactly (§7) |
| 13 | `role` on sections only, positioned only, one role per section; behavioral roles never combine with inert ones on the same section |
| 14 | `behavior.overflow`/`anchor` in their enums; unknown values are preserved and reported as warnings (consumers apply defaults) |
| 15 | `image.source` is a valid relative path (§5.6 grammar, no traversal) or a `data:` URI (`image/*` media type, base64 payload); `fit` in the enum; distinct path sources are unique case-insensitively across the document (the same path may back multiple nodes); a missing asset file is a render-time degradation, never a read error |
| 16 | `runs` is non-empty; `RunStyle` is the closed subset (unknown keys are hard read errors) |
| 17 | `table.columns` non-empty and positive; `colSpan`/`rowSpan` ≥ 1; cell placement never collides or overflows; cell children are leaf kinds |
| 18 | `checkbox` def empty; `barcode.symbology` in the enum; `crosstab.agg` in the enum with the v1 measure rules; `chart.kind` in the enum, `pie` carries exactly one series, and `chart.empty: true` carries no `categoryPath`/`series` (D018 / CE6) |
| 19 | `totals[]`: id matches `^[A-Za-z0-9_-]+$` and is unique; `fieldPath` non-empty except for `count`/`rowNumber`; `scope: group` ⇔ `resetOn` present, otherwise absent |
| 20 | `hideWhen` is `null` or `{lang, source}` with a supported lang and non-empty source |
| 21 | Millimetre values are exact at the micrometre quantum (3 decimals); sub-µm precision is rejected loudly with the offending value |
| 22 | Loss ledger invariants unchanged from v1 (`occurrenceId` = sha256(catalogId+NUL+sourceRef) first 16 hex, unique; decisions self-consistent; orphans conserved; `nodeIds` hints may dangle) |
| 23 | Group bands are full nodes with global ids, repeat-box-relative frames and no `role`; groups are positioned-only |
| 28 | `styleWhen` is a non-empty ordered list of `{condition, style}` rules: each condition is `{lang, source}` with a supported lang and non-empty source (the `hideWhen` grammar), each style declares at least one property |
| 24 | `filter` carries a supported lang and a non-empty source |
| 25 | `$schema` is informational; readers ignore its value |
| 26 | `dataSources[].model` (when present): `version` is the supported contract version (1); names match the segment grammar (or `#text`); sibling names are unique; `object` ⇔ non-empty `children` and no `item`; `array` ⇔ `item` and no `children`; leaves carry neither; depth ≤ 32 (root = 1); `nullable` on leaves only; `sourcePath` non-empty when present |
| 27 | `fields[].modelPath` (when present) requires `sourceId`, resolves **exactly** (canonical declared names, case-sensitive — no case folding) in that source's model through `children`/array `item`s, and ends at a leaf (`string`/`number`/`date`/`boolean`/`mixed`) whose kind matches the field `type` (`mixed` accepts any); absent `modelPath` and absent models are legal. When the source carries `modelRef` without inline `model`, resolution is deferred to the host-materialized model (invariant 29). Evaluation-time binding lookup (`fields[].path`, node `fieldPath`) is exact/case-sensitive (D023 — no case-insensitive fallback); case-insensitive legacy formats are canonicalized by their importer at import. A binding path may carry a 0-based numeric segment for array element access (`table.0.column`); `modelPath` itself has no index segment |
| 29 | `dataSources[].modelRef` (when present) matches the model-id grammar `^[A-Za-z0-9_-]+$` (non-empty; malformed → `model.refInvalid`) and never coexists with inline `dataSources[].model` (`model.refInlineConflict`); absent both is legal. Project resolution (`model.refUnresolved` when outside a project or the model file is missing; `model.refInvalid` when the model file is unreadable, not JSON or fails invariant 26) is host-level and materializes the model inline before core validation (D021, §9.1) |

## 12. Evaluation semantics (v2 deltas only)

Everything in `docs/FORMAT.md` §Evaluation semantics still binds, verbatim:
field resolution (including exact/case-sensitive binding lookup per D023 and
the D022 root-array first-row rule), repeat iteration, unbound fields
(`field.unbound` error), `styleHints` mapping, `pageSetup` → `@page`, totals
accumulation, expression evaluation. The v2 additions:

| Construct | Rule |
|---|---|
| Binding lookup (case-sensitivity, D023) | Data-path lookup (`field` nodes, dynamic runs, conditionals, guards, expressions, formatter, totals/crosstab/chart/map paths, exporter sample data, model validation) is **exact/case-sensitive**; there is **no case-insensitive fallback** — a key or segment that differs only by case resolves to nothing. Scope convention: inside a Repeat the loop alias is the scope head (`line.sku`), outside a Repeat the model root is used (`Command.name`). Only **import** handles case-insensitivity as an import correction: Crystal Reports and FastReport (FRX) canonicalize references to the declared model case (scope-aware); Stimulsoft (MRT) canonicalizes only when `ScriptLanguage` is VB/Basic and is exact for `CSharp`/`Platform`/`JavaScript`/`Blockly`/missing; SSRS/RDL, JasperReports/JRXML, BIRT and DevExpress/REPX preserve exact matching and never silently map case mismatches; ambiguity stays unresolved / is an importer error. Pre-fix converted files with non-canonical bindings require re-import. `fields[].modelPath` is canonical and validated **exactly** by `rpt-core::validate` (invariant 27; §9.1) |
| `image` node | HTML: `<img>` + `object-fit`; PDF: real XObjects when the bytes are available (JPEG/PNG/BMP), empty value + `unsupportedImage` for undecodable media; exporters emit the reference in their target idiom. A missing asset degrades like an unbound field - empty box + `value.missing` warning, never a broken render |
| `repeat.groups[]` | The WP8 evaluator (sort, break, bands, reprints, group totals) — evaluated, not shape-only |
| `repeat.filter` | The WP11 row selection — executed by every row walker |
| Root-array path walk (D022) | A data-root walk over a root array with a non-numeric segment reads element 0 (`root.column` → `data[root][0][column]`); a non-negative numeric segment is a 0-based element index (`root.0.column` = element 0, `root.1.column` = element 1; out-of-range/empty stays unbound); an empty array or missing key stays unbound (`value.missing` / `value.required`); key lookup is exact/case-sensitive (D023); Repeat aliases and row-relative resolution are unchanged. Full rule: `FORMAT.md` §Evaluation semantics |
| `behavior` | Defaults = v1 semantics; unknown values → defaults + warning, never a failure |
| `gridRef` | No evaluation semantics at all — it is checked metadata about `frame`; consumers may ignore it beyond validation |
| Inert roles | No evaluation semantics; consumers may use them for labels/outlines only |

## 13. AI conventions (normative for MCP tooling)

- **`create_report` defaults**: `layout: "positioned"`, A4 portrait, margins
  20 mm, `grid.columns: 12`, empty registries. Deterministic geometry makes
  render-and-reflect converge in fewer iterations; `flow` remains available
  for prose-like documents.
- **Semantic ids**: producers and agents name nodes for intent
  (`invoice-title`, `line-qty`), never positional noise (`node-1a`). Renames
  keep the old id as `label` when the intent survives. Duplicates mint
  readable ids (`x-copy`, `x-2`) — never reuse an id that still exists.
- **`notes` is the agent-to-agent channel**: constraints that survive
  round-trips ("do not reorder", "keep with next row group") live there, not
  in commit messages.
- **Direct LLM file editing** is a v2 design goal *for `.rpts`*: the JSON is
  self-describing (`$schema` + schema + labels + invariants). The `.rptz`
  container is machine-first: agents edit through MCP (unpack → ops → pack) —
  the explicit boundary documented in `rptz.md` §9.
- **Actionable validation**: `validate_report` returns structured findings —
  hard errors and degradation warnings — each with the node id, a JSON path,
  the expected and actual values where applicable, and a fix hint. Grid
  coherence failures include the computed expected `frame.x`/`frame.width`;
  sub-µm precision failures include the offending value; unknown enum values
  are warnings, never silent.
- **Semantic view** (served live by the MCP server at
  `reports://{id}/semantic-view`, never stored in the file): report id and
  form (file/container/sealed), layout, page geometry and grid, then the
  outline — one entry per node with `id`, `kind`, `label`, `role`,
  `frame`/`gridRef` (positioned), data references (`fieldPath`/`expr`/
  `totalId`), `hideWhen` presence, repeat collection/alias/groups/filters,
  condition summary, image source form (path or embedded), and children
  (depth-limited). Plus the `totals[]`, `dataSources[]` (with the depth-limited
  `model` shape summary) and ledger counters.
  The shape is stable and machine-parseable; it is a projection, never a
  second source of truth.
- **Grid is the authoring surface for agents**: patch `gridRef` and let the
  tooling recompute `frame` (precedence rule, §7). Direct file editing must
  keep both coherent (validate enforces it with expected values).

## Changelog

- **v2 (this document)** — semantic reshape: inline registries (`data`,
  `repeat` with `groups[]`/`filter`, `condition`, `hideWhen`, `totalId`),
  `label`/`notes`, `meta.version/author/importer`, extended roles,
  `pageSetup.grid` + `gridRef` (µm-coherent), `behavior`, `kind: "image"` with
  hybrid sources (relative path or `data:` URI, naming rules, `label` trace),
  declarative `dataSources[]`, `fields.description/sourceId`, `schemaVersion`
  decoupled from `layout`. Readers accept `"0"`/`"1"` via in-memory migration;
  producers write `"2"` only. Decision records: D015 (v2 + MCP), D016
  (`.rptz`). Spec + schema land before implementation (repo rule).
- **v2 completion (2026-11-08, before implementation)** — the first draft
  (2026-11-05) predated WP6–WP12; this revision carries every closed D014
  capability into v2: visibility (`hideWhen`), filters, the WP8 evaluated
  `groups[]` (the flat `groupBy` draft is withdrawn), runs, tables,
  checkbox/barcode/crosstab/chart, `fields.format/prompt/default/multi`,
  `meta.importer`, the hybrid asset model with naming rules, `$schema`,
  `fit: contain|cover|fill`, the reportset layout (file / container / sealed,
  §2.1), actionable validation and the semantic-view contract. No
  implementation shipped against the draft; no compatibility concern.
- **Additive: neutral data model specified (D019 / DM1)** — optional
  `dataSources[].model` (`version` + `root` of `{name, kind, label?,
  description?, nullable?, sourcePath?, children?, item?}`; closed `kind` set
  `object | array | string | number | date | boolean | mixed`) and optional
  `fields[].modelPath`. The model is inert (D006/D010 unchanged) and the
  `fields[]` projection keeps its semantics; documents without a model are
  unchanged. Same `schemaVersion`: old readers ignore both keys. Invariants
  26-27; §9.1.
- **Additive: explicit empty chart (D018 / CE6)** - optional
  `chart.empty: boolean`. `true` marks a source chart placement with no
  definition: `categoryPath` and `series` are empty, the runtime draws the bare
  axes and warns `chart.empty`, and the importers emit a typed
  `decode.chart-empty` diagnostic. Same `schemaVersion`; old readers reject the
  key (`additionalProperties: false`) and the explicit state never hides a
  construct outside the closed shape (those keep their `Open` row). Invariant
  18; §5.8.
- **Additive: project model reference (D021)** - optional
  `dataSources[].modelRef` (model id, `^[A-Za-z0-9_-]+$`), mutually exclusive
  with inline `dataSources[].model` (`model.refInlineConflict`); host-level
  project resolution yields `model.refUnresolved` / `model.refInvalid` and
  materializes the model inline before validation. Same `schemaVersion`; old
  readers ignore the key. Invariant 29; §9.1.
