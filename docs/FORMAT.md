# rpt-studio template format (`.rpts`)

The rpt-studio template format is the open, engine-agnostic file that holds a designed report: plain JSON, diffable in git, readable by any tool. It has three first-class consumers:

| Consumer | Role |
|----------|------|
| Designer | Edits and saves the file in the workspace |
| Exporters | Read it to emit Handlebars / Razor / Liquid / Vue sources |
| Runtime | Evaluates it against data in the client to render HTML/PDF ([RUNTIME.md](RUNTIME.md)) |

> **The v2 spec lives in [`docs/formats/`](formats/).** This document is the
> normative archive of `schemaVersion` `"0"`/`"1"` and remains the shared
> evaluation contract for every consumer; it is no longer extended. The
> semantic reshape (`"2"`, D015) and the sealed container `.rptz` (D016) are
> specified in [`formats/rpts-v2.md`](formats/rpts-v2.md),
> [`formats/ir-schema-v2.json`](formats/ir-schema-v2.json) and
> [`formats/rptz.md`](formats/rptz.md); those documents amend, never
> contradict, the semantics below.

## File identity

- Extension: **`.rpts`** — the canonical name, for workspace projects (`report.rpts`) and distributed template artifacts (`template.rpts`). Analogues: `.rdl`, `.mrt`, `.frx`.
- The pre-rename workspace name `report.rptstudio.json` is still accepted on load (same schema, same format); saving always writes `.rpts`. 
- Encoding: UTF-8, single JSON object, `additionalProperties: false` at every level.

## Versioning

- `schemaVersion` (string) is the **only** version field. Current values: `"0"` (flow IR) and `"1"` (positioned IR).
- **Breaking change** (rename, remove, or reshape anything readers rely on) → bump `schemaVersion`.
- **Additive change** (new optional property, new enum value) → same version; readers must tolerate unknown optional properties and unknown enum values gracefully.
- **D018 (2026-11-18):** tolerating an unknown *optional property* stays; an unknown *enum value* or an unsupported construct is a typed diagnostic (error or warning), never a silent degradation. The strict surface landed in CE5 (see [RUNTIME.md](RUNTIME.md#diagnostic-codes-d018--ce5)).
- **Unknown properties on save (D020 / WP40).** A v2 reader reports each unknown optional property as a `property.unknown` warning. The canonical writer emits the closed v2 shape, so saving would drop those properties. The designer therefore asks for an explicit confirmation (the count and the paths) before the first save of such a document; the acceptance is per document and the next reload re-checks the file. There is no silent loss and no "preserve unknown JSON" side channel.
- Readers **must refuse** files whose `schemaVersion` is newer than the one they support — fail loudly, never guess.
- `"1"` is the **positioned layout** version (see the next section): a `"1"` file is always `document.layout = "positioned"` with a `frame` on every node; flow documents stay `"0"`. A `"0"` reader rejects `"1"` files (their frames would be silently dropped by serde — that silence is exactly what the bump prevents).

## Normative syntax

The JSON shape is normatively defined by [`docs/ir-schema.json`](ir-schema.json). This document does not duplicate it; it defines identity, compatibility, and semantics.

## Producer contract (importers)

An importer produces a `.rpts` document. The invariants below are **normative** and enforced by `rpt-core::ProjectIr::validate` (Rust) — the executable spec lives in `crates/rpt-core/src/lib.rs` (per-invariant unit tests) and `crates/rpt-import-core/tests/format_conformance.rs` (import scenarios; the local real-report sample joins the suite when present). Every import self-checks: a non-conformant result is reported as a decode note, never shipped silently.

Invariants every consumer may rely on without re-checking:

| # | Invariant |
|---|-----------|
| 1 | `schemaVersion` is `"0"` (flow) or `"1"` (positioned); the layout and the version always agree (rules below) |
| 2 | Node ids match `^[A-Za-z0-9_-]+$` and are **globally unique** across the document tree |
| 3 | `text` nodes always carry their `text` |
| 4 | Every `bindings` entry references an **existing** `field` node and carries exactly one data source: a non-empty `fieldPath`, or a script `expr` with an **empty** `fieldPath` (never both — `rpt-core::validate` rejects the fallback path next to a script) |
| 5 | Every `repeats` entry references an **existing** `repeat` node with non-empty `collectionPath` and `alias` |
| 6 | Every `conditions` entry references an **existing** `conditional` node with a non-empty `fieldPath`; `equals`/`notEquals` carry a scalar `value` (string/number/boolean), `truthy`/`falsy` carry none |
| 7 | `fields[]` paths are non-empty and **unique**; `type` is one of the schema enum values |
| 8 | `pageSetup.margins` values are ≥ 0; `size` is a preset or `{width, height}` in mm |
| 9 | Every `losses[]` entry has non-empty `catalogId`/`sourceRef`/`occurrenceId`; `occurrenceId` equals the first 16 hex chars of sha256(`catalogId` + NUL + `sourceRef`) and is **unique** within the file; `status` is `open` or `outOfScope` |
| 10 | `decisions[]` entries are self-consistent (`occurrenceId`, `catalogId`, `sourceRef` non-empty). They may reference occurrences no longer present in `losses[]` (orphans are conserved, never pruned) |
| 11 | `document.layout` is `flow` or `positioned` (default `flow`). A `positioned` document is `schemaVersion: "1"` and **every** node carries a `frame`; a `flow` document is `schemaVersion: "0"` and carries **no** `frame` and no `role` |
| 12 | `pageSetup.columns` (when present) is ≥ 1; it is interpreted by the positioned paginator and never baked into node `x` |
| 13 | Every `totals[]` entry has a unique non-empty `id` matching the node-id pattern; every `nodeIds` entry references an existing `field` node, no node appears in two totals, and a display node carries no `bindings` entry; `fieldPath` is empty only for `count`/`rowNumber`; `scope` is `report`/`group`/`page`; `resetOn` is present only for `group` scope |
| 14 | Every `visibilities[]` entry references an **existing** node (any kind) and appears at most once per node; `expr`, when present, is a `rhai` script with non-empty source; `expr: null` is the **unresolved-guard** marker (hidden, ledger keeps the `Open` row) — a node absent from the registry is always visible |
| 15 | Every `repeats[].groups[]` entry (WP8) has a unique non-empty `id` matching the node-id pattern and a non-empty `keyPath`; `header`/`footer`, when present, are `section` nodes whose subtrees carry frames, no roles, and **globally unique** node ids (they join the document's id set); groups are **positioned-only** (a flow document carrying them fails validation, like frames/roles/columns) |
| 16 | Rich runs (`node.runs`, WP9/PR2) appear on `text` nodes only, and a text node carries **exactly one** of `text` / `runs` (never both, never empty runs). A run is **literal xor dynamic**: non-empty `text`, or exactly one of `fieldPath`/`expr` with no literal fallback; the `"\n"` break marker is the non-empty literal exception and carries no binding. A `paragraph` object starts a paragraph (never on a break marker) with exactly one line-spacing kind and no empty object |
| 17 | `assets[]` (WP9) entries have unique non-empty ids matching the node-id pattern, an `image/*` `mediaType` (anything else stays an `Open` ledger row at import) and decodable, non-empty base64; every image node's `assetId` resolves to one of them — an image node **without** `assetId` is legal (a placement whose bytes the source does not carry) |
| 18 | The table grid (`node.table`, WP9) has non-empty positive `columns` and non-empty rows; each row has at least one cell, `colSpan`/`rowSpan` ≥ 1, and cells auto-place at the first free column of their row — a span that overflows the declared columns or collides with another cell fails validation |
| 19 | `node.checkbox` (WP10) appears on `checkbox` nodes only, and every `checkbox` node carries it (the closed, empty-by-design def) |
| 20 | A `checkbox` node's boolean value resolves through the `bindings` registry exactly like a field (invariant 4 applies: one data source, `fieldPath` or `expr` — a checkbox is a valid binding target); there is no static `checked` state and no display format |
| 21 | `node.barcode` (WP10) appears on `barcode` nodes only, and every `barcode` node carries it; `symbology` is one of the closed set `code128 \| code39 \| ean13 \| qr` — an out-of-set source symbology is an `Open` ledger row at import, the set never widens silently |
| 22 | A `barcode` node's value resolves through the `bindings` registry exactly like a field (invariant 4 applies: one data source, `fieldPath` or `expr` — a barcode is a valid binding target); the value is text (strings as-is, numbers through the fields' `String()` conversion), the symbol itself is never stored |
| 23 | `node.crosstab` (WP10) appears on `crosstab` nodes only, and every `crosstab` node carries it; the def carries a non-empty `rowKeyPath` and `colKeyPath`, and an `agg` from the finalizable `TotalKind` values — a **value** aggregation requires a non-empty `measurePath` (the row-counting `count`/`countDistinct` may leave it empty); `runningValue`/`rowNumber`/unknown kinds never finalize a cell and fail validation |
| 24 | A `crosstab` node's matrix aggregates at render time over the row source (the repeat its measure path names — exact alias first, then exact collection head, case-sensitive per D023 — else the primary repeat); the matrix is never stored on the node, and a row×column combination never observed renders the empty cell (never a zero); `suppressEmptyRows`/`suppressEmptyColumns` (WP10) drop the rows/columns whose every cell finalized without a value, after finalize — a key with at least one valued cell always stays |
| 25 | `node.chart` (WP10) appears on `chart` nodes only, and every `chart` node carries it; `kind` is one of the closed set `bar \| line \| pie`; with `empty: false` (the default) `categoryPath` is non-empty, `series` is non-empty, every series `path` is non-empty and every series `agg` is a finalizable `TotalKind` - `runningValue`/`rowNumber`/unknown kinds never finalize a point and fail validation; with `empty: true` (D018 / CE6) `categoryPath` and `series` are empty and the node is the explicit empty chart |
| 26 | A `pie` chart carries exactly one series (a pie renders one ring — a multi-series pie is rejected instead of silently dropping series); `bar`/`line` carry one or more series. The points aggregate at render time over the row source (the repeat the category path names — exact alias first, then exact collection head, case-sensitive per D023 — else the primary repeat) and are never stored on the node; a category a series never observed renders the gap, never an invented zero |
| 27 | `repeats[].filter` (WP11) is a `rhai` script with non-empty source — the lowered record selection (truthy keeps the row). An unlowered source selection is never written here: the ledger keeps the `Open` row with the payload and the repeat renders the full collection |

### Positioned layout (`schemaVersion "1"`, EXECUTIVE-PLAN §3.1 / WP3)

`document.layout` selects how the document is placed:

- **`flow`** (`"0"`): today's behaviour — content flows; Paged.js chunks it for the
  preview; hand-written reports stay flow until the author places a frame.
- **`positioned`** (`"1"`): every node carries a `frame: { x, y, width, height }`.
  Imports of banded sources produce positioned documents.

Rules (normative; enforced by `rpt-core::validate` for the structural ones):

- **Frame origin** = the parent's content box (section, repeat row, conditional). The
  root node's frame is relative to the page content box (page size minus margins).
  `x`/`y` are **signed** millimetres (`x`/`y` may be negative — overlap and
  out-of-band art are real coordinates, not losses). `width`/`height` are `mm` (≥ 0).
- **Overlap is allowed.** z-order is sibling order; nothing reflows `x`/`y`.
- **Section height** comes from the source band height. When the source has none,
  the producer writes `max(y + height)` of the children — a determined value, not a
  loss. The runtime never re-measures positioned containers unless the node
  carries `canGrow` (§Layout behavior tokens).
- **Columns**: `pageSetup.columns` is interpreted by the paginator. Frames stay
  column-relative; an importer never bakes the column index into `x`.
- **Page geometry is millimetres.** A preset name is written only when the source
  size matches the preset **in the given orientation** within 0.5 mm on both
  dimensions; otherwise the exact custom size in mm (3 decimals) is written. No snap.
- **Unit conversion** lives in one module (`rpt-core::units`): integer arithmetic up
  to the micrometre, then mm at 3 decimals. Factors: twip `·25400/1440` µm, inch
  `·25400`, hundredth of an inch `·254`, px @96 dpi `·25400/96`, px @72 dpi
  `·25400/72`, cm `·10000`. RDL/BIRT sizes use the unit declared in the XML.
- **Roles**: a section may carry `role: "pageHeader"` or `"pageFooter"`. The
  positioned paginator stamps them on **every** page: the header at the top of the
  content box, the footer at the bottom; body content flows between them. `role` has
  no meaning in flow documents.
- **Positioned pagination belongs to the runtime** (HTML and PDF): page box = size
  minus margins; body content stacks in sibling order (placement `y` shifts within
  the stack, so overlap keeps working); a `repeat` row's stride is the repeat's
  `frame.height`; a row or node that does not fit moves whole to the next page.
  A body-level repeat **with groups** sorts its rows by the group keys and breaks
  at key change (§Groups). Columns fill down-then-across. **Paged.js stays the
  chunker of flow documents only** — there is no "Paged.js on absolute" spike.
- The designer is not a banded designer (D003): the toolbox inserts the same blocks;
  on a positioned document dragging/precision-editing updates `frame`. Groups stay a
  repeat property (WP8 — §Groups).

### Groups (`repeats[].groups[]`, D014 / WP8)

`groups[]` is the additive group registry on a `Repeat` definition: one entry per
group level, **ordered = nesting order** (outermost first). The positioned
paginator executes it; a flow document carrying groups fails validation (only the
positioned paginator can break on key change — a flow document switches layout
instead).

```jsonc
{
  "id": "byRegion",            // ^[A-Za-z0-9_-]+$, unique within the repeat
  "keyPath": "OrderLines.Region", // row-relative (same head rules as totals)
  "period": "month",           // optional day | week | month | quarter | year (PR5)
  "sortDir": "asc",            // asc | desc | none — the row ordering per level
  "repeatHeader": true,        // re-print the header on continuation pages
  "header": { ... },           // optional band section (repeat-box-relative frame)
  "footer": { ... }            // optional band section
}
```

**Period bucketing (PR5).** `period` is the closed Crystal `DateCondition`
subset `day | week | month | quarter | year`. Before sorting and breaking, the
paginator buckets the key value to the **period start date** and uses that
bucket as the key:

| period | bucket |
|---|---|
| `day` | the date itself |
| `week` | the week start, **Sunday** (Crystal's default first day of week; no locale database is consulted) |
| `month` | the first of the month |
| `quarter` | the first day of the calendar quarter (Jan/Apr/Jul/Oct 1) |
| `year` | Jan 1 |

The value must be an ISO date string (`YYYY-MM-DD`, optionally followed by `T…`
or a space and a time). Dates are **timezone-free**: only the date component is
read, so a value never shifts across a timezone boundary. A missing value stays
`null` (its own group). The importer validates the source field's declared type
and fails the import (`import.group-period`) when a period group keys a
non-date field; at render time a non-date value keeps the raw key and warns
`group.period` (never a guessed bucket). The designer's data view mirrors the
same bucket function, and exporters declare `data-group-period="…"` on the group
wrapper so the host's group walker buckets identically.

**Row ordering.** Before breaking, the positioned paginator **stable-sorts** the
row source by the group keys (outer key first, then inner). `sortDir` per level:
`asc` (default) orders ascending, `desc` reverses, `none` keeps the data order
(Crystal "in original order"); an unknown value degrades like `none`. Numbers
compare on exact `Decimal`, strings lexicographically, `null` orders first.

**Pagination options (D018 / CE3).** Every option is additive on the group def
and executed by the positioned paginator:

| key | rule |
|---|---|
| `keepTogether` | the whole group instance stays on one page where it fits (header + rows + footer measured); a group taller than the page body still splits — a row never splits |
| `visibleGroupsPerPage` | at most N instances of this level per page; the next instance starts a new page (absent = unlimited; `0` is invalid) |
| `startNewPage` | every instance starts on a new page (the first instance included) |
| `union` | `none` (default), `withFirstDetail` (the header keeps with the first row — the default keep-with-next rule, now explicit) or `onEveryPage` (the header reprints on every page the group spans, like `repeatHeader`) |
| `minHeightToStartNewPage` | the minimum remaining page body (mm) required to open the instance here; less space starts a new page (Jasper `minHeightToStartNewPage`) |
| `resetPageNumber` | the **displayed** page number restarts at each instance (`{page}`/`page_number()` read the reset cursor; the physical page count and `{pages}` stay unchanged) |

Exporters declare the static options on the group wrapper
(`data-rs-group-options` attributes; `startNewPage` also emits the CSS
`break-before: page` equivalent); the host group walker applies them. The
importers map the Crystal `GroupAreaFormat` (keep-together,
visible-groups-per-page, repeat-header, area `newPageBefore`), the Jasper group
flags (`isStartNewPage`, `isResetPageNumber`, `minHeightToStartNewPage`,
`isReprintHeaderOnEachPage`), the RDL tablix member flags (`PageBreak`/
`BreakLocation`, `KeepTogether`, `RepeatOnNewPage`) and the DevExpress
`GroupUnion`/`KeepTogether`/`StartNewPage`. An unknown union value fails the
import with a structured error — never a silent fallback.

**Break semantics.** The walk breaks when a level's key changes between
consecutive rows (same key = same group instance; a missing key is `null` — two
rows without the key belong to the same group):

- A group **opens** when its key changes (or the document starts): the `header`
  band prints, with the group's **first row** active as the loop scope (a field
  in the header shows the group's key value). The header keeps with next: when
  header + first row do not fit, both move to the next page.
- A group **closes** when its key changes or the rows end: the `footer` band
  prints, with the group's **last row** active. Closing groups print
  innermost-first; opening groups print outermost-first (nesting order).
- A **page break inside a group** re-prints the open groups' headers at the top
  of the continuation page (outermost first) when `repeatHeader` is true (the
  default); `repeatHeader: false` prints the header only at group start. A row
  taller than the page body cannot share a page with the re-printed headers —
  the headers stay on the previous page and the row continues (a row never
  splits).
- Band frames are relative to the **repeat content box** (the row-box origin);
  bands are sections with full subtrees (ids, bindings, guards) but never live in
  `document`. Bands participate in the visibility contract like any node.
- Nested repeats with groups do **not** execute them (groups break at body level
  only): a structured `groups.unsupported` error fails the render — the bands never
  print, never silently grouped.

**Consumers.**

| Consumer | Behaviour |
|----------|-----------|
| Runtime (HTML + PDF) | The positioned paginator sorts, breaks and prints the bands (above); group-scope totals resolve per instance (§Totals) |
| Designer preview | The data view runs the same walk (TS mirror of the paginator); the design view shows the template intent (bands at the boundaries, rows flat, no guard/total evaluation) |
| Exporters | The bands emit inside the row template wrapped in the target's group-start/end construct around an **engine call** (the group id): Handlebars `{{#if (rs-group-start "id")}}` / `{{#if (rs-group-end "id")}}`, Razor `@if (Model.GroupStarts["id"])` / `GroupEnds`, Liquid `{% if groupStarts["id"] %}` / `groupEnds`, Vue `<template v-if="groupStarts['id']">` / `groupEnds` — the host computes the per-row booleans with the same break rules; the key expression never appears as break logic |

### Conditional styles (`node.styleWhen[]`, PR5)

`styleWhen` is the closed **conditional-style** construct on any node: an
ordered list of `{ condition, style }` rules. The **first** rule whose
condition evaluates truthy overlays its `style` on the node's static
`styleHints`; when no rule matches the static style is the whole style. The
overlay is per property: a rule that sets only `background` keeps the base
font, borders and alignment; border sides merge field by field.

```jsonc
{
  "id": "amount",
  "kind": "field",
  "data": { "fieldPath": "item.amount" },
  "styleHints": { "color": "#111111" },
  "styleWhen": [
    { "condition": { "lang": "rhai", "source": "field(\"item.amount\") > 10" },
      "style": { "background": "#ff0000" } },
    { "condition": { "lang": "rhai", "source": "true" },
      "style": { "background": "#00ff00" } }
  ]
}
```

- **Condition grammar.** Same as `hideWhen` (§5.3): a Rhai expression evaluated
  at the node's placement with the active loop scopes and print state. The
  importer lowers the source formula and validates it on the engine; an
  unknown engine is a validation warning and the runtime skips the rule with
  `styleWhen.failed`.
- **Failure semantics.** A rule whose script fails is skipped with a
  `styleWhen.failed` warning and the **next** rule is tried; the base style
  remains when no rule matches. A source formula that does not lower keeps its
  `loss.style.conditional` `Open` row with the source payload and no rule is
  written — the base style applies unconditionally, and the ledger says why.
- **Consumers.** The runtime evaluates the rules at each placement in HTML and
  PDF (the same engine as every script binding); the designer's data view runs
  the same first-match overlay; the exporters emit the target's engine call
  (`{{rs-style-when 'id'}}`, `@(Model.StyleWhen["id"])`,
  `{{ styleWhen["id"] }}`, `{{ styleWhen['id'] }}`) appended to the node's
  `style` attribute. The host fills the map with the first matching rule's CSS
  declarations — the rule scripts never appear in the template.
- **Importer coverage (Crystal).** `Display_String` is a value-level condition
  and lowers to the field node's data expression; `Back_Color`/
  `Section_Back_Color`/`Background_Color`, `Font_Color` and `Fore_Color`
  lower when their formula is the closed literal-color shape
  (`crNoColor`, a `cr*` constant, `Color(r, g, b)`, or an `IF … THEN … ELSE …`
  over two of those). `Fore_Color` paints only borders that already exist (a
  color on a border-less object has no visible effect and never invents a
  border). Everything else keeps its row. `Graphic_Location` on a picture is the
  documented **data-less placement** (`docs/LOSS-MAP.md` §19): the placement
  stays, static bytes are ignored, the runtime renders the empty box + warning,
  and no `loss.kind.image` row is emitted.

### Filters (`repeats[].filter`, D014 / WP11)

`filter` is the additive **row-selection** registry on a `Repeat` definition:
the lowered Rhai script of the source record selection. A row stays in the
repeat's row source where the script evaluates **truthy** (the source
condition is the keep condition — no IR-side negation). Absence = no filter.

```jsonc
"repeats": [{
  "nodeId": "detail",
  "collectionPath": "OrderLines",
  "alias": "orderlines",
  "filter": {
    "lang": "rhai",
    "source": "field(\"OrderLines.Amount\") > 0"
  }
}]
```

- **One filter per repeat.** The source constructs that lower here: Crystal
  `RecordSelectionFormula` (Crystal dialect), JRXML `<filterExpression>` (Java
  dialect), MRT/FRX data band `Filter` (the `.NET` dialect). A formula that
  does not lower keeps the `loss.filter.expression` `Open` row with the
  source as payload — the repeat renders the **full collection** (the ledger
  says so; nothing is silently selected or dropped).
- **Evaluation.** The script runs per **source row** with the loop scope
  (`alias` → row) active; the cursor's record counters read the **source**
  position (reading-time semantics: record selection happens while the source
  is read, before placement — `record_number()` is the row's source index, and
  `Previous`/`Next` read the source neighbours). Totals never resolve inside a
  selection (`total()` reads no value — the selection runs before the buckets).
- **Selection is the row source.** Every consumer that walks the repeat's rows
  walks the **selected** rows: the positioned paginator (grouping sorts the
  selected rows before breaking, page/group buckets feed from placed rows), the
  flow chunker (HTML + PDF), the report-scope totals, and the crosstab/chart
  row-source walks. A selection that removes every row renders nothing (the
  collection existed — no warning).
- **Failure is fail-safe.** A script that cannot be evaluated for a row drops
  a structured `filter.failed` error — content the
  source may have selected out never shows silently. (A missing field is
  `null`, i.e. falsy — a clean selection, not a failure.)
- **Consumers.**

| Consumer | Behaviour |
|----------|-----------|
| Runtime (HTML + PDF) | Applies the filter to the repeat's row source in the positioned paginator and the flow chunker (both surfaces); totals and crosstab/chart walks read the selected rows; `filter.failed` is the structured error code |
| Designer preview | The data view filters the rows through the same expression engine (`evalExpr`, no TS mirror); the design view shows the template intent (every row) |
| Exporters | The row content emits inside the target's if-construct around an **engine call** by repeat id — never the source formula: Handlebars `{{#if (rs-filter "id")}}`, Razor `@if (Model.Filters["id"])`, Liquid `{% if filters["id"] %}`, Vue `<template v-if="filters['id']">`; the host computes the per-row booleans with the same selection rules |

### Variables (`variables[]`, D018 / CE3)

`variables[]` is the top-level registry of named, executable values. Unlike a
usage-time macro, every declaration is **state**: it executes per its instance
scope whether or not a node displays it.

```jsonc
{
  "id": "net-total",             // ^[A-Za-z0-9_-]+$, unique across variables[]
  "name": "NetTotal",            // source name (informational, non-empty)
  "expr": { "lang": "rhai", "source": "field(\"item.qty\") * 2" },
  "scope": "report",             // report | group | row
  "initial": 0,                  // optional fallback when the script fails
  "resetOn": "OrderLines.Region" // group: a groups[].keyPath; row: a repeat alias
}
```

- **Usages are engine calls.** A source variable reference lowers to
  `variable("id")` — the definition stays the single evaluation point; the
  exported template never carries the inlined source text.
- **Scopes.** `report` evaluates once per render, before the first placement.
  `group` evaluates per group instance and invalidates when the `resetOn`
  group key opens. `row` evaluates per placed row of the repeat whose alias (or
  collection head) `resetOn` names.
- **Dependency discovery.** Evaluating a variable records the `variable("id")`
  requests it made; an unresolved dependency is evaluated first and the script
  re-runs (bounded by the definition count). A cycle leaves the edge without a
  value and raises one `variableFailed` warning.
- **Unused definitions execute.** The completeness pass evaluates every
  definition whose instance is active — a definition is never carried without
  running.
- **Failure is typed.** A failed script raises `variableFailed` and the value
  stays absent (or the declared `initial`); nothing is invented.
- **Importers.** MRT `<Variables>`, Jasper `<variable>` without `calculation`
  and RDL `<Variables>` become report-scope definitions; aggregate Jasper
  variables keep lowering into `totals[]`. A definition whose expression
  cannot lower fails the import loudly.

### Runs (`node.runs[]`, D014 / WP9, PR2)

A `text` node carries **either** the plain `text` string **or** `runs[]` — the
run tree is the content shape (invariant 16). One entry per run:

```jsonc
{
  "text": "Total: ",     // literal content; exactly "\n" marks the break
  "style": {             // optional per-run overrides — the closed grammar
    "fontFamily": "Arial",
    "fontSize": 11,      // pt
    "bold": true,
    "italic": true,
    "underline": true,
    "strike": true,
    "color": "#C00000",
    "letterSpacing": 0.3 // mm (negative allowed)
  },
  "paragraph": {         // optional: starts a paragraph at this run
    "lineSpacing": { "multiple": 1.5 },   // or { "exact": 6 } (mm pitch)
    "indent": { "left": 4, "right": 0, "firstLine": -2 }  // mm, signed first
  }
}
```

```jsonc
// Inline dynamic runs keep the flow: no `text`, exactly one binding.
{ "fieldPath": "order.total", "style": { "bold": true } }
{ "expr": { "lang": "rhai", "source": "field(\"order.qty\") * 2.0" } }
```

- **A run is literal xor dynamic (PR2).** `text` carries the content, or the
  run carries exactly one of `fieldPath` (a data path resolved loop-alias-first
  like a field node) or `expr` (the lowered Rhai binding, evaluated with the
  same cursor). The dynamic value renders **in the run's slot**: the literal
  runs and the value keep the paragraph flow — never an absolute-frame
  flatten. A missing value renders empty (with the field node's
  `value.missing`/`value.required` diagnostics); a failed script is a
  structured `expr.failed` error. A dynamic run carries no literal fallback.
- **`RunStyle` is a closed struct** (the per-run subset of §Node style — no
  box properties): `fontFamily`, `fontSize` (pt), `bold`, `italic`, `underline`,
  `strike`, `color`, `letterSpacing` (mm). A hand-written deserializer rejects
  unknown keys — the map-era sink never returns through runs.
- **`"\n"` as a run's text is the break marker**: `<br>` in HTML, a hard line
  break in the PDF. The marker starts no paragraph and carries no binding.
- **Paragraph attributes (PR2).** `paragraph` rides the first run of a
  paragraph (the first run of the list or the first run after a `"\n"`):
  `lineSpacing` is exactly one of `multiple` (a positive ratio of the natural
  line height) or `exact` (a positive mm pitch); `indent` is `left`/`right`
  (mm ≥ 0) and `firstLine` (signed mm — negative is a hanging indent). An
  empty `paragraph` object, both spacing kinds, or a paragraph on a break
  marker fails validation.
- **Consumers.** The runtime renders runs in flow and positioned HTML and in
  the PDF (the face switches per run; the paragraph line pitch and indents
  apply to the line boxes); the designer preview emits the same spans and
  resolves the same values; the four exporters inline the same HTML
  (`rpt-export-core::css::runs_to_html`) and emit the target's engine call for
  each dynamic run keyed by `<textNodeId>#<runIndex>` (`rs-run` / `Model.Runs`
  / `runs` map): the host resolves the run with the same field/expr rules, never
  a placeholder. Paragraphs render as block `<span class="rs-paragraph">`
  wrappers (`line-height`, margins, `text-indent`); documents without
  paragraph attributes keep the historical `<br>` flow byte for byte.

### Images (`node.kind: "image"`, D014 / WP9)

An image node is a **placement**; the bytes live in the additive `assets[]`
registry on the file:

```jsonc
{
  "id": "logo",
  "kind": "image",
  "assetId": "img-001122334455",   // resolves into assets[] (invariant 17)
  "frame": { "x": 0, "y": 0, "width": 30, "height": 12 }  // positioned docs
}
```

- `assets[]`: `{ id, mediaType, dataBase64 }`. Ids match the node-id pattern
  and are unique; `mediaType` is `image/*` only — a non-image payload keeps its
  `Open` row at import (the sha256 of the bytes is the payload, **never
  the base64**); base64 must decode. The same picture in two placements shares
  one asset: importers key assets by sha256 (`img-<12hex>`).
- **A placement without a source is legal** (an image node with no `assetId`/`source`): the
  source does not carry the bytes (a classpath reference, a URL, a runtime
  field) — the runtime keeps the placement as an empty box and warns
  `value.missing` (D018 / CE5), and **no ledger row** exists for the placement
  itself. A **declared** source that cannot be resolved is an `image.asset`
  error.
- **Consumers.** The runtime embeds the media inline as a data URI in HTML
  (`<img class="rs-image" data-node-id="…" src="data:<mediaType>;base64,…">`)
  and embeds real bytes in the PDF as image XObjects: JPEG passes through
  verbatim with `/DCTDecode`, PNG decodes to raw samples (alpha → `/SMask`),
  BMP (incl. bare DIBs) decodes — anything else fails the PDF with an
  `image.encoding` error (the HTML surface still renders it). The designer canvas
  renders the box (mirror); the four exporters embed the **data URI inline**
  from `assets[]` so a static template stays self-contained.
- Crop and sizing (fit/clip) stay outside the shape: `Open` rows
  (`loss.kind.image`) where the source carries them. A runtime graphic-swap
  formula (`Graphic_Location` / `location_formula`) is a **data-less
  placement**: the static bytes are ignored, the placement keeps its empty box
  + warning, and no ledger row is emitted for it.

**v2 hybrid source and data-bound images (D018 / CE3).** The v2 node carries
`image.source` — a reportset-relative path or an embedded `data:` URI — or
`image.path`, a **data-bound** source: the per-row value at that path is a
`data:` URI, base64 text or raw image bytes, and the runtime sniffs the media
type (a Crystal blob field lowers this way). Exactly one of `source`/`path` is
present (validate rejects both/neither). The runtime resolves a data-bound
image per placement in HTML and embeds the decoded bytes in PDF; a value that
is not a renderable image warns `imageDataFailed` and the box renders empty.

**Designer asset pipeline (D020 / WP33).** The Image picker copies the chosen
file into the reportset as `assets/<slug>-<hash8>.<ext>` (POSIX relative path;
`hash8` is the first eight hex digits of the sha256, so identical bytes dedupe
to one file). PNG, JPEG, GIF, WebP, BMP and SVG are accepted up to 20 MiB; the
file form promotes to the container form first, and the sealed form repacks on
save. `image.source` stays free-form (a manual path or a `data:` URI is always
legal). GIF, WebP and SVG render in HTML but not in PDF (`image.encoding`);
a referenced file that is missing from the reportset is `asset.missing` in
Problems, and the designer keeps the placement addressable as an explicit
empty box so it can be replaced.

### Tables (`node.kind: "table"`, D014 / WP9)

`node.table` is the grid definition (`TableDef`); cell subtrees are full nodes
(invariant 18):

```jsonc
{
  "id": "grid",
  "kind": "table",
  "table": {
    "columns": [20, 40],           // mm, one entry per column
    "rows": [
      { "cells": [
        {
          "children": [ /* leaf nodes: text/field/image (full nodes: ids,
                            bindings, guards, total displays) */ ],
          "colSpan": 2,            // default 1
          "rowSpan": 1,            // default 1
          "styleHints": { "bold": true, "background": "#eef" }  // same grammar
        }
      ]}
    ]
  }
}
```

- **Placement**: a cell auto-places at the first free column of its row; spans
  occupy the covered region. Collisions and overflows are producer lies —
  validate rejects them (invariant 18).
- **Cell content is leaf content** (text/field/image); a container inside a
  cell is not part of the capability — the runtime warns `tableOverflow` and
  the positioned writer clips, the importers emit a comment + warning
  instead of inventing structure.
- **Page break semantics**: flow tables render whole rows between pages (a row
  taller than the body or a span across the break warns `tableOverflow`);
  positioned tables clip at their frame box + `positionedOverflow` — the frame
  box is real geometry the neighbours position against.
- **Default cell padding is 0.75pt** (the UA `<td>` default) when the cell
  style carries none.
- **Consumers.** The runtime renders `<table class="rs-table">` with a
  `colgroup` pinning the authored column widths (`rpt-export-core::tables::table_html`
  — one generator: runtime HTML, designer mirror, positioned pages); cells
  evaluate like body leaves (guards included, D014 / WP7 contract). The four
  exporters emit the same `<table>` with cell content speaking the target's
  syntax (field paths, engine calls) — the table construct exists in the
  target: **no engine call** for the grid itself.

### Checkbox (`node.kind: "checkbox"`, D014 / WP10)

A boolean leaf. The checked state is **never stored** — it resolves at render
time through the `bindings` registry, exactly like a field (invariant 20):

```jsonc
{
  "id": "paidBox",
  "kind": "checkbox",
  "checkbox": {},                 // the closed def (empty by design)
  "styleHints": { "bold": false } // same closed grammar as every node
}
// bindings: [{ "nodeId": "paidBox", "fieldPath": "OrderLines.Paid" }]
// or a script binding: { "nodeId": "paidBox", "fieldPath": "", "expr": { "lang": "rhai", "source": "..." } }
```

- **Value semantics are strict**: only a JSON boolean decides the state — a
  non-boolean value (string, number, null, missing data) is a structured
  `checkbox.failed` error (D018 / CE5; `expr.failed` when the script itself
  fails). Truthiness is never guessed.
- **Unbound** = `checkbox.failed` error. There is no static `checked` attribute: a
  source object with a constant state imports as a constant script binding
  (`"true"`/`"false"`), so the def stays empty and the value stays a binding.
- **The `checkbox` def is empty by design** (invariant 19): the kind carries the
  semantics, the binding carries the value. It is the additive anchor of the
  WP10 kind pattern (barcode/crosstab/chart add payload fields there); unknown
  keys fail the read.
- **Label text is not a supported source attribute yet** — `text` on a checkbox
  node is not consumed by any surface, and importers never write it.
- **Consumers.** Runtime HTML renders the native `<input type="checkbox"
  class="rs-checkbox" disabled>` (flow + positioned + table cells); the PDF
  draws the square border as four line segments plus the check as a **2-segment
  path** (9 pt fixed square, 0.6 pt stroke — no glyph: base-14 fonts print no
  reliable checkmark), centered in the positioned frame box; the four exporters
  emit the native markup of the target with the truthiness conditional over the
  binding (Handlebars `{{#if …}}`, Razor `@(… is true ? …)`, Liquid `{% if … %}`,
  Vue `:checked`), script bindings through the same engine calls a field uses;
  the designer mirror renders the same input with the wasm-evaluated value.

### Barcode (`node.kind: "barcode"`, D014 / WP10)

A symbol leaf. The symbology is part of the **closed def**; the value is never
stored — it resolves at render time through the `bindings` registry, exactly
like a field (invariant 22), and the runtime encodes it to the module matrix:

```jsonc
{
  "id": "codeBar",
  "kind": "barcode",
  "barcode": { "symbology": "code128" },  // the closed set: code128 | code39 | ean13 | qr
  "styleHints": { "bold": false }         // same closed grammar as every node
}
// bindings: [{ "nodeId": "codeBar", "fieldPath": "Items.Code" }]
// or a script binding: { "nodeId": "codeBar", "fieldPath": "", "expr": { "lang": "rhai", "source": "\"400638133393\"" } }
```

- **Value semantics are strict about text**: strings encode as-is, numbers
  through the same deterministic `String()` conversion fields render with;
  null/boolean/missing data is a structured `barcode.failed` error (D018 / CE5;
  `expr.failed` when the script itself fails). An encoder rejection (charset,
  length, EAN check digit) is the same error and names the constraint — the
  symbol is never guessed.
- **Symbologies** (pinned, D014 / WP10): Code 128 with code set C for
  all-digit even-length values and code set B otherwise (mod-103 check); Code 39
  (ISO table, wide = 3 × narrow, `*` start/stop); EAN-13 (13 digits with the
  check digit validated, or 12 digits with the check computed — L/G parity over
  the leading digit, R on the right half); QR via the `qrcode` crate (byte
  mode, MIT — zero transitive dependencies). Other symbologies (UPC, postal,
  ITF, …) stay `Open` at import with the source name as payload.
- **Geometry is pinned**: flow module width **0.5 mm**, bar height **12 mm**
  (1-D) or module-square (QR); the quiet zone is **2 modules** for the 1-D
  symbologies (horizontal only — the bars span the full height) and **4
  modules** for QR (all sides). Positioned barcodes **fill the frame box**
  (the module grid scales to both extents, no aspect lock). The same geometry
  renders in the HTML SVG and the PDF rects — the correspondence is pinned in
  the goldens.
- **Unbound** = `barcode.failed` error (the image-without-source rule: a placement
  without a value source imports without a ledger row).
- **Consumers.** Runtime HTML renders `<svg class="rs-barcode"
  data-node-id>` at the natural size (flow + table cells) and the symbol
  filling the frame box inside `<div class="rs-abs rs-barcode">` (positioned);
  the PDF draws **one rect per merged dark run** (never a glyph or a font);
  the four exporters emit the **engine call** (`{{{rs-barcode "nodeId"}}}` /
  `@Html.Raw(Model.Barcodes["nodeId"])` / `{{ barcodes["nodeId"] }}` /
  `<span v-html="barcodes['nodeId']">` inside the positioned wrapper box) —
  the host resolves value + symbology through the runtime encoder
  (`barcodeSvg` on the `@rpt-studio/runtime` facade); the designer mirror
  calls the same wasm encoder for the preview.

### Crosstab (`node.kind: "crosstab"`, D014 / WP10)

A pivot leaf. The definition is the **closed pivot shape** — one row key, one
column key, one measure, one aggregation; the matrix is computed at render time
from the row source and never stored on the node (invariants 23-24):

```jsonc
{
  "id": "pivot",
  "kind": "crosstab",
  "crosstab": {
    "rowKeyPath": "Sales.Region",       // resolved per source row (alias-head aware)
    "colKeyPath": "Sales.Quarter",
    "measurePath": "Sales.Amount",      // empty is legal only for count/countDistinct
    "agg": "sum",                       // sum | count | countDistinct | avg | min | max | stDev | stDevP | var | varP
    "totals": { "perRow": true, "perColumn": true },   // optional grand totals (absent = none)
    "grid": false,                      // pinned grid border between the cells (import-only)
    "suppressEmptyRows": false,         // drop all-empty rows after finalize (import-only)
    "suppressEmptyColumns": false       // drop all-empty columns after finalize (import-only)
  }
}
```

**Multi-level pivot grids (D018 / CE3).** `rowKeys` and `colKeys` are additive
level lists for a pivot grid: when present they are the **complete** level list
(`rowKeys[0]` must equal `rowKeyPath`; validate rejects a mismatch) and the
matrix keys on the level tuple. The presentation joins a tuple with `" / "` —
the data is exact, the label is the documented compact form. A REPX
`XRPivotGrid` with `RowArea`/`ColumnArea`/`DataArea` fields lowers this way;
one measure is the closed shape, a multi-measure grid fails the import loudly.

- **Row source** (invariant 24): the repeat the measure path's head names —
  exact alias first, then exact collection head (case-sensitive, D023; the same
  rules a total's `fieldPath` uses); else the primary repeat. A row-counting
  aggregation (no measure path) binds the primary repeat directly.
  `rowKeyPath`/`colKeyPath`/`measurePath` resolve per source row like a total's
  field path (exact alias/collection head stripped, the remainder looked up
  exactly on the row, then the data-root fallback with the D022 root-array
  rule); a missing value buckets as `null` — the gap stays visible.
- **The matrix is dense and deterministic**: rows and columns keep
  first-seen arrival order; a row×column combination never observed renders
  the **empty cell** (never a zero - a bucket that observed nothing
  has no value semantics; an observed bucket whose values were all null
  finalizes like any total bucket does).
- **Totals**: `totals.perRow` = the trailing "Total" **column** (each row's
  value across all columns), `totals.perColumn` = the trailing "Total"
  **row**; both ride the same aggregation; the grand total lands in the
  corner when both are on. Cells and totals format through the measure
  path's catalog entry (WP6); keys render raw.
- **Grid and empty suppression** (import-only knobs, not editable in the
  designer MVP): `grid: true` draws the **pinned** cell border — 0.5pt solid
  #999999 on every cell with `border-collapse` — in the runtime HTML (`td`
  style) and in the PDF (the same sides on the synthesized table cells);
  the geometry is fixed, a source grid-color request never widens it.
  `suppressEmptyRows`/`suppressEmptyColumns: true` drop rows/columns whose
  every cell finalized **without a value** after finalize (Crystal
  `EnableSuppressEmptyRows/Columns` semantics): a key with at least one
  valued cell always stays. The suppression rides the empty cell —
  with aggregations that always finalize a value (`sum`, `count`) a null-only
  bucket renders a value, so the key stays, exactly like any other valued
  cell.
- **Fidelity boundary**: multi-measure, multi-level, period-bucketed or
  formula-dimension source pivots never narrow into this shape — they stay
  `Open` ledger rows at import (the closed form is the
  1×1×1 discrete shape; Crystal `Count` measures keep the placed-summary
  rationale: the SDK counts non-null values, the IR `count` counts rows).
- **Consumers.** Runtime HTML renders `<table class="rs-crosstab"
  data-node-id>` with the even column widths pinned over the flow content
  box (positioned: the frame box carries the geometry like a table; inside a
  table cell no width is pinned — the `colgroup` is omitted, the documented
  degradation); the PDF lays the same strings through the table machine
  (even widths, whole-row breaks, cell padding); the four exporters emit the
  **engine call** (`{{{rs-crosstab "nodeId"}}}` /
  `@Html.Raw(Model.Crosstabs["nodeId"])` / `{{ crosstabs["nodeId"] }}` /
  `<span v-html="crosstabs['nodeId']">` inside the positioned wrapper box) —
  the host resolves the def against the data through the runtime walk
  (`crosstabHtmlByNode` on the `@rpt-studio/runtime` facade); the designer
  mirror calls the same wasm walk for the preview. `crosstabFailed` warns
  when the row source is missing or not an array (`crosstab.failed` error; no empty table
  renders).

### Chart (`node.kind: "chart"`, D014 / WP10)

A chart leaf. The definition is the **closed shape** — one kind, one category
path, one or more value series; the points are aggregated at render time from
the row source and never stored on the node (invariants 25-26):

```jsonc
{
  "id": "revenue",
  "kind": "chart",
  "chart": {
    "kind": "bar",                       // bar | line | pie
    "categoryPath": "Sales.Region",      // resolved per source row (alias-head aware)
    "series": [
      { "path": "Sales.Amount", "agg": "sum" },
      { "path": "Sales.Units",  "agg": "avg" }   // pie: exactly one series
    ]
  }
}
```

- **Explicit empty chart** (D018 / CE6): `"chart": { "kind": "bar",
  "categoryPath": "", "series": [], "empty": true }` is the first-class state
  for a source that declares a chart placement with no definition. The node
  keeps the placement, the runtime draws the bare axes and warns
  `chart.empty`, the importers emit a typed `decode.chart-empty` diagnostic,
  and validation rejects an `empty` def that carries a category path or
  series. It is not a coverage row and never a fabricated definition.

- **Row source** (invariant 26): the repeat the category path's head names —
  exact alias first, then exact collection head (case-sensitive, D023; the same
  rules a crosstab's measure path uses); else the primary repeat. The category
  and series paths resolve per source row like a total's field path (exact
  alias/collection head stripped, exact lookup per segment on the row, then
  the data-root fallback with the D022 root-array rule). A missing value
  buckets as `null` — the gap stays visible.
- **Aggregation**: categories keep first-seen arrival order (the crosstab
  convention); each series carries one bucket per category and finalizes with
  its own `TotalKind` (`sum | count | countDistinct | avg | min | max | stDev
  | stDevP | var | varP`). A bucket that observed nothing has no point — the
  **gap**, never an invented zero; a non-numeric value contributes
  nothing. `pie` renders the **first (only) series**; its slices are
  proportional to the positive values, the legend lists the categories.
- **Pinned geometry** (the same shapes in HTML and PDF; a source style request
  never widens it): palette `#4472c4`, `#ed7d31`, `#a5a5a5`, `#ffc000`; axis
  `#999999` at 0.3 mm, line stroke 0.6 mm, labels `#595959` at 2.5 mm (~7 pt,
  Helvetica/AFM-aligned in the PDF); bar/line plot margins 8 mm left, 4 mm top,
  6 mm bottom, 2 mm right plus a 26 mm legend column when the chart is a pie
  or carries several series; pie disc inset 4 mm with the same legend column;
  category/legend labels truncate at 12 characters (11 + `…`); the flow height
  is pinned at 70 mm (a flow chart carries no authored height); the PDF pie
  approximates each SVG arc with 6° chords.
- **Consumers.** Runtime HTML renders `<svg class="rs-chart" data-node-id>`
  with the pinned viewBox in mm (positioned: the frame box carries the
  geometry through the wrapper `div.rs-abs.rs-chart`; inside a table cell no
  width is pinned — `width="100%"` with `preserveAspectRatio`, the documented
  degradation); the PDF draws the same shapes through vector ops
  (rect/line/polygon/text), page-breaking whole like an image; the four
  exporters emit the **engine call** (`{{{rs-chart "nodeId"}}}` /
  `@Html.Raw(Model.Charts["nodeId"])` / `{{ charts["nodeId"] }}` /
  `<span v-html="charts['nodeId']">` inside the positioned wrapper box) — the
  host resolves the def against the data through the runtime walk
  (`chartSvgByNode` on the `@rpt-studio/runtime` facade, wasm
  `chart_svg_by_node`); the designer mirror calls the same wasm walk for the
  preview. `chartFailed` warns when the row source is missing or not an array
  (`chart.failed` error when the source is missing); zero rows render the empty chart without a
  warning.
- **Fidelity boundary**: the closed set is `bar | line | pie`. Stacked/3-D/
  dual-axis/radar/funnel shapes, multi-series pies, formula or multi-field
  axes and non-finalizable aggregates never narrow into this shape - they stay
  `Open` ledger rows at import with the source as the payload. An empty chart
  shell (no series/type - the corpus carries one in RDL and BIRT) lowers to the
  explicit empty chart above (D018 / CE6), never to a fabricated definition.

### Gauge (`node.kind: "gauge"`, D018 / CE3)

A `gauge` leaf renders one value on a declared scale:

```jsonc
"gauge": {
  "kind": "arc",              // arc | linear
  "valuePath": "item.score",  // row-relative value path
  "min": 0, "max": 100,
  "bands": [{ "from": 0, "to": 50, "color": "#c00000" }],  // optional
  "label": "Score"            // optional caption
}
```

- **Value.** `valuePath` resolves per placement (loop-alias-first, same head
  rules as totals); a non-numeric or missing value warns `gaugeFailed` and the
  scale renders without a needle. The scale and bands are authoring constants —
  the runtime never invents a bound; validate rejects `min >= max` and bands
  outside `[min, max]`.
- **Geometry.** One pinned shape set feeds the HTML SVG and the PDF vector ops
  (`crates/rpt-runtime-core/src/gauge.rs`): a 240° dial (arc) or a horizontal
  bar (linear), the optional bands painted in declaration order, the value
  needle and the min/max/value labels.
- **Consumers.** The designer preview calls the wasm geometry
  (`gauge_svg_by_node`); the exporters emit the engine call
  (`rs-gauge "nodeId"` / `Gauges["nodeId"]` / `gauges["nodeId"]`); the runtime
  renders HTML and PDF from the same geometry.

### Sparkline (`node.kind: "sparkline"`, D018 / CE3)

A `sparkline` leaf is a compact series over the row source — one category path,
one value path and one finalizable aggregation, no axes or labels:

```jsonc
"sparkline": { "kind": "line", "categoryPath": "item.month",
               "valuePath": "item.total", "agg": "sum", "markers": true }
```

The points aggregate through the same walk as a chart; a missing row source
warns `sparklineFailed` and the strip renders empty. The runtime draws the
line/bar strip in HTML SVG and PDF; the exporters emit `rs-sparkline`; the
designer preview calls `sparkline_svg_by_node`.

### Map (`node.kind: "map"`, D018 / CE3)

A `map` leaf is a choropleth over a **host-supplied** feature collection:

```jsonc
"map": {
  "regionsPath": "regions",     // the feature collection (alias-head aware)
  "namePath": "region",         // per-feature region name
  "valuePath": "value",         // per-feature value (the color scale)
  "geometryPath": "geometry",   // per-feature GeoJSON Polygon/MultiPolygon
  "palette": ["#dbe5f1", "#1f497d"],  // optional ramp
  "legend": true
}
```

- **Geometry is host data.** The IR never embeds geography: the host supplies
  each feature's GeoJSON geometry at the declared path. This is the adapter
  contract for the constructs whose maps carry their layers outside the report
  (Crystal map objects, RDL spatial layers — `hostData`).
- **Projection.** The runtime computes the collection bounding box and projects
  it equirectangularly into the frame; the value scale fills the palette (a
  feature without a value uses the neutral fill). A feature without parsable
  geometry warns `mapFailed` and renders no shape — never a guessed one.
- **Row source and paths.** `regionsPath`'s head names the repeat with the
  chart rule (exact alias first, then exact collection head; case-sensitive,
  D023; else the primary repeat); the per-feature paths resolve like a chart's
  paths (exact head stripped, exact lookup per segment on the feature,
  data-root fallback with the D022 root-array rule).
- **Consumers.** HTML SVG + PDF polygons from one shape set; exporters emit
  `rs-map`; the designer preview calls `map_svg_by_node`.

### Loss ledger (D014)

`losses[]` and `decisions[]` live in the `.rpts` file itself, so the designer can
read them without re-importing. The catalog of what belongs there is
[`docs/LOSS-MAP.md`](LOSS-MAP.md) (D014 withdrew the lossy contract):

- `losses[]` contains **only** `open` and `outOfScope` entries. A construct that
  closes into the IR produces no entry at all — carrying the source text in the
  file is not coverage.
- `catalogId` is a LOSS-MAP row id (repeatable across importers). `sourceRef` is
  the stable source anchor (object name or XML path); when two occurrences of
  the same family share one, the second gets a `#2` suffix so `occurrenceId`
  stays unique.
- `payload` on `open` entries is the source blob (formula text, pattern,
  coordinates, …) — the input of the work package that closes the row. Entries
  without a payload carry `message`.
- `nodeIds` is a jump hint for the canvas. It may dangle: deleting a node never
  touches `losses[]` and never invalidates the file.
- `decisions[]` records import-side patches; a decision reapplies when the same
  `occurrenceId` returns at re-import, otherwise it stays in the ledger as an
  orphan.
- `meta.importer` (additive, WP12) names the importer that produced the file
  (`crystal | rdl | jrxml | birt | frx | mrt | repx`); hand-written files omit
  it. The designer's loss panel uses it for the importer filter.

#### Panel and resolve (D014 / WP12)

The designer's **Losses** view reads the open IR's `losses[]` directly: it
filters by `status`, `catalogId` and the file's importer, and jumps to the
first hinted node that still exists (a dangling `nodeIds` hint disables the
jump, never raises an error).

A row whose capability exists offers **Resolve**: the author supplies a closed,
capability-backed patch (one of `binding`, `filter`, `visibility`, `chart`,
`crosstab`, `barcode`, `format`, `style`, `param`, `groupKey` - the same
capabilities WP5-WP11 execute). A script patch (`binding`, `filter`,
`visibility`) compiles on the same sandboxed Rhai engine the importers use
before the row leaves `losses[]` - an invalid script is rejected. The host
applies the patch to the IR, removes the occurrence from `losses[]` (the
construct is now in the IR) and records
`{ occurrenceId, catalogId, sourceRef, patch }` in `decisions[]`. A patch whose
kind does not match the row's catalog is rejected - a resolve can never hide a
row without its capability.

At **re-import** the previous file's decisions replay: a decision whose
`occurrenceId` returns is reapplied and its row leaves `losses[]`; a decision
whose occurrence does not return is an **orphan** and stays in `decisions[]`
(never pruned); a decision whose target no longer applies keeps the row `open`
(pending) — nothing is silently marked resolved.

#### `loss-ledger.md` projection (D014 / WP12)

`loss-ledger.md` is a deterministic projection of `losses[]` + `decisions[]`
written beside the `.rpts` (on save, on import and via the
`rpt-studio: Write Loss Ledger` command): **the same IR always renders the same
bytes**. Losses, decisions and assets are sorted by their stable ids; the
document carries no timestamp. Assets appear as `id`, media type, **sha256**
and byte length — **never** the base64 payload; every string passes a
`Password=`/`Pwd=` redaction (the WP11 producer-side password test remains the
first guard). A decision is labelled `applied` when its patch is present in the
IR, `pending` when its occurrence is still in `losses[]`, and `orphan` when
neither holds.

### Import conventions (Crystal)

Mapping rules importers follow when lowering a banded source onto `.rpts` (implemented by `rpt-import-core`, exercised on a real corpus). **Every importer produces a positioned document** (schema `"1"`, `document.layout: "positioned"`): bands become framed sections, every mapped object carries the `frame` it had in the source (unit-converted through `rpt-core::units`), page bands become `role` sections, multi-column pages set `pageSetup.columns`. The geometry family (`loss.geometry.positions`, `loss.band.page-joined`, `loss.band.page-mixed`, `loss.geometry.multi-column`) is closed — those rows produce no ledger entries anymore.

- `ReportHeader`/`ReportFooter` → framed `section` nodes (height = the section design height; multi-section areas stack their sections inside the band); `Detail` → one `repeat` node whose row stride is the section height.
- **Data contract (D019 / DM4)**: decoded database tables declare `dataSources[]` sources with their columns and value types; each source's model is an array of rows carrying those columns, and the bindable fields carry `sourceId`/`modelPath`. The decoder exposes the table schema, not an embedded XML/XSD payload; a report without decoded tables has no model, and its declared fields stay bindable.
- Page bands → sections with `role: "pageHeader"`/`"pageFooter"`, stamped by the paginator on every page (the footer anchors at the bottom of the page content box). Objects map per element with their own frames; unmappable objects are dropped with per-object loss entries.
- Special fields: page-number kinds → `{page}`/`{pages}` template text nodes (WP6); the rest → cursor-alias scripts (`print_date()`, `report_title()`, … — WP5), `Open` rows where no cursor exists.
- **Groups (WP8)**: `data_definition.groups` lower into the detail repeat's
  `groups[]` in definition order (nesting order); the key is `condition_field`
  (row-relative), the sort direction maps from `Sort.direction` (`asc`/`desc`/
  `none`; Top-N/Bottom-N stay Open with the payload), `RepeatGroupHeader` maps
  to `repeatHeader`, and the `GroupHeader`/`GroupFooter` areas pair to their
  group definition (name-key pairing, the rpt-rs convention, innermost-first
  fallback) and lower into the group's bands. A summary placed in a group band
  lowers to a group-scope total reset on that group's key. Period grouping
  (`date_condition`) lowers the closed `day|week|month|quarter|year` set to
  `period` (PR5); a group with no detail band lowers to a group-only repeat.
  The remaining `DateCondition` variants and specified-order/hierarchical
  grouping stay Open (`loss.group.key`). Keep-together and
  visible-groups-per-page map into the group options (CE3).
- Summaries: whole-formula aggregates over one field (exact `SummaryOperation`
  mapping) lower into `totals[]` (WP4) — the display node carries no binding;
  detail-placed summaries, `Count` and the two-field/percentile operations
  stay Open. Never-reset, unconditioned `Sum` running totals lower to
  `runningValue`; other running totals stay Open (previously silent).
- **Cross-tabs (WP10)**: the closed 1×1×1 discrete shape lowers to a
  `crosstab` leaf (§Crosstab) — exactly one non-grand-total row/column
  dimension, both plain field values (no period grouping, no formula
  dimension), exactly one measure the decode can attribute (the report
  carries one summary definition, over a database field) and an aggregation
  from the total kind list (`Count` keeps the placed-summary rationale: the
  SDK counts non-null values, the IR count counts rows). The grand-total
  levels (empty field_ref per axis) drive the optional totals flags — the
  grand-total suppress flags are honored (the flags simply stay off, no row);
  `showGrid` and the empty-row/column suppression close into the def
  (§Crosstab grid/suppression). The grid options the closed shape does not
  execute (cell margins, keep-columns-together, repeat-row-labels, suppressed
  dimension labels, region cell formats) keep ONE consolidated
  `loss.kind.crosstab` row per cross-tab, the payload naming every option the
  matrix renders without. Everything outside the closed shape
  (multi-level axes, OLAP grids, ambiguous measures) stays Open with the
  source refs as the payload.
- **Charts (WP10)**: the closed shape lowers to a `chart` leaf (§Chart) — the
  decoded graph type in the bar/line/pie set (`Doughnut` → pie), exactly one
  plain-field category (discrete, no period bucketing, no formula) and one
  plain-field value whose aggregation the decode attributes like a cross-tab
  measure (exactly one summary definition over that field; `Count` keeps the
  placed-summary rationale). Area/3-D/radar and the other shapes, formula or
  multi-field axes and ambiguous measures stay `Open` with the source as the
  payload.
- **Subreports are inlined, never dropped**: each subreport placeholder becomes a real `section` named after its object (`sectionId` = sanitized object name); the nested report is imported recursively with the same rules. Inlined node ids are namespaced as `{sectionId}-{nestedId}`; nested bindings/repeats follow the same namespacing; nested fields merge into `fields[]` by path (same path = same column = deduplicated). Subreport **links** (Crystal parameter linking) lower into the nested references: the nested report's `{?param}` usage reads the parent value that feeds the link — every `?…` lowering site (field objects, text runs, formula bodies) binds the parent **field path**; a `{@formula}` main side instead inlines the parent formula's lowered script at the rewrite point (the same mechanism the formula-reference arm applies — the parent formula's field refs join the merged catalog during the link lowering, and no extra refs ride the script), with the same cursor semantics as a field link (scope-first, so a per-row subreport inside a repeat resolves the current row's field-or-formula value). The linked parameter's prompt definition never reaches the merged catalog (the parent value feeds it), and duplicate links on one parameter resolve **first-wins** — the second stays ignored (permanent convention). A link the decode cannot wire (no resolvable parameter name, a running-total/SQL main side whose value lives host-side, or a `{@formula}` main side whose body does not lower) keeps its `loss.kind.subreport` `Open` row with the main field as the payload. Nested loss-ledger entries are adopted with the prefixed sourceRef `subreport 'X': .` for provenance. Unresolvable or over-depth subreports fall back to a visible `[subreport: name]` placeholder - never silent.

### Import conventions (SSRS RDL)

The RDL importer (`rpt-import-core/src/rdl.rs`) applies the same coverage rules to a non-banded source:

- `Page` → `pageSetup` (PageWidth/PageHeight/PageMargins, unit-converted, preset only within 0.5 mm); only the first `ReportSection` maps (extras reported). `PageHeader`/`PageFooter` → role sections stamped on every page (Height child element = the band height).
- Body items keep their absolute `Left`/`Top`/`Width`/`Height` as frames; the absolute `Top` translates into the paginator's stack shift (`frame.y` = top − running cursor, negative when items overlap).
- Textbox values: plain/quoted literals → `text` nodes; `=Fields!X.Value` → bound `field`; whole-formula aggregates over one field (`=Sum(Fields!X.Value)`, `Fn` in the kind list) lower into `totals[]` (WP4) — explicit scope arguments and compound arguments stay Open; zero- or multi-field expressions lower to whole Rhai (WP5), failures reported. `Parameters!X.Value` → `?X` fields; `Globals!PageNumber`/`TotalPages` → `{page}`/`{pages}` template text nodes (WP6); `Globals!ReportName` → the `reportName` convention.
- `Tablix` → one `repeat` (rows holding field references; row stride = the dynamic block height) with static rows hoisted above it; cell boxes come from the `TablixColumn` widths and `TablixRow` heights. `DataSetName` → `collectionPath` (CE2: a declared `dataSources[]` source; an undeclared name is declared on demand, a tablix without one binds the single/first dataset, and a dataset-less report declares a source from the tablix's own columns — never a placeholder). Row-hierarchy groups lower into `repeats[].groups[]` (WP8: one level per plain `=Fields!X.Value` `GroupExpression`, member nesting order, member `SortExpressions` direction → `sortDir`); column-hierarchy groups, expression keys and corner cells stay reported (nested data regions map to nested repeats).
- `DataSets` declare `dataSources[]` sources with a model (CE2) and project `fields[]` per dataset: alias-qualified paths (`lines.Qty`) with `sourceId`/`modelPath` and the TypeName → IR type (string when absent); the same name in two datasets keeps two declarations, and a repeated declaration inside one dataset merges (a kind conflict becomes the explicit `mixed` leaf). Queries and connections stay with the host (`hostData`), the text riding inert. `Chart` lowers when the closed shape is present (`<Type>`/`<ChartType>` bar/column/line/pie/doughnut, one plain category group field, one aggregate series value per `<ChartSeries>` — §Chart); an empty shell (the corpus carries one) lowers to the explicit empty chart (`chart: { empty: true }`, `decode.chart-empty`), while a stacked/3-D variant or a multi-series pie keeps the row. `GaugePanel`/`Map`/`Line` are dropped; external subreports render as `[subreport: name]` placeholders (their definitions live in separate `.rdl` files).

### Import conventions (JasperReports JRXML)

The JRXML importer (`rpt-import-core/src/jrxml.rs`, ≤6.x shape) applies the same coverage rules to Jasper's banded model:

- Root attributes → `pageSetup` (pageWidth/pageHeight and margins are pixels at 72 dpi, unit-converted, preset only within 0.5 mm). `columnCount > 1` → `pageSetup.columns` (`columnSpacing` dropped, noted); `isTitleNewPage`/`isSummaryNewPage` are reported. `<jasperReport>` is the only accepted root.
- `<field>`/`<parameter>` declarations (root or `<mainDataset>`) declare `fields[]` (Java class → IR type, string when unknown); Jasper built-in parameters (REPORT_CONNECTION, …) are first-class `fields[]` declarations with `prompt`/`default`/`multi` (CE2; the host supplies the value at fill time); literal default value expressions become `default`, expression defaults stay Open. `queryString` execution stays with the host (the text rides inert in `dataSources[]`); the FROM table (else the `<mainDataset>`/report name) names the declared source whose model carries the declared fields, and the detail repeat binds it (CE2 — never a placeholder collection). Report-level `<subDataset>` declarations declare their own sources with fields, inert query and model (D019 / DM4); the detail repeat keeps binding the main dataset, and a fieldless sub-dataset keeps its source without an invented model. Component `<dataset>` declarations stay Open.
- Bands become framed sections in declaration order (title, pageHeader, columnHeader, detail, columnFooter, summary; group bands around the detail): band height = the `<band>` height; `<reportElement>` boxes become the children's frames (px@72 → mm). Page bands → role sections stamped on every page (`$V{PAGE_NUMBER}` → `{page}`/`{pages}` templates, WP6; decorative drawings are dropped, noted). `<detail>` → one `repeat` whose row stride is the band height; a detail with no field references maps to static content. `<group>` lowers (WP8, declaration order = nesting): `$F{X}` `groupExpression` → the group `keyPath`, `<groupHeader>`/`<groupFooter>` bands lower into the group's bands, `isStartNewPage`/`isResetPageNumber`/`minHeightToStartNewPage` stay Open (`loss.group.options`); expression keys stay Open (`loss.group.key`).
- Expressions: `$F{X}` → bound field; `$P{X}` → `?X`; `$V{PAGE_NUMBER}` → page numbers; aggregate variables (Sum/Average/Lowest/Highest/DistinctCount over a plain field, report/page `resetType`) lower into `totals[]` (WP4); `REPORT_COUNT`/`PAGE_COUNT` lower to report/page row counts; other `$V{X}` resolve through the WP5 inline mechanism (plain single-field value → that field, anything else → the lowered script; unused definitions keep per-definition `Open` rows); quoted Java string literals → text nodes; compound expressions lower to whole Rhai (WP5) — failures keep the `Open` row with the source payload. Usage-registered fields keep the expression's declared class as their type hint.
- Named `<style>`s resolve through parent chains into `styleHints`; conditional styles, format patterns, markup/rich text and PDF font attributes are dropped, reported. `<barChart>`/`<lineChart>`/`<pieChart>` lower when the closed shape is present (§Chart): one plain `$F{X}` category and one plain aggregate value per `<categorySeries>` (bar/line) or one `$F{Key}`/`$F{Value}` pair (pie); an element with no dataset or content lowers to the explicit empty chart (`chart: { empty: true }`, `decode.chart-empty`), while dynamic series keys, compound/value expressions, other chart kinds and `<componentElement>` wrappers keep the row. `<subreportElement>` renders as a `[subreport: name]` placeholder (the definition lives in a separate `.jasper` file — never inline in the report).

### Import conventions (Eclipse BIRT)

The BIRT importer (`rpt-import-core/src/birt.rs`, ROM design files) applies the same coverage rules to property-driven XML:

- `page-setup/simple-master-page` → `pageSetup` (predefined types letter/legal/a4, custom height/width, margins child properties, unit-converted, preset only within 0.5 mm); only the first master page maps, extras are reported. `pageHeader`/`pageFooter` bands → role sections stamped on every page (label/text/data/text-data/auto-text map per item with their `x`/`y`/`width`/`height` property frames); `auto-text` page-number/total-page → `{page}`/`{pages}` templates (WP6).
- Body items keep their absolute `x`/`y`/`width`/`height` properties as frames; the absolute `y` translates into the paginator's stack shift (negative when items overlap).
- `data-sets` (resultSet structures) declare `fields[]` (dataType → IR type, string when unsupported; the optional column `alias` names the row property and the model segment, D019 / DM4); `scalar-parameter`s → `?P` fields (displayName as label; literal defaults map to `default`, expression defaults stay Open — WP6); queryText/data sources/cubes/libraries are dropped, reported. Data items resolve through the enclosing container's `columnBindings` (`columnName` → expression); unbound columns fall back to the column name as field path (noted).
- Expressions: `dataSetRow["X"]`/`row["X"]` → bound field (exact, no note); `params["X"].value` → `?X`; quoted JS string literals → text; whole-formula `Total.*` aggregates over one field (sum/avg/min/max/countDistinct/runningSum) lower into `totals[]` (WP4); single-field compounds bind to that field (approximated); the rest is dropped, reported.
- `table` → one `repeat` over the detail rows holding field references (row stride = the dynamic block height); cell boxes come from the `column` widths and `row` heights; header/footer rows and static detail rows map to sections around it (noted); `list` follows the same shape with item children; `grid`/`free-form` → sections; nested data regions map to nested repeats (noted). Table groups lower (WP8): `row["X"]` `keyExpr` → the group key, `sort-direction` → `sortDir`, group `<header>`/`<footer>` rows lower into the bands; expression keys and keyless groups stay Open. `extended-item` with `extensionName="Chart"` lowers when the embedded model parses to the closed shape (§Chart): `ChartWithAxes` bar/line or `ChartWithoutAxes` pie, one plain `row["X"]` category and one aggregate value series; a missing model (the corpus carries one) lowers to the explicit empty chart (`chart: { empty: true }`, `decode.chart-empty`), while another chart kind or a multi-series pie keeps the row. Other extended items and `image` are dropped; `highlightRules`, format strings and HTML text blocks are flattened, reported; named styles resolve into `styleHints` (inline properties override).

### Import conventions (FastReport FRX - experimental)

The FRX importer (`rpt-import-core/src/frx.rs`) applies the same coverage rules to FastReport .NET's band XML:

- Root `<Report>` (distinct from RDL by its `Dictionary`/`ReportPage` shape); first `ReportPage` → `pageSetup` (PaperWidth/PaperHeight and margins in millimeters, preset only within 0.5 mm), extras reported; `Columns > 1` → `pageSetup.columns` (`ColumnWidth` dropped, noted).
- `Dictionary`: `TableDataSource`/`BusinessObjectDataSource` columns declare `fields[]` (.NET DataType → IR type; a column `Alias` names the row property and the model segment, D019 / DM4); `Parameter` → `?P`; `Total` definitions (Sum/Min/Max/Average) lower through their usages into `totals[]` (WP4) — the definitions note survives only for unused or unmappable definitions; fieldless totals keep the `loss.total.fieldless` row.
- Bands become framed sections in declaration order (band height = the `Height` attribute, px@96): `ReportTitleBand`/`ReportSummaryBand` → sections; `ColumnHeaderBand`/`ColumnFooterBand`/`DataHeaderBand`/`DataFooterBand`/`ChildBand` → sections (noted); `PageHeaderBand`/`PageFooterBand` → role sections stamped on every page (`[PageN]`-family tokens → `{page}`/`{pages}` templates, WP6; decorative drawings are dropped, noted); `DataBand` → one `repeat` over its `DataSource` (or the `'data'` placeholder; row stride = the band height); `GroupHeaderBand`/`GroupFooterBand` lower (WP8): the header's `Condition` `[Source.Column]` → the group key, the band content lowers into the group's bands (shells pair to the nearest data band — headers lean to the following band, footers to the preceding one); keyless/expression conditions stay Open. `OverlayBand` dropped.
- `TextObject` `[token]` expressions: `DataSource.Column` with a declared head → exact binding; the column carries the repeat's loop alias inside a data band (`{alias}.{column}`); dotted relation paths stay whole (CE2: Person.Office binds row-relative and nests in the model; a leading Source. head is stripped because the loop alias re-prefixes it); literals + one token → field (approximated); several tokens or no field → dropped, reported. `Font`/`TextFill.Color`/`Fill.Color`/`HorzAlign` and named `Style`/`EvenStyle` references map into `styleHints`; `Format` strings are dropped, reported. Non-text objects (Picture, Shape, Barcode, Table, Matrix, …) are dropped; `SubreportObject` renders as `[subreport: name]` placeholders. Object geometry (`Left`/`Top`/`Width`/`Height`, pixels at 96 dpi) becomes the object's frame.

### Import conventions (Stimulsoft MRT - experimental)

The MRT importer (`rpt-import-core/src/mrt.rs`) reads both serializations of the classic `.mrt`: the XML form (`<StiSerializer>` root; components carry a `type` attribute, values are property child elements) and the JSON form (`Ident`-tagged objects, index-keyed lists), which is converted into the XML model before mapping (the conversion is reported as a decode note; JSON geometry is centimeters).

- `<ReportUnit>` sets the geometry scale (HundredthsOfInch by default; Centimeters/Inches/Millimeters supported) for PageWidth/PageHeight, `Margins "Left,Top,Right,Bottom"` and every `ClientRectangle`; the first `<Page>` → `pageSetup`, extra pages flow into the same document (reported). `Databases`/`Resources`/`Relations` are dropped, reported.
- `Dictionary/DataSources` (any `*Source`) declare `fields[]` from `<value>Name,Type</value>` or `<Column Name= Type=>` entries (types are .NET-style; a column `Alias` names the row property and the model segment, D019 / DM4); queries are dropped, reported. `Variables` (element or CSV `<value>` form) resolve per usage (plain single-field value → that field, anything else → the inlined script — WP5); unused definitions keep per-definition `Open` rows.
- Band components (`type` attribute) become framed sections in declaration order (band height = the `ClientRectangle` extent, report units), following the same band→section/role/repeat rules as the other importers: page bands → role sections (`{PageNumber}`-family tokens → `{page}`/`{pages}` templates, WP6); `DataBand` binds `DataSourceName` (row stride = the band height); `GroupHeaderBand`/`GroupFooterBand` lower (WP8): the header's `Condition` `{Source.Column}` → the group key, the band content lowers into the group's bands (shells pair to the nearest data band); keyless/expression conditions stay Open. Loose page-level components collect into one body section; `Panel` maps to a section. Component `ClientRectangle` "x,y,w,h" becomes the component's frame.
- `Text` components use `{token}` expressions with the same mapping as FRX (`Source.Column` → `{alias}.{column}` inside repeats, whole-formula `Sum(...)`-style aggregates (Sum/Avg/Min/Max) lower into `totals[]` (WP4), single-field compounds lower to whole Rhai (WP5), `{PageNumber}`-family tokens → `{page}`/`{pages}` templates in page bands); `Font`/`TextBrush`/`Brush`/`HorAlignment` map into `styleHints`; `Conditions` and per-token `Expressions` are dropped, reported. The `SubReport` component renders as a `[subreport: name]` placeholder (the definition lives in a separate `.mrt` file — Stimulsoft never carries subreport bands inline in the same report).
- `Chart` components lower when the closed shape is present (§Chart): one plain `ArgumentDataColumn` category, one `ValueDataColumn` per plain `ClusteredColumnSeries`/`LineSeries`/`PieSeries`, and the series `Summary` aggregate (sum when absent — the Stimulsoft chart default). A component with no `<Series>` lowers to the explicit empty chart (`chart: { empty: true }`, `decode.chart-empty`), while stacked/spline variants, mixed kinds and multi-series pies keep the row with the source as payload.

### Import conventions (DevExpress REPX - experimental)

The REPX importer (`rpt-import-core/src/repx.rs`) reads the XtraReports layout serializer XML (root `<XtraReportsLayoutSerializer>`, `<Bands>` with `ControlType` items), verified against real files. Geometry is in hundredths of an inch: bands carry `HeightF`, controls `LocationF`/`SizeF` — each becomes a frame in mm.

- Root PageWidth/PageHeight + Margins "L,T,R,B" → `pageSetup` (preset only within 0.5 mm); report data source definitions are dropped, reported. The layout declares no column types: the source model is built from the `DataMember`/expression paths (D019 / DM4), relation paths nesting as objects and the leaves as `string` — no type is invented.
- Bands become framed sections in declaration order (band height = `HeightF`): `ReportHeaderBand`/`ReportFooterBand` → sections; `GroupHeaderBand`/`GroupFooterBand` lower (WP8): each `GroupFields` field name is one nesting level (the band anchors on the outermost), `SortOrder` → `sortDir`, `GroupUnion` WithFirstDetail/OnEveryPage map (other unions stay Open, `loss.group.options`); keyless groups stay Open; `TopMarginBand`/`BottomMarginBand`/`PageHeaderBand`/`PageFooterBand` → role sections stamped on every page (`XRPageInfo` page kinds → `{page}`/`{pages}` templates, WP6; DateTime/Time kinds → print-state scripts where a cursor exists — WP5); `DetailBand` → one `repeat` over its `DataMember` (or the `'data'` placeholder; row stride = the band height).
- Controls: `XRLabel`/`XRTableCell` → text/field nodes (static `Text` attribute, or `ExpressionBindings`/legacy `DataBindings` with `PropertyName="Text"`); `XRTable`/`XRTableRow`/`XRPanel` recurse; `XRSubreport` → `[subreport: …]` placeholder; pictures/checkboxes/cross tabs/pivot grids are dropped, reported. `XRChart` lowers an empty shell to the explicit empty chart (`chart: { empty: true }`, `decode.chart-empty`); a chart carrying the DevExpress control tree stays `Open` - that tree is outside the closed one-category/one-value shape.
- Expressions `[Field]`/`[Source.Field]`: bare and dotted chains bind with the repeat's loop alias inside detail bands (`{alias}.{column}`); dotted relation paths stay whole (CE2: Person.Office binds row-relative and nests in the model); whole-formula aggregates (`[Sum([Field])]`, Sum/Min/Max/Avg) lower into `totals[]` (WP4); compounds with exactly one field approximate to it; the rest is dropped, reported. `StyleSheet` entries resolve via `StyleName`/`OddStyleName`/`EvenStyleName` into `styleHints` (ARGB colors → `rgb(...)`); `StylePriority` and padding are ignored; `TextFormatString`s are dropped, reported.

### Import result envelope

Importers return `{ ir, report: { source } }` with the loss ledger in `ir.losses` (D014 / WP2: all seven importers are migrated to the ledger; the old three-string `lossiness` envelope is gone). Every `Open`/`OutOfScope` entry is catalogued in [docs/LOSS-MAP.md](LOSS-MAP.md) with its `catalogId`, stable `sourceRef` and — for `Open` rows — the source payload. The extension shows the losses at import time; the file `import-report.json` archives the `ir.losses` array itself.

## Evaluation semantics (shared contract)

These rules bind every consumer that *interprets* the template: exporters (when resolving against sample data) and the runtime (when rendering against live data). One contract, so the same project renders identically everywhere.

**D018 — coverage or error (2026-11-18, CE5 landed).** A construct outside the executed set is a **structured error** in the designer, the exporters and the runtime: a typed code, the node/path and a message. A placeholder, a comment or an empty box is never a substitute for a construct, and the loss ledger is an import audit, not an acceptance state. `renderToHtml`/`renderToPdf` return `{ ok, html|bytes, warnings, errors }`; an unsupported construct is an `errors` entry and `ok` is false. An absent **optional** value renders the explicit empty value with a `value.missing` warning; an absent **required** value (declared by the data model, D019) is a `value.required` error. The diagnostic code table lives in [RUNTIME.md](RUNTIME.md#diagnostic-codes-d018--ce5).

| Construct | Rule |
|-----------|------|
| `field` node | Resolved via `bindings[nodeId]`: `fieldPath` against the data root (inside a `repeat`, paths resolve on the loop alias first), or the `expr` script evaluated on the engine (§Expressions) |
| `repeat` node | Iterated over `repeats[nodeId] → collectionPath`; children bind to the loop `alias` |
| `conditional` node | Children render when `conditions[nodeId]` holds against the data (loop-alias-first, same as fields); `truthy`/`falsy` test the field's truthiness, `equals`/`notEquals` compare the field to the scalar `value` |
| `visibilities[nodeId]` | **Visibility guard** (§Visibility): the node — and its subtree — is hidden where the guard script evaluates truthy (suppress semantics); no entry → always visible |
| Unknown `operator` | Additive enum values share the same `schemaVersion`: consumers report a `condition.operator` error — the render/export fails, never a silent blanking |
| Unbound `field` | A `field.unbound` error: the render/export fails (D018 / CE5) - the runtime never invents data, never blanks silently |
| Unbound `conditional` | No `conditions` entry is a `condition.unbound` error - the node cannot execute |
| `repeat` without `collectionPath` | A `repeat.collection` error: the render/export fails |
| `styleHints` | Mapped to the target styling idiom (inline CSS today); unknown keys are dropped, never invented |
| `pageSetup` | Drives `@page` CSS (size, margins, running header/footer margin boxes, page counter) — identical generator shared by preview, exporters, runtime |
| `document.layout = "positioned"` | Runtime paginates (page box = size − margins, `pageHeader`/`pageFooter` roles on every page, repeat stride = `frame.height`, columns down-then-across); exporters emit absolute mm frames; Paged.js is never used on positioned documents |
| `totals[]` | Aggregates (`sum`, `count`, …, `runningValue`, `rowNumber`) computed per the rules below; `nodeIds` field nodes display the value, `scope`/`resetOn` set the bucket (see **Totals** section) |
| `text` nodes | Literal text; template expressions typed into Text are **never** evaluated (bindings/fields are the only data channel) |

Consumers must not invent data: fields absent from the data resolve to the unbound rule, never to guessed values.

**Case sensitivity (D023, 2026-12-23).** The engine resolves paths and keys
**exactly** (case-sensitive): runtime HTML/PDF, designer diagnostics and data
view/preview, expressions, formatter, exporters and model validation all match
keys and path segments exactly, with **no case-insensitive fallback**. A key
or segment that differs only by case resolves to no value (never a guessed
match). Only **import** handles case-insensitivity as an import correction:
importers whose legacy source language is case-insensitive canonicalize
table/field references to the declared model case at import, scope-aware:
within a repeat the loop alias stays the scope head (`command.name`), outside
a repeat the model root is used (`Command.name`). The implemented per-importer
rule: **Crystal Reports** and **FastReport (`.frx`)** are case-insensitive and
canonicalize; **Stimulsoft (`.mrt`)** canonicalizes only when `ScriptLanguage`
is VB/Basic (`VB`, `VisualBasic`, `Basic`) and is exact for `CSharp`,
`Platform`, `JavaScript`, `Blockly`, or missing/unknown; **SSRS/RDL**,
**JasperReports/JRXML**, **BIRT** and **DevExpress/REPX** preserve exact
matching (field identifiers are case-sensitive; REPX operators are
case-insensitive but field identifiers are exact) and must not silently map
case mismatches. Ambiguity handling belongs to the importer: a source
reference matching several declared names that differ only by case stays
unresolved / is an importer error-diagnostic, never a guess. The emitted IR is
canonical exact-case; pre-fix converted files with non-canonical bindings must
be re-imported. Exported `sample-data.json` and emitted templates use the
canonical declared keys. `fields[].path` and `fields[].modelPath` are authored
canonically, and `modelPath` is validated **exactly** (case-sensitive) by core
validation (`rpt-core::validate`, `rpts-v2.md` §9.1 invariant 27).

**Root-array first row (D022, 2026-12-23).** When a path is resolved from the
data root (no Repeat loop alias matches the head segment), a segment that
addresses a JSON array is interpreted as follows: a non-negative integer
segment is an explicit **0-based element index** on the array (`root.0.column`
reads the column of element 0, `root.1.column` of element 1; an out-of-range
index resolves to no value); a non-numeric segment selects **element 0** of
the array and continues the walk with the same segment against that element
when element 0 is an object (`root.column` → `data[root][0][column]`; a
non-object element resolves to no value). This is how report/page-scope fields
resolve — e.g. a `pageHeader` field bound to a root-array table column
(`sp_NoloVeicolo_Dettaglio.targa`), Crystal Reports semantics. A non-negative
numeric segment is valid in binding paths (`table.0.column`, accepted by
binding validation as array element access); `fields[].modelPath` stays the
index-free model leaf (`table.column`). Key lookup is exact/case-sensitive
(D023): a key that differs only by case resolves to no value; importers
canonicalize case-insensitive legacy references (above). An empty array,
missing key or non-container value resolves to no value — existing
`value.missing` / `value.required` rules apply, nothing is invented. Inside a Repeat, loop aliases resolve the current row first and are
unchanged; an unmatched head falls through to the same data-root rule. The
rule binds every consumer of the shared data-path walk: `field` nodes, dynamic
`runs`, `conditional` paths, guards evaluated on data paths, expressions
(`field("root.column")`), and totals/crosstab/chart paths resolved through the
shared root walk (row-relative resolution against the active row is unchanged).

### Totals (`totals[]`, D014 / WP4)

`totals[]` is the additive sibling registry of `bindings`/`repeats`/`conditions`: each entry is one
**computed aggregate value** the document displays and every consumer evaluates the same way.

```jsonc
{
  "id": "totalQtySum",          // ^[A-Za-z0-9_-]+$, unique across totals[]
  "nodeIds": ["ValTotal"],      // the field nodes that display it (usually one)
  "kind": "sum",                // see the kind list below
  "fieldPath": "orderlines.Qty",// the aggregated field; empty only for count/rowNumber
  "scope": "report",            // report | group | page
  "resetOn": "group.Customer"   // group scope only: the key path whose change resets the bucket
}
```

**Display rule.** `nodeIds` lists `field` nodes that render the total's value. A display node carries
**no `bindings` entry** (one data source per node — `validate` rejects the double source), and a node
may appear in at most one total. A `field` node with neither a binding nor a total membership follows
the unbound rule.

**Row source.** The rows a total aggregates are the values of the row source's `collectionPath` in the
data, where the row source is the `repeat` whose loop `alias` or `collectionPath` head **exactly**
names the head segment of `fieldPath` (case-sensitive, D023): exact alias first, then exact collection
head (table-qualified sources such as `{Orders.Order Amount}`); a head that matches neither is not a
row-source name. `fieldPath` may be alias-only (no column — valid for `count`). `count`/`rowNumber`
with an **empty** `fieldPath`, and any `fieldPath` whose head matches no repeat, use the first
body-level `repeat` in document order (the primary repeat).

**Row-relative field resolution.** The aggregated value of a row is `fieldPath` resolved against that
row: when the head exactly matches the row source's `alias` or `collectionPath` head, the head is
stripped and the remainder is the row key (`orderlines.Qty` → `row["Qty"]`, `Orders.Order Amount` →
`row["Order Amount"]`); an alias-only path yields the row itself; otherwise the path is the row key
as-is (`Qty` → `row["Qty"]`). Every key lookup is **exact** (case-sensitive, D023) — a key that
differs only by case resolves to nothing; importers canonicalize case-insensitive legacy references
to the declared case. A value missing from the row falls through to the data root (globals stay
visible; the data-root walk follows the D022 root-array first-row rule), then to no value.

**Kinds.** `sum | count | countDistinct | avg | min | max | stDev | stDevP | var | varP | runningValue
| rowNumber` — the fixed list of WP4. An importer never writes any other kind (an aggregate outside
the list stays an `Open` ledger row until the PR that both adds the kind and evaluates it). Readers
tolerate unknown kind values as an additive enum: the reader reports `enum.unsupported` and the
render fails (the `losses[]` ledger carries the source payload - never a silently blank canvas).

**Final kinds** (`sum`, `count`, `countDistinct`, `avg`, `min`, `max`, `stDev`, `stDevP`, `var`,
`varP`): the displayed value is the **completed bucket value** of the current scope — a grand total
reads the same everywhere in the document, a page total reads the finished page bucket. **Running
kinds** (`runningValue`, `rowNumber`): the displayed value is the accumulator as of the current row
(after it) when the display node sits inside a row of the row source; anywhere else the final
cumulative value (`runningValue` = the whole-collection sum, `rowNumber` = the row count).

**Accumulation rules** (normative, same in every consumer):

| kind | rule |
|------|------|
| `sum` | adds every row value; a row with no numeric value contributes nothing |
| `count` | +1 per row (values not read) |
| `countDistinct` | distinct row values within the bucket (any JSON type, compared by canonical value); rows with no value contribute nothing |
| `avg` | sum of the numeric values / how many contributed |
| `min` / `max` | smallest / largest among the contributed values: numeric values compare by value; when no numeric value contributed, string values compare lexicographically (ISO dates sort correctly); anything else contributes nothing |
| `stDev` / `var` | sample standard deviation / variance (n−1); **no value** when fewer than 2 values contributed |
| `stDevP` / `varP` | population standard deviation / variance; `varP` over a single value is 0 |
| `runningValue` | the cumulative sum as of each row |
| `rowNumber` | the 1-based row index as of each row |

An **empty bucket** is not invented data: `sum`/`count`/`countDistinct`/`rowNumber` over no rows are
`0` (determined, not guessed); `avg`/`min`/`max`/`stDev`/`var`/`stDevP`/`varP`/`runningValue` over no
contributing rows have **no value** and render the empty value with a warning.

**Scopes.**

- `report` — accumulates over the whole row source once; the bucket never resets. Evaluable by every
  consumer (runtime HTML/PDF, designer preview, exporters via the engine call).
- `page` — the bucket resets at each page boundary. Only the positioned runtime paginates, so only
  the runtime (HTML and PDF) evaluates it; flow documents and exporters render the placeholder with
  a warning instead of guessing a page.
- `group` — resets when `resetOn` (a field path) changes between consecutive rows. The bucket
  identity is the **group instance**: the key values of the repeat's group levels up to the one
  whose key `resetOn` names (same head rules as `fieldPath`). The positioned runtime feeds the
  buckets while it places the rows of a repeat that carries groups (WP8) and resolves the value
  where the group boundary prints (a header/footer placement carries the instance's row);
  `resetOn` must name one of the row source repeat's group keys. Consumers without the group walk
  (flow — groups are positioned-only —, exporters, `compute_totals`) render the placeholder with
  a warning; nothing invents a value.

Running kinds (`runningValue`, `rowNumber`) are defined for `scope: "report"` and, since WP8, for
`scope: "group"` (the accumulator resets with the group: the running value as of each row within
its instance, the row index within it). A running kind under `page` scope stays unresolved
(placeholder + warning).

**Numeric domain.** Accumulation uses exact `Decimal` arithmetic (D014 / WP5): the number's literal
text parses losslessly (serde_json `arbitrary_precision` carries it) and money never passes through
binary64 — the `loss.numeric.f64` sink is closed (`0.1 + 0.2 + 0.3` sums to exactly `0.6`).

**Unknown operator tolerance.** `validate` guarantees the structural invariants; consumers report
a `condition.operator` error on kinds they do not know, exactly like unknown condition operators.

**Consumers.**

| Consumer | Behaviour |
|----------|-----------|
| Runtime (HTML + PDF) | Accumulates report/page/group buckets while walking the data; display nodes render the resolved value (or the empty value + warning) |
| Designer preview | Same evaluation against the sample data; total display nodes show the computed value |
| Exporters | Emit a **call to the engine**, never a re-implementation and never the source string: Handlebars `{{rs-total "id"}}` (helper documented in the export README), Razor `@Model.Totals["id"]`, Liquid/Vue `{{ totals.id }}` (the host injects the engine-computed map) |

### Visibility guards (`visibilities[]`, D014 / WP7)

`visibilities[]` is the additive sibling registry of `bindings`/`repeats`/`conditions`: each entry is
one **visibility guard** — the node (and, for containers, its whole subtree) is hidden where the
guard script evaluates truthy. The semantics are **suppress** (hide-when-true), because the sources
carry suppress-shaped guards: Crystal `Suppress` formulas and RDL `Hidden` expressions lower
**direct** (the formula *is* the hide condition, and statement-based formulas keep working —
negating them at the IR would break the script shape), while jrxml `printWhenExpression` (a
show-when-true Java expression) lowers **negated** (`!(…)`).

```jsonc
{
  "nodeId": "Suppressed1",      // any node kind; one entry per node
  "expr": {                     // the lowered Rhai guard; `null` = unresolved guard
    "lang": "rhai",
    "source": "field(\"Command.name\") == \"x\""
  }
}
```

**Polarity and defaults.** No entry → always visible (the hand-written default). `expr: null` marks
a guard the import **could not lower** (ring-3 constructs, lowering failures): the object stays
**hidden**, the ledger keeps the `Open` row with the source payload — the object never ends up
always-visible, and the structure stays in the file for the author to fix. The same fail-safe
polarity applies at evaluation time: a guard script that **fails** hides the object too (content
the source may have suppressed never shows) and warns.

**Placement semantics.** The guard evaluates **where the node is placed** — row scopes are active
inside a repeat (a row-scoped suppression hides only its placement), and the positioned runtime
evaluates at placement time so the hidden subtree never enters the page stream (the page cursor is
known; the total page count is not yet — guards reading it evaluate against an absent value). A
hidden positioned box keeps reserving its source slot (the neighbours' frames do not move); a
hidden flow node contributes nothing to the flow. The design view shows the template intent — the
data view and the runtime evaluate.

**Consumers.**

| Consumer | Behaviour |
|----------|-----------|
| Runtime (HTML + PDF) | Evaluates the guard per placement; hidden → the node (and subtree) renders nothing; unresolved/failed → hidden + `VisibilityFailed` warning + the comment in HTML (the PDF carries the warning only) |
| Designer preview | Data view evaluates on the same engine (`evalExpr` facade, row scopes active); design view never evaluates |
| Exporters | Wrap the node in the target's if-construct around an **engine call**, never the source formula: Handlebars `{{#unless (rs-visibility "nodeId")}}`, Razor `@if (!(Model.Visibilities["nodeId"]))`, Liquid `{% unless visibilities["nodeId"] %}`, Vue `<template v-if="!(visibilities['nodeId'])">`; an unresolved guard emits only the comment |

### Expressions (`bindings[].expr`, D014 / WP5)

A binding whose source formula is not a plain single field reference carries a **script**: `expr` is
`{ lang: "rhai", source }` — the lowered Rhai of the source expression (D014, [`docs/EXPRESSIONS.md`](EXPRESSIONS.md)
is the alias catalog; three rings: Rhai stdlib / registered natives / `OutOfScope`). A binding may
carry `expr` **or** a `fieldPath`, never both (exactly one data source per node — validate enforces).
Producers lower at import time and **compile on the engine without evaluating** (data is absent);
a script that does not compile keeps the formula `Open` in the ledger with its source payload —
never silent, never a shortened formula.

**Evaluation contract** (same in every consumer; docs/RUNTIME.md has the pass rules):

- The script sees a **cursor**: `field("path")` / `param("name")` resolve loop-alias-first against
  the data root (the same path rules as field bindings), `total("id")` resolves the `totals[]`
  registry by id (final kinds = completed bucket, running kinds = as-of the current row, page scope
  = the finished page bucket), and the print-state aliases (`page_number()`, `record_number()`,
  `previous("field")`, `print_date()`, …) read the placement state. `field`/`param`/`total` return
  **no value** when the data has none — the script author handles the absence (the runtime never
  invents data).
- Local variables live in the script (`let`); Crystal Global/Shared variables are three runtime
  maps, one mechanism — Global/Shared persist across the evaluations of one render.
- Sandboxed: no file imports, no string `eval`, no `unchecked` feature, `set_max_operations(10_000)`,
  expression depth 32; looping stays enabled. Numbers ride on `Decimal` — **f64 is never used on
  money** (`loss.numeric.f64` is closed).

**Consumers.**

| Consumer | Behaviour |
|----------|-----------|
| Runtime (HTML + PDF) | Evaluates the script where the node is placed (loop scopes, page/record print state of the placement); failure → `expr.failed` error (the render fails) |
| Designer preview | Calls the **same engine** through the runtime facade (`evalExpr` on the vendored wasm — `rpt-runtime-wasm::eval_expr`); no second expression engine exists in TS |
| Exporters | Emit a **call to the engine**, never the source string: Handlebars `{{rs-expr "nodeId"}}`, Razor `@Model.Expressions["nodeId"]`, Liquid/Vue `{{ expressions["nodeId"] }}` (the host injects the engine-computed map keyed by node id) |

### Node style (`styleHints`, D014 / WP6)

`styleHints` is a **closed struct**, never a free map. Every field maps to a CSS
declaration in every consumer (`rpt-export-core::css` is the single generator;
the runtime paint style and the designer mirror it):

| Key | Unit / values | CSS |
|---|---|---|
| `fontFamily` | face name | `font-family` |
| `fontSize` | pt | `font-size: Npt` |
| `bold` / `italic` / `underline` / `strike` | boolean | `font-weight: 700` / `font-style: italic` / `text-decoration` |
| `textTransform` | `uppercase\|lowercase\|capitalize` | `text-transform` (the PDF layouter applies the same casing to the rendered words) |
| `color` / `background` | CSS color string | `color` / `background-color` |
| `borderTop/Right/Bottom/Left` | `{ width pt, style: solid|dashed|dotted|double, color }` | `border-<side>` shorthand (style defaults to `solid`) |
| `padding` | mm per side | `padding` |
| `hAlign` | `left\|center\|right\|justify` | `text-align` |
| `vAlign` | `top\|middle\|bottom` | `vertical-align` |
| `letterSpacing` | mm | `letter-spacing` |
| `lineHeight` | ratio of the font size | `line-height` |
| `breakBefore` / `breakAfter` | `page\|avoid` | `break-before` / `break-after` |
| `keepWithNext` | boolean | canvas/chunker semantics (a wrapper pairing the block with its follower) — not a CSS declaration |
| `canGrow` | boolean, positioned | grow-to-fit: the runtime measures the content and grows the frame (§Layout behavior tokens); structural, not a CSS declaration |
| `textRotation` | `0\|90\|180\|270`, positioned text/field | a CSS transform of the swapped content box / the PDF text matrix |
| `dropShadow` | boolean, positioned | `box-shadow: 1.5mm 1.5mm 0 rgba(0,0,0,0.35)` / a translucent PDF fill |
| `cornerRadius` | mm, positioned | `border-radius` / a rounded PDF path |

Readers migrate the pre-WP6 map keys in memory (`fontWeight`→`bold`,
`fontStyle`→`italic`, `textDecoration`→`underline`/`strike`, `textAlign`→
`hAlign`, `backgroundColor`→`background`). Unknown keys and the retired sinks
(`margin*`, `width`, `display`) are **hard read errors** —
nothing ever looks saved while being ignored. Source attributes outside the
struct never land in the file: the importers emit an `Open` ledger row
(`loss.style.map`) per distinct attribute.

### Layout behavior tokens (`canGrow`, `textRotation`, `dropShadow`, `cornerRadius`, PR3)

The four tokens execute on the **positioned** surfaces (designer, runtime HTML
and PDF, exporters); a flow document carrying one fails validation
(`style.positioned-only`) instead of silently dropping it.

- **`canGrow`** is a vertical grow-to-fit intent. The runtime measures the
  content at placement time with the same wrap/paragraph metrics the PDF
  painter uses (AFM, so HTML and PDF agree) and the node's effective height is
  `max(frame.height, measured)`:
  - a text/field leaf measures its resolved words (runs and their paragraph
    metrics included); an image measures its intrinsic aspect height at the
    frame width (static assets and per-row data images alike); a container
    (`section`/`conditional`) grows to its children's extent
    (`max(child.y + effective height)`).
  - the growth extends the enclosing body box, repeat row or group band; the
    following body siblings/rows shift and the paginator breaks on the grown
    height. Absolutely placed siblings inside the same container keep their
    authored frames (a positioned container is not a flow box).
  - measurement uses the value known at placement time and resolves the same
    values the render will (path-bound fields, totals, inline runs and
    script-bound values; a side-effecting value script therefore runs at
    placement and again at render — keep value scripts pure). A `totalId`
    display node is measured with the aggregate accumulated so far (the final
    total may be longer; the frame keeps the measured height and the overflow
    clips with `layout.overflow`); a page-header/footer stamp measures with no
    loop scope and its grown extent still enlarges the reserved band.
  - the runtime and the exporter measure/derive the same box; the designer's
    design view sizes a growable leaf from its placeholder content
    (`height: auto`) — the runtime preview measures the real values.
  - `canGrow` applies to `text`, `field`, `image`, `section`, `repeat` and
    `conditional` nodes (`style.can-grow-kind` otherwise), and never combines
    with `overflow: truncate` (`style.can-grow-overflow`) or a 90/270 rotation
    (`style.can-grow-rotation` — both change each other's wrap width).
- **`textRotation`** is a closed quarter-turn set (`0|90|180|270`, degrees
  counter-clockwise) on text/field leaves. HTML lays the words out in the
  swapped content box and maps it back with
  `translateY(height) rotate(-90deg)` (90) / `translateX(width) rotate(90deg)`
  (270) / `rotate(180deg)` (180); the PDF applies the same rotation matrix to
  the text ops.
- **`dropShadow`** is a documented preset: offset 1.5 mm right/down, no blur,
  35% black. HTML uses `box-shadow`; the PDF paints the same rounded rect
  behind the box with a constant-alpha `ExtGState` (`/ca 0.35`).
- **`cornerRadius`** is a square radius in mm, clamped to the box half-extents.
  HTML uses `border-radius`; the PDF fills/strokes the rounded rectangle path
  (each border side paints its straight segment plus both adjacent quarter
  arcs; a uniform border renders identically, per-side colors paint the later
  side over the shared corner).

### Formatting (`fields[].format`, D014 / WP6; PR4 remainder)

`field.format = { kind: "number" | "date" | "boolean", pattern, suppressIfZero?,
reverseSign? }` formats the display of any value bound to that field. The
pattern speaks a **closed token grammar** (`rpt_core::check_format_pattern` —
validate rejects anything else loudly; importers emit an `Open` row
(`loss.format.patterns`) instead and the raw value stays visible):

- **number**: optional `'literal'` prefix/suffix, then `[#]*([,][#]{3})*0([.][0]+)?%?`,
  optionally followed by `;` and a negative section (e.g. `0`, `#,##0`,
  `0.00`, `#,##0.00`, `'$'#,##0.00`, `#,##0.0%`, `#,##0.00;(#,##0.00)`).
  The negative section renders the magnitude; a section wrapped in `(…)` is
  bracketed (the importer maps Crystal `Bracketed` to it). Without a negative
  section a negative value gets the leading `-`. Grouping inserts thousands
  separators; decimals round half-up from the number's literal text
  (serde_json `arbitrary_precision` — no binary64); `%` multiplies by 100. The
  separators are self-describing: the later of `.`/`,` is decimal when both
  appear, and a lone separator followed only by `0`s is decimal, so the locale
  variant `#.##0,00` is valid and renders with its own symbols (grouping `.`,
  decimal `,`).
- **date**: elements `yyyy yy MMMM MMM MM M dddd ddd dd d HH hh mm m ss s a`
  joined by literal separators (e.g. `yyyy-MM-dd`, `dd/MM/yyyy HH:mm`,
  `dddd dd/MM/yyyy`). `MMMM`/`MMM` are the full/abbreviated English month
  name, `dddd`/`ddd` the full/abbreviated English weekday, `a` is `AM`/`PM`,
  `hh` is the 12-hour clock.
- **boolean**: `trueFalse | yesNo | onOff | oneZero | tF | yN`.

The two optional presentation flags close the Crystal numeric display intents
that are not pattern tokens:

- `suppressIfZero`: a zero magnitude (after rounding) renders the empty string.
- `reverseSign`: the displayed sign flips (a positive value renders negative and
  vice versa; zero stays zero).

`one_currency_symbol_per_page` is page-scoped and stays a per-field `Open` row
(the closed grammar has no page-level construct); `TrailingMinus` and a
zero-value string without zero suppression keep their rows for the same reason.

Resolution: a binding path matches its catalog field **exactly**
(case-sensitive, D023): an exact full-path match wins even when that field
declares no format (no fallthrough); if no exact full-path match exists, the
first path segment (loop alias / table qualifier) is stripped and the
remainder matches **exactly**. There is no case-insensitive fallback — a path
that differs only by case renders raw (importers canonicalize case-insensitive
legacy references to the declared case). Values that do not parse for the kind
render raw. Every consumer executes the same formatter: the runtime (HTML +
PDF), the expression engine
(`format_value`, the `ToText`/`CStr` lowering target) and the designer data view
(`renderIr.ts`). The exporters emit a **call to the engine**
(`{{rs-format "nodeId"}}` / `@Model.Formats["nodeId"]` /
`{{ formats["nodeId"] }}`) resolved by the host like `rs-expr`/`rs-total`.
Script-bound (`expr`) nodes render raw — the script owns its display.

Crystal formula `ToText`/`CStr` with a literal pattern lowers to
`format_value(value, "pattern")`: the pattern validates at import time against
the same closed grammar (an invalid literal is an `Open` row, never a runtime
surprise), and the value dispatches by its own type — a date string formats as
a date, a number as a number, a boolean as a boolean. The numeric
`ToText(value, decimals[, thousandsSeparator])` form composes the equivalent
closed pattern (`0`, `0.00`, `#,##0.00`); Crystal's lone `#` placeholder lowers
to the integer form `0`.

### Page tokens (`{page}` / `{pages}`, D014 / WP6; rendering WP14)

A page-number construct (Crystal page specials, RDL `Globals!PageNumber`,
Jasper `$V{PAGE_NUMBER}`, BIRT auto-text, FastReport/Stimulsoft/DevExpress
page tokens) becomes a **text node carrying the `{page}` / `{pages}` template**
(or a `runningHeader`/`runningFooter` text) — never the `showPageNumbers` bool,
which importers no longer write (it stays a designer-authored convenience for
the standard `n / total` counter, rendered in the `@bottom-right` margin box).
Substitution: `@page` margin boxes expand the tokens to `counter(page)` /
`counter(pages)`; the runtime cursor substitutes them in body text wherever the
runtime owns pagination (positioned HTML + PDF, PDF margin boxes). Flow body
tokens resolve too (D014 / WP14): the flow PDF writer substitutes them in a
post-pass over the laid-out bytes — wrapping never depends on page numbers, and
the digits are never wider than the token glyphs, so no laid-out line reflows —
and Paged.js hosts resolve them through the `@rpt-studio/runtime`
`pageTokens` handler (stateless, `afterRendered(pages)` gives the total; the
pure `substitutePageTokens(root, page, total)` walks the text nodes; the
designer's design view keeps the literal template — the token is the WYSIWYG of
the intent). The remaining literal case is **direct browser print without
Paged.js**: no DOM hook exists there (the pagination happens at print time) —
the guidance for hosts is: page numbers in the body ⇒ `renderToPdf` or Paged.js.

### Parameters (`fields[].prompt/default/multi`, D014 / WP6)

A prompted parameter is a `fields[]` entry: `prompt` is the string a host shows
when asking for a value, `default` is a scalar initial value, `multi` marks a
multi-value prompt (binds as an array). `validate` rejects an empty `prompt`
and a non-scalar `default`. Expression-backed defaults stay `Open`
(`loss.param.defaults`) — they need the host data (D010). The designer does not
prompt; hosts do.

### Data model (`dataSources[].model`, D019)

A `dataSources[]` entry may carry `model`: a neutral, inert description of the
source's shape — `version` plus a `root` node of `{name, kind, label?,
description?, nullable?, sourcePath?, children?, item?}`, where `kind` is the
closed set `object | array | string | number | date | boolean | mixed`. The
model opens no connection and executes no query (D006/D010 unchanged); it is
optional, and a document without one is unchanged.

`fields[]` stays the bindable projection: `fields[].path` is the path the
runtime binds (alias-relative inside a repeat), while `fields[].modelPath`
names the absolute leaf inside the model of the field's `sourceId`
(`order.lines.sku`). A `modelPath` requires `sourceId`, must resolve to a leaf
and must match the field `type` (`mixed` accepts any); one model leaf may back
several aliases, and the display `format` may differ per alias. The node shape,
the invariants (unique siblings, `object` → non-empty children, `array` →
item, leaves carry neither, depth 32, name grammar) and the XML mapping
(`@attr`, `#text`, repeated elements → array) are specified in
[docs/formats/rpts-v2.md](formats/rpts-v2.md) §9.1 (invariants 26–27).

## Compatibility policy

- The designer always writes the newest `schemaVersion` it supports.
- Exporters and the runtime declare a `supportedFormatVersions` range; the extension refuses to run them against unsupported files.
- Format changes are documented in the changelog below **before** any implementation lands.

## Changelog

- **v0** (current): initial IR shape — `meta`, `pageSetup`, `fields`, `document`, `bindings`, `repeats`; `conditions[]` added additively below.
  - Workspace project files renamed to `.rpts` (`report.rpts`); the pre-rename name `report.rptstudio.json` is still accepted on load (same schema, no version change).
  - Producer contract added: normative invariants enforced by `rpt-core::validate` + conformance suite (`crates/rpt-import-core/tests/format_conformance.rs`).
  - Subreport inlining convention: sections named by the placeholder object, `{sectionId}-{nestedId}` id namespacing, fields merged by path, `subreport 'X': …` loss-ledger provenance.
  - **Additive: conditional nodes specified** — node kind `conditional`, optional `conditions[]` registry (`nodeId`, `fieldPath`, `operator`: `truthy`/`falsy`/`equals`/`notEquals`, scalar `value` for comparisons). Same `schemaVersion`; readers without the feature ignore `conditions` (serde default); an operator a consumer cannot execute is a `condition.operator` error. Numeric comparators (`gt`/`gte`/`lt`/`lte`) and `else` branches are the next additive candidates — no version bump.
  - **Additive: loss ledger specified (D014 / WP1)** — optional `losses[]` (`catalogId`, `status` `open`/`outOfScope`, `sourceRef`, `occurrenceId`, `message`, `payload`, `nodeIds`) and `decisions[]` (`occurrenceId`, `catalogId`, `sourceRef`, `patch`) in the file; catalog in [docs/LOSS-MAP.md](LOSS-MAP.md). Same `schemaVersion`; pre-ledger files load with empty registries, producers always write them. WP2 closed the bridge: every importer emits the ledger, the three-string `lossiness` envelope no longer exists.
  - **v1 — positioned layout (D014 / WP3)**: `document.layout: "positioned"`, per-node `frame {x, y, width, height}` (signed mm origin, mm extent), section `role: "pageHeader" | "pageFooter"`, `pageSetup.columns`. Positioned documents carry `schemaVersion: "1"`; flow documents stay `"0"`. A `"0"` reader refuses `"1"` files. Unit conversion contract (`rpt-core::units`): integer µm arithmetic, mm at 3 decimals; page preset only within 0.5 mm. Positioned pagination is the runtime's job (HTML + PDF); Paged.js remains flow-only.
    - **All importers produce positioned documents**: bands become framed sections (band height = the source band extent, else `max(y + height)` of the children), every mapped object carries its source geometry converted through `rpt-core::units`, page bands become `role` sections (footer anchored at the bottom of the content box), `columnCount`/`Columns` set `pageSetup.columns`. Free-form bodies (RDL `Body`, BIRT `body`) translate absolute positions into the paginator's stack shift (`frame.y` = top - running cursor; negative = overlap). The geometry loss family closes: `loss.geometry.positions`, `loss.band.page-joined`, `loss.band.page-mixed` and the `columnCount` note emit no entries anymore.
  - **Additive: totals specified (D014 / WP4)** — optional `totals[]` registry (`id`, `nodeIds`, `kind`: `sum|count|countDistinct|avg|min|max|stDev|stDevP|var|varP|runningValue|rowNumber`, `fieldPath`, `scope`: `report|group|page`, `resetOn`). Same `schemaVersion`; pre-totals files load with an empty registry, producers always write it. Display nodes are field nodes without bindings (validate enforces). Accumulation semantics in the **Totals** section above; the importers close the whole-formula aggregate rows (`loss.total.summary` for Crystal summaries/Jasper variables/BIRT `Total.*`/FRX totals/MRT `Sum(...)` and the REPX/FRX inline aggregates) into totals in the same change — unknown aggregates stay `Open` until the PR that both adds the kind and evaluates it.
  - **Additive: script bindings specified (D014 / WP5)** — optional `bindings[].expr` (`{ lang, source }`; this producer writes `"rhai"`). A binding carries `expr` **or** a non-empty `fieldPath`, never both (validate enforces). The seven importers lower compound/fieldless/print-state formulas to whole Rhai (`docs/EXPRESSIONS.md` is the alias catalog) and compile on the engine at import time; the runtime evaluates scripts where the node is placed, the preview calls the same engine via `evalExpr`, and the exporters emit engine calls (`{{rs-expr "nodeId"}}` / `@Model.Expressions["nodeId"]` / `{{ expressions["nodeId"] }}`). Evaluation semantics in the **Expressions** section above. Numbers in scripts and totals ride on exact `Decimal` (serde_json `arbitrary_precision`): the `loss.numeric.f64` sink is closed.
- **Additive: style struct, field formats, page tokens, parameters (D014 / WP6)** — styleHints is the closed NodeStyle struct (§Node style; pre-WP6 map keys migrate in memory, unknown keys are loud errors); `fields[].format` speaks the closed token grammar (§Formatting; the runtime, the designer and the exporters execute it); page-number constructs lower to {page}/{pages} templates (§Page tokens; showPageNumbers is no longer an import destination); parameters carry prompt/default/multi (§Parameters). Same schemaVersion; the geometry/totals/expression semantics are unchanged.
  - **Additive: visibility guards specified (D014 / WP7)** — optional `visibilities[]` registry (`nodeId`, `expr` `{ lang, source }` or `null`). The guard hides the node (and its subtree) where the script evaluates truthy (suppress semantics: Crystal `Suppress`/RDL `Hidden` lower direct, jrxml `printWhenExpression` negated — §Visibility). `expr: null` is the unresolved-guard marker (hidden, ledger keeps the `Open` row with the payload); absence from the registry is the always-visible default. Same `schemaVersion`; pre-WP7 files load with an empty registry, producers always write it. The runtime evaluates per placement (positioned: at placement time, subtree included), the preview evaluates on the same engine in the data view, and the exporters wrap the node in the target's if-construct around the engine call (`{{rs-visibility "nodeId"}}` / `@Model.Visibilities["nodeId"]` / `visibilities["nodeId"]`); `loss.cond.suppress` closed on the corpus in the same change (`ConditionOperator::Other` is not an import destination).
  - **Additive: repeat groups specified (D014 / WP8)** — optional `repeats[].groups[]` registry (`id`, `keyPath`, `sortDir` `asc|desc|none`, `repeatHeader`, `header`/`footer` band sections; invariant 15). **Positioned-only**: a flow document carrying groups fails validation (like frames/roles/columns). The positioned paginator stable-sorts the rows by the keys (per-level `sortDir`, Decimal-exact comparisons), breaks at key change, prints the bands at the boundaries (header with the group's first row active, footer with the last, closing innermost-first, keep-with-next on the header, `repeatHeader` re-prints on continuation pages); nested repeats with groups render flat + `groupsUnsupported` (§Groups). Group-scope totals resolve per instance (§Totals; running kinds under group scope included); the preview data view mirrors the walk; the exporters wrap the bands in the target's group-start/end construct around the engine call (`rs-group-start`/`rs-group-end`, `Model.GroupStarts/GroupEnds`, `groupStarts`/`groupEnds`). The importers lower the corpus group constructs in the same change (crystal groups+band pairing, jrxml `<group>`, birt `keyExpr`, rdl row-hierarchy groups, frx/mrt `GroupHeaderBand` conditions, repx `GroupFields`): `loss.group.bands` and `loss.group.key` are zero on the corpus; unmappable keys (period/hierarchical grouping, Top-N sorts) and pagination options (`loss.group.options`) keep rows. Pre-WP8 files load with an empty registry.
- **Render-only amendment: flow body page tokens resolve (D014 / WP14)** — no IR change, no schema change, no ledger rows. The flow PDF writer substitutes `{page}`/`{pages}` in a post-pass over the laid-out bytes (never pre-layout: wrapping must not depend on page numbers; the digits are never wider than the token glyphs, so no laid-out line grows); Paged.js hosts resolve them through the `@rpt-studio/runtime` `pageTokens` module (stateless handler, `afterRendered(pages)` gives the total — §Page tokens). The only literal surface left is direct browser print without Paged.js (no DOM hook exists there) — documented degradation, not a loss row.
  - **Additive: rich text, images and tables specified (D014 / WP9)** — node kinds `image` and `table`, `node.runs[]` (closed `RunStyle`: fontFamily/fontSize pt/bold/italic/underline/strike/color/letterSpacing mm; `"\n"` = the break marker; invariant 16), `node.assetId` + the `assets[]` registry (`{id, mediaType image/*, dataBase64}`; sha256-hash-keyed dedup at import; a placement without data is legal — no row, runtime empty box + warning; invariant 17), `node.table` (`TableDef`: columns in mm, rows of spanned cells with leaf content subtrees; auto-placement, collisions/overflow rejected; invariant 18). Same `schemaVersion` (additive): pre-WP9 readers refuse the new kinds on deserialization (explicit), producers always write them. The runtime renders runs/images/tables in flow + positioned HTML and in the PDF (faces per run; JPEG `/DCTDecode` verbatim, PNG raw samples + `/SMask`, BMP; whole-row flow breaks, positioned clip + warnings `missingAsset`/`unsupportedImage`/`tableOverflow`); the preview mirrors the same HTML; the four exporters emit the shared HTML shape directly (span/img/table — no engine call, data URIs inline). The seven importers lower the corpus constructs (crystal rich objects + OLE pictures, jrxml data-URI `<image>`s, rdl `EmbeddedImages`/`Image` items/`Paragraphs` runs, frx `PictureObject`, mrt `Image` components + image `Resources`, birt `embedded-images`, repx `XRPictureBox`): `loss.kind.rich-text` and `loss.kind.image` are zero on the corpus (§Runs/§Images/§Tables). PR2 extends the same additive shape with `runs[].fieldPath`/`expr` (inline dynamic runs), `runs[].paragraph` (line spacing/indents), run `strike`/`letterSpacing` and the dynamic-run engine calls (`rs-run`/`Model.Runs`/`runs`).
  - **Additive: checkbox specified (D014 / WP10)** — node kind `checkbox` + the closed empty-by-design `node.checkbox` def (§Checkbox; invariants 19–20). Same `schemaVersion`: pre-WP10 readers refuse the kind on deserialization (explicit), producers always write it. The boolean value resolves through the bindings registry exactly like a field (checkbox is now a valid binding target; invariant 4 wording updated) — strict JSON-boolean semantics, anything else renders unchecked + `checkboxFailed` (runtime additive warning). The runtime renders the native input in flow/positioned HTML and table cells; the PDF draws the 9 pt square border + the 2-segment check path (no glyph); the four exporters emit the target's native markup with the truthiness conditional over the binding; the frx/mrt/repx importers lower `CheckBoxObject`/`StiCheckBox`/`XRCheckBox` (plain `[Source.Column]` token → fieldPath, single formula token → lowered script, `Checked`/`CheckState` literal → constant script; static/mixed values keep the `loss.kind.checkbox` row with the source as payload, the placement stays unchecked). The three call-sites that carried the row (frx `CheckBoxObject`, mrt `StiCheckBox`, repx `XRCheckBox`) split per construct family in the same change.
  - **Additive: barcode specified (D014 / WP10)** — node kind `barcode` + the closed `node.barcode` def (`{ symbology }` over the set `code128 | code39 | ean13 | qr`; §Barcode; invariants 21–22). Same `schemaVersion`: pre-WP10 readers refuse the kind on deserialization (explicit), producers always write it. The value resolves through the bindings registry exactly like a field (barcode is now a valid binding target) — strict text semantics (strings as-is, numbers through the fields' `String()` conversion), anything else renders the empty box + `barcodeFailed` (runtime additive warning; `ExprFailed` when the script fails), encoder rejections (charset/length/EAN check) keep the empty box and name the constraint. Pinned geometry: flow module 0.5 mm, bar height 12 mm, quiet zone 2 modules (1-D, horizontal only) / 4 modules (QR); positioned barcodes fill the frame box; the same geometry renders in the HTML SVG and the PDF rects (one rect per merged dark run — the PDF bars ship in the same change, docs/EXECUTIVE-PLAN §WP10). The four exporters emit the engine call (`{{{rs-barcode "nodeId"}}}` / `@Html.Raw(Model.Barcodes["nodeId"])` + the generated `Dictionary<string, string> Barcodes` model member / `{{ barcodes["nodeId"] }}` / `<span v-html="barcodes['nodeId']">` inside the positioned wrapper box); the host resolves value + symbology through the runtime encoder (`barcodeSvg` / `barcodeSvgByNode` on the `@rpt-studio/runtime` facade, wasm `barcode_svg` / `barcode_svg_by_node`); the frx/mrt importers lower `BarcodeObject`/`StiBarCode` (plain token → fieldPath, single formula token → lowered script, literal → constant script; a symbology outside the closed set keeps the `loss.kind.barcode` row with the source name as payload and an unbound placement — postal `ZipCodeObject`/`ZipCode` included; no value source → unbound placement, no row).
  - **Additive: crosstab specified (D014 / WP10)** — node kind `crosstab` + the closed `node.crosstab` def (`{ rowKeyPath, colKeyPath, measurePath, agg, totals? }` over the finalizable `TotalKind` values; §Crosstab; invariants 23–24). Same `schemaVersion` (additive): pre-WP10 readers refuse the kind on deserialization (explicit), producers always write it. The node carries **no binding** — the def paths are the data source; the matrix aggregates at render time over the row source (the repeat the measure path names, else the primary repeat), keys keep first-seen arrival order, a never-observed combination renders the empty cell (never a zero), and `crosstabFailed` warns on a missing/non-array row source (runtime additive warning). The runtime renders the matrix in flow + positioned HTML (even column widths over the content box / frame box; cell case: no colgroup — documented degradation) and in the PDF through the table machine (the same strings — the correspondence is pinned in the goldens); the four exporters emit the engine call (`{{{rs-crosstab "nodeId"}}}` / `@Html.Raw(Model.Crosstabs["nodeId"])` + the generated `Dictionary<string, string> Crosstabs` model member / `{{ crosstabs["nodeId"] }}` / `<span v-html="crosstabs['nodeId']">` inside the positioned wrapper box); the host resolves the def against the data through the runtime walk (`crosstabHtmlByNode` on the `@rpt-studio/runtime` facade, wasm `crosstab_html_by_node`); the crystal importer lowers the closed 1×1×1 discrete shape (grand-total levels → the totals flags, the grand-total suppress flags honored — no row; `showGrid` + empty-row/column suppression close into the def with the pinned grid border / all-empty drop semantics; the remaining grid options keep ONE consolidated `loss.kind.crosstab` row naming every option the matrix renders without — multi-level/period/formula dimensions, ambiguous measures and Count keep their `Open` rows).
  - **Additive: chart specified (D014 / WP10)** — node kind `chart` + the closed `node.chart` def (`{ kind, categoryPath, series[{ path, agg }] }` over `bar | line | pie` and the finalizable `TotalKind` values; §Chart; invariants 25–26). Same `schemaVersion` (additive): pre-WP10 readers refuse the kind on deserialization (explicit), producers always write it. The node carries **no binding** — the def paths are the data source; the points aggregate at render time over the row source (the repeat the category path names, else the primary repeat), categories keep first-seen arrival order, an unobserved category renders the gap (never a zero), a multi-series pie is rejected by validation instead of silently dropping series, and `chartFailed` warns on a missing/non-array row source (runtime additive warning; zero rows render empty without a warning). Pinned geometry (palette/axis/label/line sizes, the 70 mm flow height, the 26 mm legend column) feeds the HTML SVG and the PDF vector ops — the correspondence is pinned in the goldens; the four exporters emit the engine call (`{{{rs-chart "nodeId"}}}` / `@Html.Raw(Model.Charts["nodeId"])` + the generated `Dictionary<string, string> Charts` model member / `{{ charts["nodeId"] }}` / `<span v-html="charts['nodeId']">` inside the positioned wrapper box); the host resolves the def against the data through the runtime walk (`chartSvgByNode` on the `@rpt-studio/runtime` facade, wasm `chart_svg_by_node`). The importers lower the closed shape in the same change (crystal graph types bar/line/pie/doughnut, rdl `<Type>`/`<ChartType>`, jrxml `<barChart>`/`<lineChart>`/`<pieChart>`, birt `ChartWithAxes`/`ChartWithoutAxes` models, mrt plain `ClusteredColumnSeries`/`LineSeries`/`PieSeries`): empty shells (the corpus carries one in RDL and BIRT) lower to the explicit empty chart (`chart: { empty: true }` + the `chart.empty` warning, D018 / CE6), while stacked/3-D/dual-axis/radar variants, multi-series pies and non-field axes keep their `Open` rows with the source as the payload.
   - **Subreport links lower (D014 / WP10)** — no IR change, no schema change, no new constructs: the Crystal importer wires `Subreport.links` into the nested references. Every `{?param}` lowering site inside the inlined subtree (field objects, text runs, formula bodies) reads the parent value that feeds the link — a plain field binds the parent field path, a `{@formula}` main side inlines the parent formula's lowered script at the rewrite point (C-corrective; the parent formula's refs join the merged catalog at the link lowering, no extra refs ride the script) — with cursor semantics scope-first like any field ref (a per-row subreport inside a repeat resolves the current row's value), and the linked parameter's prompt definition never reaches the merged catalog. Duplicate links on one parameter resolve first-wins (permanent convention). Unwirnable links (no resolvable parameter name, running-total/SQL main side, a non-lowering formula main side) keep the `loss.kind.subreport` `Open` row with the main field as the payload; the subreport-side join column rides the record selection, which stays with the host data (D010). External subreport placeholders (rdl/jrxml/frx/mrt/repx) are unchanged.
   - **Additive: repeat row filters specified (D014 / WP11)** — optional `repeats[].filter` (`{ lang, source }`; this producer writes `"rhai"`; invariant 27). The lowered source record selection keeps the rows where the script evaluates truthy; absence = no filter. Same `schemaVersion` (additive): pre-WP11 files load without the key, producers write it only when the selection lowers — an unlowered selection keeps the `loss.filter.expression` `Open` row with the payload and the repeat renders the full collection. The selection is the repeat's **row source**: the positioned paginator (grouping sorts the selected rows before breaking), the flow chunker (HTML + PDF), the report-scope totals and the crosstab/chart row-source walks all read the selected rows; a failed script drops its row with the additive `filterFailed` runtime warning (§Filters). The preview data view evaluates the same script on the same engine; the four exporters wrap the row content in the target's if-construct around an engine call (`rs-filter`, `Model.Filters`, `filters`), never the source formula. The importers lower the source constructs in the same change: crystal `RecordSelectionFormula`, jrxml `<filterExpression>`, mrt/frx data band `Filter`; SQL/connection text stays `OutOfScope hostData` (redacted — the password fixture pins it).
  - **Additive: loss panel, resolve decisions and deterministic ledger (D014 / WP12)** — `meta.importer` (optional) names the producing importer (`crystal | rdl | jrxml | birt | frx | mrt | repx`); hand-written files omit it. Same `schemaVersion` (`#[serde(default)]`, producers write it). The designer's Losses view reads `losses[]` from the open file (status/catalog/importer filters, jump to a still-existing `nodeIds` hint — dangling hints never error) and offers the capability-backed **resolve** patches (`binding`, `filter`, `visibility`, `chart`, `crosstab`, `barcode`, `format`, `style`, `param`, `groupKey`): a patch whose kind does not match the row's catalog is rejected, the applied patch removes the occurrence and records `{ occurrenceId, catalogId, sourceRef, patch }` in `decisions[]`. At re-import the previous decisions replay when the `occurrenceId` returns; orphans stay conserved; a non-applying target keeps the row `open` (pending). `loss-ledger.md` is the deterministic projection (same IR → same bytes, no timestamp, sorted by occurrence id): assets as id + media type + sha256 + byte length — never base64 — and every string passes a `Password=`/`Pwd=` redaction (the WP11 password test remains the first guard). The corpus gate (`fidelity.rs`) keeps only `OutOfScope` entries (zero `Open` rows, D018 / CE6): no geometry and no ring-1/2 formula row survives; the crystal fixture's `Line1`/box shapes lower to bordered frames in the same change. The occurrence id is now exactly the documented **16 hex chars** of sha256(catalogId + NUL + sourceRef) (the previous implementation emitted 16 bytes = 32 chars; the schema pattern was already 16).
  - **v2 — semantic reshape (D015) + sealed container (D016): specified in [docs/formats/](formats/), not here.** `schemaVersion "2"` inlines the registries on the node (`data`/`repeat` with `groups[]`/`filter`/`condition`/`hideWhen`/`totalId`), adds `label`/`notes`, extended inert section roles, `pageSetup.grid` + micrometre-coherent `gridRef` (the grid is derived intent; frames stay the rendering truth), `behavior`, the WP8 **evaluated** `groups[]` (the early flat `groupBy` draft is withdrawn), `kind: "image"` with hybrid sources (relative path or `data:` URI; external assets under `assets/` with the naming rule and `label` trace), `table`/`checkbox`/`barcode`/`crosstab`/`chart` and text `runs[]` (the D014 closures), `fields.format/prompt/default/multi/description/sourceId`, `meta.version/author/importer`, declarative `dataSources[]` (inert — D006/D010 execution rules unchanged), optional `$schema`, and decouples `layout` from `schemaVersion`. Readers accept `"0"`/`"1"` via in-memory migration (normative parity: same HTML + warnings before and after); producers write `"2"` only. A reportset has three forms — file `orders.rpts`, container `orders.rpts/` (manifest + `assets/` + `sample-data.json`), sealed `orders.rptz` — one id, transparent promotion. The `.rptz` container (file-collection entries + per-entry raw DEFLATE, `containerVersion 1`; no CBOR) seals the whole reportset into one file. Normative changelogs live in the new folder; this entry is the pointer.
  - **Additive: first-class variables, group pagination options and the CE3 visual kinds (D018 / CE3)** — `variables[]` (`id`, `name`, `expr`, `scope` `report|group|row`, `initial?`, `resetOn?`; §Variables): every declaration is executable, used or not, usages lower to `variable("id")` engine calls; the runtime evaluates per instance with dependency discovery and a `variableFailed` warning; the importers preserve the MRT/Jasper/RDL declarations (aggregate Jasper variables keep lowering into `totals[]`). `groups[]` gains `keepTogether`, `visibleGroupsPerPage`, `startNewPage`, `union` `none|withFirstDetail|onEveryPage`, `minHeightToStartNewPage`, `resetPageNumber` (§Groups): the positioned paginator executes every option, the exporters declare them on the group wrapper, the importers map Crystal/Jasper/RDL/DevExpress sources. Node kinds `gauge`, `sparkline` and `map` (+ the closed `gauge`/`sparkline`/`map` defs, §Gauge/§Sparkline/§Map) render in the designer, the exporters (engine calls `rs-gauge`/`rs-sparkline`/`rs-map`) and the runtime (HTML + PDF); a map's GeoJSON geometry is host data (the adapter contract). The crosstab def gains multi-level `rowKeys`/`colKeys` (the REPX `XRPivotGrid` lowering); `image.path` binds a blob field per row (HTML + PDF). RDL `CustomReportItem` and Crystal flash are `OutOfScope foreignRuntime`; Crystal map layers and OLAP cubes are `OutOfScope hostData`. No `Open` row survives for `loss.formula.variables`, `loss.group.options` or `loss.meta.exotic-kind`.
