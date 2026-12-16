# Import support matrix - what every format does and does not support

Per-format support status of the seven importers (`rpt-import-core`), accurate as
of CE6 (D018: 65 of 65 in-scope catalog rows closed on the pinned corpus -
[LOSS-MAP.md](LOSS-MAP.md) §21/§25). Every "not supported" item
below is a **loss-ledger entry** the import writes into the `.rpts` file
(`catalogId` in [LOSS-MAP.md](LOSS-MAP.md)): nothing is dropped or approximated
silently. A malformed source fails the import with a typed error instead
([IMPORTS.md](IMPORTS.md) §Decode diagnostics). The "closed by" column names
the work package that closed (or claims)
the construct (`EXECUTIVE-PLAN.md` §5, internal); entries without a
plan stay visible until one claims them.

> **D018 - coverage or error (2026-11-18).** `Open` is not an accepted outcome:
> every catalog row ends `Closed` or `OutOfScope` for one of the four external
> boundaries, and a construct that cannot be lowered becomes a structured import
> error, never a placeholder. The per-row "keeps the `Open` row" notes describe
> source constructs outside the closed shape (the row is the defect marker);
> CE6 requires **zero** `Open` rows on the pinned corpus
> (`crates/rpt-import-core/tests/fidelity.rs`).

Shared, format-independent truths:

- All importers produce **positioned v2 documents** (`schemaVersion "2"`,
  D015/WP18): bands become framed sections, every mapped object keeps its
  source geometry as a `frame {x, y, width, height}` in mm (converted through
  `rpt-core::units`, integer µm arithmetic, mm at 3 decimals), page bands
  become `role: "pageHeader"`/`"pageFooter"` sections stamped on every page,
  and multi-column pages set `pageSetup.columns` (down-then-across). The v1
  registries (`bindings`, `repeats`, `conditions`, `visibilities`, `assets`)
  never exist in the producer: `data`, `repeat`, `condition`, `hideWhen`,
  `totalId` and `image.source` are inline on the node, and the writer emits no
  legacy key. Imported report-level bands carry **inert provenance roles**
  (`reportHeader`, `reportFooter`); `pageHeader`/`pageFooter` stay behavioral
  (the paginator stamps them), and group bands attached to `repeat.groups[]`
  carry no role (rpts-v2 §6).
- **Data lives with the host** (D010): SQL/connection/query execution never
  enters the `.rpts` file. Field *definitions* do, and a source that declares
  a query/command keeps it **inert** in `dataSources[]` (rpts-v2 §9) as
  documentation for the host/AI — never executed. Secret fragments
  (`Password=`, `Pwd=`) are redacted before they reach the file.
- Fonts render with the base-14 PDF set (D011): embedded font files are never
  carried.
- **Expressions lower to Rhai** (D014 / WP5): every formula that is not a plain
  single field reference becomes `node.data.expr = { lang: "rhai", source }`
  ([docs/EXPRESSIONS.md](EXPRESSIONS.md) is the alias catalog; the import
  compiles the script on the engine without evaluating). Aggregates inside
  formulas register a `totals[]` entry and call it (`total("id")`); ring-3
  constructs (UFL, JDK/Groovy class calls, custom .NET methods, `$P!{}`) are
  positively identified as `OutOfScope` rows — never silently dropped. A
  lowering that does not compile keeps the `Open` row with the source
  payload.
- **Visibility guards lower to Rhai** (D014 / WP7): conditional suppression /
  hidden / print-when constructs become per-node `hideWhen` - the guard
  script is hide-when-truthy (Crystal `Suppress` and RDL `Hidden` lower
  direct, jrxml `printWhenExpression` negated) and compiles on the engine at
  import; the object stays hidden where the guard holds and visible where it
  does not. A guard that does not lower keeps the `Open` row with the
  source payload and the node stays hidden (`hideWhen: null` - never the
  killed always-visible sink); `ConditionOperator::Other` is not an import
  destination (docs/LOSS-MAP.md §17).
- **Rich text, images and tables lower to the WP9 kinds** (D014 / WP9): text
  objects whose runs carry only literals become one rich text node
  (`node.runs[]`, closed `RunStyle` grammar, `"\n"` paragraph-break markers;
  expression runs and run attributes outside the grammar keep their `Open`
  rows); image payloads carrying bytes become self-contained
  `image.source = "data:<media>;base64,…"` URIs (identical bytes share one
  URI - the ledger never carries the base64), while placements whose bytes the
  source does not carry become image nodes without an `image` payload (the
  runtime renders the empty box, **no ledger row**); non-image payloads
  keep their `Open` row with the sha256 as the payload. Tables (the WP9
  `NodeKind::Table`) are authored by hand - no importer in the corpus carries
  a lowerable grid (docs/LOSS-MAP.md §19).

## Summary

| Format | Layout | Geometry | Page bands | Columns | Groups | Totals | Images/charts | Rich text | Subreports |
|---|---|---|---|---|---|---|---|---|---|
| Crystal `.rpt` | positioned | frame per object (twips) | role sections | - | groups[] (WP8) | `totals[]` (WP4) | pictures → `data:` image sources (WP9); charts lower in the closed shape (WP10) | `runs[]` (WP9) | inlined |
| JasperReports `.jrxml` | positioned | frame per element (px@72) | role sections | `columns` | `groups[]` (WP8) | `totals[]` (WP4) | data-URI images → `data:` image sources (WP9); charts lower in the closed shape (WP10) | markup stays Open | placeholder |
| SSRS `.rdl` | positioned | frame per item (declared unit) | role sections | - | groups[] (WP8: row keys) | `totals[]` (WP4) | embedded images → `data:` image sources (WP9); charts lower in the closed shape (WP10) | literal runs → `runs[]` (WP9) | placeholder |
| Eclipse BIRT `.rptdesign` | positioned | frame per item (declared unit) | role sections | `columns` | `groups[]` (WP8) | `totals[]` (WP4) | embedded images → `data:` image sources (WP9); charts lower in the closed shape (WP10) | HTML text stays Open | placeholder |
| FastReport `.frx` | positioned | frame per object (px@96) | role sections | `columns` | `groups[]` (WP8) | `totals[]` (WP4) | pictures → `data:` image sources (WP9); charts stay Open (WP10: no closed-shape decode) | RichObject stays Open | placeholder |
| Stimulsoft `.mrt` (XML+JSON) | positioned | frame per component (report unit) | role sections | - | groups[] (WP8) | `totals[]` (WP4) | images → `data:` image sources (WP9); charts lower in the closed shape (WP10) | StiRichText stays Open | placeholder |
| DevExpress `.repx` | positioned | frame per control (hundredths of inch) | role sections | - | groups[] (WP8) | `totals[]` (WP4) | pictures → `data:` image sources (WP9); an empty `XRChart` lowers to the explicit empty chart, the chart control tree stays Open (WP10 / CE6) | - | placeholder |

Legend: "role sections" = the band repeats on every printed page; "dropped" =
recorded in the ledger, content not rendered; "`groups[]` (WP8)" = the group
constructs lower into `repeat.groups[]` (keys + bands; expression keys,
period/hierarchical grouping, Top-N sorts and pagination flags stay in the
ledger); "`totals[]` (WP4)" = whole-formula
aggregates over one field lower into the `totals[]` registry and the runtime
evaluates them (unknown operations, non-null value counts, group resets and
detail-placed summaries stay in the ledger); "inlined" = the nested report
becomes real nodes; "placeholder" = renders as `[subreport: name]` text;
"`data:` image sources (WP9)" = the payload's bytes become a self-contained
`image.source` data URI (identical bytes share one URI; placements without
bytes, runtime swaps and non-image payloads keep their ledger rows);
"`runs[]` (WP9)" = literal run trees lower into one rich text node (expression
runs and run attributes outside the closed grammar stay in the ledger).

## Crystal Reports `.rpt`

**Supported**: `ReportHeader`/`ReportFooter` as framed sections (multi-section
areas stack), `Detail` as one `repeat` (row stride = section height), page
bands as role sections, object frames from twip bounding boxes, field/text/
heading/subreport objects with style hints, page-number specials as
`{page}`/`{pages}` template nodes (WP6), subreports inlined recursively (`{sectionId}-{nestedId}`
namespacing, merged fields/inline data sources, provenance-prefixed ledger entries), and
subreport links lowering into the nested references (the nested `{?param}`
usage reads the parent field — or the parent formula's inlined script — that
feeds the link at every lowering site, duplicate links first-wins; a link the
decode cannot wire keeps its `Open` row with the main field as payload).

**Data contract (D019 / DM4)**: the decoded database tables are the declared
sources; each carries its columns and value types and projects into an array
model (`dataSources[].model`), with `fields[].sourceId`/`modelPath` on the
bindable projection. The `.rpt` decoder exposes the table schema, not the
embedded XML/XSD payload an ADO.NET (XML) source may carry, so the model is the
decoded table shape; a report with no decoded table has no model and its
declared fields stay bindable. No nested shape is invented.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| Group header/footer bands | lower into `repeat.groups[]` (paired to the group definition by name; the band prints at the group boundaries) | `loss.group.bands` | groups (WP8: bands with no group/data band stay Open) |
| Group condition fields | plain field keys lower into the group `keyPath`; the closed `Daily`/`Weekly`/`Monthly`/`Quarterly`/`Annually` conditions lower to `period` (PR5), and a group with no detail band lowers to a group-only repeat | `loss.group.key` | groups (WP8 + PR5: the remaining `DateCondition` variants, hierarchical grouping and unmappable sorts stay Open) |
| Line / box shapes | lower to a bordered text frame (horizontal line = top border, vertical = left border, box = four sides; WP12); a square corner ellipse becomes `styleHints.cornerRadius` (PR3), an elliptical pair keeps its row with the payload | `loss.geometry.shapes` | frame (the crystal corpus fixture carries no row) |
| Layout behavior tokens | `EnableCanGrow` → `styleHints.canGrow`, `TextRotationAngle` → `textRotation` (`0\|90\|180\|270`), `HasDropShadow` → `dropShadow`, the box corner ellipse → `cornerRadius` (PR3); an out-of-set angle keeps its row with the payload | `loss.style.map` | style (WP6 + PR3, closed) |
| Picture objects | `loss.kind.image` | kind (WP9: the OLE payload joins `data:` image sources hash-keyed; empty payloads and runtime graphic-location formulas are data-less placements with no row — the static bytes are ignored and the runtime keeps the empty box + warning; crops keep their rows) |
| Charts | the closed bar/line/pie shape lowers to a `chart` leaf (one plain category field, one plain value field, the summary definition attributed like a cross-tab measure; `Doughnut` → pie); an object with no category or value reference lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, D018 / CE6) | `loss.kind.chart` | kind (WP10: other graph shapes, formula/multi-field axes and ambiguous measures stay Open) |
| Cross-tabs / OLAP grids | the closed 1×1×1 discrete shape lowers to a `crosstab` leaf (grand-total levels → totals flags with the suppress flags honored; `showGrid` + empty-row/column suppression close into the def; the un-executed grid options keep ONE consolidated row naming every option) | `loss.kind.crosstab` | kind (WP10: multi-level/period/formula dimensions, ambiguous measures, `Count` and OLAP grids stay Open) |
| Map / Flash / blob field objects | `loss.meta.exotic-kind` | open |
| Any other area kind | `loss.band.unmapped` | frame (band roles) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| Conditional suppression formulas | lower to the `hideWhen` guard (truthy → hidden); a guard that does not lower stays `Open` and the object stays hidden | `loss.cond.suppress` | rhai (WP7, closed) |
| Summary fields | whole-formula aggregates lower into `totals[]` (kind list only); detail-placed summaries and unlisted operations stay Open | `loss.total.summary` | total (WP4) |
| Special fields in the body (Print Date, Report Title, …) | lower to cursor-alias scripts (`print_date()`, `report_title()`, …) — WP5 closed the row | `loss.formula.print-state` | rhai (WP5, closed) |
| Rich text | literal run trees, the full run grammar (strikethrough, character spacing) and embedded field/formula references lower to one rich text node (`runs[]`, `"\n"` paragraph breaks); paragraph line spacing and indents ride `runs[].paragraph` | `loss.kind.rich-text` | kind (WP9 + PR2, closed) |
| Fields not in the report's definitions | declared from usage with their source/model projection (CE2) | `loss.param.inference` | param (CE2, closed) |
| Field types outside the catalog (Blob, …) | typed as string | `loss.format.field-types` | format (WP6) |

**Expressions (WP5)**: formula fields (`{@Name}`) lower to whole Rhai (Crystal
and Basic syntax — statements, `NumberVar`/`StringVar`, `Global`/`Shared`
variables on the cursor maps, `While`/`For`/`Select Case`, aggregates as
`total("id")` calls); print-state tokens (`{PageNumber}`, `{PrintDate}`, …)
lower to cursor aliases; the first-ref approximation is gone (the whole formula
lowers). UFL calls are `OutOfScope nativeLibrary`.

**Record selection (WP11)**: `DataDefinition.record_selection` lowers (Crystal
dialect) into the detail repeat's `filter` — truthy keeps the row; a formula
that does not lower keeps the `loss.filter.expression` Open row with the
payload and the repeat renders the full collection.

**Out of scope**: SQL execution, connections and joins stay with the host
(`loss.data.connections`, `hostData`); the declared command text rides inert in
`dataSources[]`. Connection credentials never reach the
`.rpts` or the ledger — the model drops the password and the pipeline never
serializes the connection bag (the password fixture pins `Password=`/`Pwd=`
absence).

**Decode diagnostics**: decoder-stage notes are `decode.stage` warnings; a
field object with an empty data source is a `decode.construct-incomplete`
error; an empty report body is an `import.empty-body` error; a produced IR
that fails validation is an `import.validation` error (nothing is written).
See [IMPORTS.md](IMPORTS.md) §Decode diagnostics.

## JasperReports JRXML

**Supported**: bands as framed sections in declaration order (`<band height>` =
section height, `<reportElement>` = object frame, px@72 → mm), page bands as
role sections, `<detail>` as one `repeat` (stride = band height; static when it
holds no field references), `<frame>` as a nested framed section, `columnCount`
→ `pageSetup.columns`, `$F{}`/`$P{}`/`$V{PAGE_NUMBER}` expressions, named
`<style>` chains into `styleHints`, dataset/parameter catalogs from root or
`<mainDataset>`, and report-level `<subDataset>` declarations (each becomes a
declared source with its fields and model).

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| `<image>` | `loss.kind.image` | kind (WP9: `data:image/…;base64` expressions decode into `data:` image sources; classpath/URL expressions are placements without data) |
| `<line>`/`<rectangle>`/`<ellipse>` | `loss.geometry.shapes` | frame (bordered shapes) |
| `<chart>`/`<componentElement>` | the closed `<barChart>`/`<lineChart>`/`<pieChart>` shape lowers to a `chart` leaf (one plain `$F{X}` category and one plain aggregate value per series); an element with no dataset or content lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, D018 / CE6) | `loss.kind.chart` | kind (WP10: dynamic series keys, compounds and other chart kinds stay Open) |
| `<crosstab>` | `loss.kind.crosstab` | kind (WP10: the Jasper pivot tree is outside the closed 1×1×1 shape) |
| `<subreport>` (external `.jasper`) | `loss.kind.subreport` | kind (WP10) |
| `<subDataset>` declarations | report-level sub-datasets declare their own `dataSources[]` source with fields, inert query and model (D019 / DM4); the main detail repeat keeps binding the main dataset, and a fieldless sub-dataset keeps its source without an invented model. Component `<dataset>` declarations stay dropped | `loss.kind.table-cell` | kind (WP9; the report-level form is a capability, not a ledger row) |
| Group headers/footers and group keys | `<group>` lowers (declaration order = nesting): `$F{X}` keys lower, bands lower into `repeat.groups[]`; `isStartNewPage`/`isResetPageNumber`/`minHeightToStartNewPage` stay Open | `loss.group.key` / `loss.group.options` | groups (WP8) |
| `isTitleNewPage` / `isSummaryNewPage` / `<break>` | `loss.geometry.page-breaks` | frame (runtime cursor) |
| `noData` / `background` bands | `loss.band.nodata-background` | frame |
| `lastPageFooter` when a `pageFooter` exists | `loss.band.last-page` | frame (last-page footer) |
| Style template imports, legacy `reportFont` | `loss.style.templates` | style (WP6) |
| Conditional styles | `loss.style.conditional` | style (WP6) |
| `filterExpression` | lowers (Java dialect) into the detail repeat's `filter` — truthy keeps the row; a formula that does not lower keeps the Open row with the payload and the repeat renders the full collection | `loss.filter.expression` | rhai (WP11, closed on the corpus) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| Compound expressions | lower to `data.expr` scripts (Java dialect); failures keep the Open row — WP5 closed the drop/approximate rows | `loss.formula.compound` | rhai (WP5, closed) |
| Variables (`$V{}`) | aggregate calculations (Sum/Average/Lowest/Highest/DistinctCount, report/page reset) lower into `totals[]`; `calculation`-less aliases inline their expression and lower; the rest drops | `loss.formula.variables` / `loss.total.summary` | rhai (WP5) / total (WP4) |
| Built-in counters (`REPORT_COUNT`, `PAGE_COUNT`) | row counts: lower into `totals[]` (report/page scope) | - | total (WP4) |
| Built-in counters (`COLUMN_NUMBER`, `COLUMN_COUNT`, …) | no cursor alias yet — Open rows | `loss.formula.print-state` | rhai (WP5: aliases for the ones with a cursor) |
| Number/date `pattern` / `patternExpression` | dropped | `loss.format.patterns` | format (WP6) |
| Markup text (rich text) | treated as plain text | `loss.kind.rich-text` | kind (WP9) |
| `printWhenExpression` | lowers to the `hideWhen` guard, negated (`!(…)`, show-when → hide-when); a guard that does not lower stays `Open` and the object stays hidden | `loss.cond.suppress` | rhai (WP7, closed) |
| Page-number tokens outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Unknown Java classes for fields/parameters | typed as string | `loss.format.field-types` / `loss.param.types` | format (WP6) |
| Parameter defaults | dropped | `loss.param.defaults` | param (WP6) |
| Fields/parameters added from usage | declared as real catalog entries (CE2): fields carry their source/model path, parameters their prompt | `loss.param.inference` | param (CE2, closed) |
| `columnSpacing` (with `columnCount > 1`) | dropped; the paginator fills equal columns (reported when present) | `loss.geometry.multi-column` | frame (WP3: `columnCount` → `pageSetup.columns`) |
| Dangling/cyclic style references | deduped / typed error | `style.*` error codes | — |

**Out of scope**: `queryString` execution and `$P!{}` string-injection
parameters stay with the host (`hostData`); the query text rides inert in
`dataSources[]`. PDF font attributes (`pdfFontName`/`pdfEncoding`/
`isPdfEmbedded`) stay out of core (`fontLicense`); `<import>` declarations and
`<scriptlet>`s (`foreignRuntime`). Jasper built-in parameters
(`REPORT_CONNECTION`, …) are first-class `fields[]` declarations with
`prompt`/`default`/`multi` (`loss.param.builtin`, CE2 closed); the host
supplies their values at fill time. Java/Groovy class calls beyond the aliases
lower to `OutOfScope foreignRuntime` (WP5 acceptance).

## SSRS RDL

**Supported**: `Page` → `pageSetup` (unit-converted, preset only within 0.5 mm),
page header/footer as role sections, body items with absolute `Left`/`Top`/
`Width`/`Height` frames (the absolute `Top` becomes the paginator stack shift),
`Tablix` as one `repeat` with cell boxes from column widths / row heights,
static rows hoisted, textboxes with `=Fields!`/`=Parameters!`/`=Globals!`
mapping, `DataSets` field catalog, 2008 and 2010/2016 shapes.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| Chart | the closed shape lowers to a `chart` leaf (`<Type>`/`<ChartType>` bar/column/line/pie/doughnut, one plain category group field, one aggregate series value per `<ChartSeries>`); an element with no type, category or series lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, D018 / CE6) | `loss.kind.chart` | kind (WP10: stacked/3-D variants and multi-series pies stay Open) |
| GaugePanel / Map | `loss.kind.chart` | kind (WP10) |
| Image / EmbeddedImages | `loss.kind.image` | kind (WP9: `EmbeddedImages` payloads join `data:` image sources; `Image` items resolve through the registry - `External`/`Database` sources are placements without data) |
| Line | `loss.geometry.shapes` | frame (bordered shapes) |
| CustomReportItem | `loss.meta.exotic-kind` | open |
| External subreports (`.rdl` references) | `loss.kind.subreport` | kind (WP10) |
| Tablix corner cells, non-textbox cell content | `loss.kind.table-cell` | kind (WP9) |
| Tablix row-hierarchy groups | plain `=Fields!X.Value` keys lower (one level per expression, member nesting order; member `SortExpressions` → `sortDir`) | `loss.group.key` | groups (WP8: expression keys, column-hierarchy groups stay Open) |
| Extra `ReportSection`s | `loss.geometry.extra-pages` | frame (single body) |
| Report variables | usages inline the variable's value expression and lower (WP5 closed the drop row) | `loss.formula.variables` | rhai (WP5, closed) |
| Other `Globals!` (ExecutionTime, …) | `ExecutionTime` lowers to `now()`; the rest keeps an Open row | `loss.formula.print-state` | rhai (WP5) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| Zero- or multi-field expressions | lower to `data.expr` scripts (VB dialect); failures keep the Open rows — WP5 closed the drop rows | `loss.formula.compound` / `loss.formula.fieldless` | rhai (WP5, closed) |
| Single-field aggregates (`Sum(Fields!X)`) | lower into `totals[]`; explicit scope args / compound args stay Open | `loss.total.summary` / `loss.formula.compound` | total (WP4) |
| Conditional visibility (`Hidden` with an expression) | lowers to the `hideWhen` guard direct (the formula is the hide condition); a guard that does not lower stays `Open` and the object stays hidden; `Hidden=true` literal still drops the item | `loss.cond.suppress` | rhai (WP7, closed) |
| Rich text paragraphs | literal `TextRun`s lower to `runs[]` on one text node (closed run-style subset, paragraph breaks as `"\n"` markers); expression runs flatten | `loss.kind.rich-text` | kind (WP9: expression runs stay Open) |
| Style `Format` strings | dropped | `loss.format.patterns` | format (WP6) |
| Page numbers outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Duplicate field names across datasets | namespaced per dataset (CE2): alias-qualified paths with `sourceId`/`modelPath`, both declarations kept | `loss.format.dup-fields` | format (CE2, closed) |
| Fields/parameters added from usage | declared as real catalog entries (CE2): fields carry their source/model path, parameters their prompt | `loss.param.inference` | param (CE2, closed) |
| Field types without/with unknown `TypeName` | typed as string | `loss.format.field-types` | format (WP6) |

**Expressions (WP5)**: `=…` textboxes lower to whole Rhai (`Fields!`/`Parameters!`/
`Variables!`/`Globals!` map onto the cursor; report variables inline their value
expressions at usages — the `loss.formula.variables` row closed); custom code
members (`Code.X`) lower to `OutOfScope foreignRuntime`.

**Out of scope**: data source connections and dataset query execution
(`hostData`; the declared command text rides inert in `dataSources[]`); embedded
custom `Code`, `CodeModules`, `Classes`
(`foreignRuntime`). `Globals!ReportName` maps to the `reportName` convention.

## Eclipse BIRT

**Supported**: `simple-master-page` → `pageSetup` (letter/legal/a4/custom),
page bands as role sections, body items with `x`/`y`/`width`/`height` property
frames (absolute `y` = stack shift), `table`/`list` as repeats with cell boxes
from column widths / row heights, `grid`/`free-form` as sections, `data`/`text-data`
bindings through `columnBindings`, `scalar-parameter`s, named styles with inline
overrides, `auto-text` page kinds → `{page}`/`{pages}` templates (WP6).

**Data contract (D019 / DM4)**: each `data-sets` entry declares a source whose
model is an array of rows carrying the `resultSet` columns with their declared
`dataType`; the optional column `alias` is the row property the report binds,
so it names the model segment. The inert `queryText` rides on the source.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| `image` | `loss.kind.image` | kind (WP9: `imageName` resolves `embedded-images` into `data:` image sources; URL/dynamic sources are placements without data) |
| `extended-item` (charts, …) | `extensionName="Chart"` lowers when the embedded model parses to the closed shape (`ChartWithAxes` bar/line, `ChartWithoutAxes` pie: one plain `row["X"]` category and one aggregate value series); an item with no model lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, D018 / CE6) | `loss.kind.chart` | kind (WP10: another chart kind or a multi-series pie stays Open) |
| Table groups | `row["X"]` keys lower with `sort-direction` and the group `<header>`/`<footer>` rows (WP8); expression keys and keyless groups stay Open | `loss.group.key` | groups (WP8) |
| Extra master pages | `loss.geometry.extra-pages` | frame (single page setup) |
| Report theme | `loss.style.templates` | style (WP6) |
| `highlightRules` (conditional styling) | `loss.style.conditional` | style (WP6) |
| Cascading / non-scalar parameters | `loss.param.cascading` | param (WP6) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| `Total.*` aggregates | sum/avg/min/max/countDistinct/runningSum lower into `totals[]`; the rest stays Open | `loss.total.summary` / `loss.formula.compound` | total (WP4) |
| Other single-field compounds | lower to `data.expr` scripts (JS dialect); failures keep the Open row — WP5 closed the approximate row | `loss.formula.compound` | rhai (WP5, closed) |
| HTML `text` blocks | tag-stripped to plain text | `loss.kind.rich-text` | kind (WP9: stays Open - HTML rich text is outside the corpus and the run shape) |
| `format` strings | dropped | `loss.format.patterns` | format (WP6) |
| Page numbers outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Unknown parameter/field data types | typed as string | `loss.param.types` / `loss.format.field-types` | param/format (WP6) |
| Parameter defaults | dropped | `loss.param.defaults` | param (WP6) |
| Undeclared columns/parameters | declared as real catalog entries (CE2): fields carry their source/model path, parameters their prompt | `loss.param.inference` | param (CE2, closed) |
| Duplicate column names across data sets | namespaced per data set (CE2): alias-qualified paths with `sourceId`/`modelPath`, both declarations kept | `loss.format.dup-fields` | format (CE2, closed) |
| Missing `styleName` references | typed error (or a `style.external` warning with a theme) | `style.reference-unknown` | — |

**Expressions (WP5)**: JavaScript expressions lower to whole Rhai
(`row["X"]`/`dataSetRow["X"]`/`params["X"]` map onto the cursor; ternaries,
`new Date()` as `now()`, string member calls); JavaScript exiting to
`Packages.*` / Java lowers to `OutOfScope foreignRuntime`.

**Out of scope**: data source connections/execution, data set query execution
(the declared text rides inert in `dataSources[]`) and cubes (`hostData`).

## FastReport FRX (experimental)

**Supported**: first `ReportPage` → `pageSetup`, bands as framed sections
(Height, px@96), page bands as role sections, `DataBand` as one `repeat` over
its `DataSource` (stride = band height, fields alias-prefixed
`{alias}.{column}`), object frames from `Left/Top/Width/Height`,
`TableDataSource`/`BusinessObjectDataSource` catalogs, `Parameter` → `?P`,
text tokens with de-qualification, `Columns` → `pageSetup.columns`.

**Data contract (D019 / DM4)**: each `TableDataSource`/`BusinessObjectDataSource`
declares a source whose model carries the `Column` entries with their .NET
`DataType`; a column `Alias` names the model segment. The inert query text
rides on the source.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| PictureObject | `loss.kind.image` | kind (WP9: an `Image=` payload sniffs as an image and joins `data:` image sources; pictures without bytes are placements without data) |
| ShapeObject / LineObject | `loss.geometry.shapes` | frame (bordered shapes) |
| CheckBoxObject | `loss.kind.checkbox` | kind (WP10: `NodeKind::Checkbox` — a plain `[Source.Column]` token keeps the fieldPath binding, a single formula token binds the lowered script, a `Checked` literal lowers to a constant script; a static/mixed value keeps the `Open` row with the source as payload and renders unchecked) |
| BarcodeObject | `loss.kind.barcode` | kind (WP10: `NodeKind::Barcode` — the `Barcode`/`BarcodeType`/`Symbology` attribute must be one of the closed set `code128 \| code39 \| ean13 \| qr` (case-insensitive common spellings); a plain `[Source.Column]` token keeps the fieldPath binding, a single formula token binds the lowered script, a literal lowers to the constant script; an out-of-set symbology (postal included) keeps the `Open` row with the source name as payload and an unbound placement; no value source = unbound placement, no row) |
| ZipCodeObject | `loss.kind.barcode` | kind (WP10: postal symbologies are outside the closed set - the row keeps the `Open` entry and the placement renders empty) |
| TableObject / MatrixObject | `loss.kind.table` / `loss.kind.crosstab` | kind (WP9/10) |
| RichObject | `loss.kind.rich-text` | kind (WP9: stays Open - the FRX rich-object model is outside the corpus and the run shape) |
| SubreportObject | `loss.kind.subreport` | kind (WP10) |
| Group bands (grouping) | `GroupHeaderBand` Condition `[Source.Column]` lowers; the band content lowers into the group with the paired data band's loop alias (`{alias}.{column}`, WP23; shells pair to the nearest data band); keyless/expression conditions stay Open | `loss.group.key` / `loss.group.bands` | groups (WP8) / row-path (WP23) |
| OverlayBand | `loss.geometry.overlay` | frame (per-page overlay) |
| Extra report pages | `loss.geometry.extra-pages` | frame (single page setup) |
| `ColumnWidth` (with `Columns > 1`) | dropped; the paginator fills equal columns (reported when present) | `loss.geometry.multi-column` | frame (WP3: `Columns` → `pageSetup.columns`) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| `Total` definitions | Sum/Min/Max/Average usages lower into `totals[]`; fieldless totals drop | `loss.total.definitions` / `loss.total.summary` / `loss.total.fieldless` | total (WP4) |
| Mixed text objects (literal + token) | lower to display-template scripts — literals concatenate with the rendered tokens, nothing is lost (WP5 closed the lost-literal row) | `loss.formula.compound` | rhai (WP5, closed) |
| Several tokens per object | lower to one script (display template) | `loss.formula.compound` | rhai (WP5, closed) |
| Undeclared/multi-hop `Source.Column` refs | full relation paths stay (CE2): the field binds row-relative and the model nests the relation object | `loss.data.relations` / `loss.param.inference` | data/param (CE2, closed) |
| `Format` strings | dropped | `loss.format.patterns` | format (WP6) |
| Page-number tokens outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Unknown `DataType`s | typed as string | `loss.format.field-types` / `loss.param.types` | format (WP6) |
| Dangling `Style`/`EvenStyle` references | typed error | `style.reference-unknown` | — |

**Expressions (WP5)**: `[token]` formulas lower to whole Rhai (`.NET` dialect —
BCL `Math` is ring 2; `[Now()]` and the print-state aliases lower to the
cursor); compound single tokens lower to scripts instead of approximating to
their field. Custom .NET methods lower to `OutOfScope foreignRuntime`.

## Stimulsoft MRT (experimental; XML and JSON serializations)

**Supported**: `<ReportUnit>` scale (HundredthsOfInch default; Centimeters/
Inches/Millimeters) for page setup and every `ClientRectangle`, bands as framed
sections, page bands as role sections, `DataBand` as one `repeat` over
`DataSourceName` (stride = band height), `Panel` as a section, loose page-level
components in one body section, text tokens with de-qualification, JSON form
converted to the XML model first (decode note).

**Data contract (D019 / DM4)**: each `Dictionary/DataSources` entry declares a
source whose model carries the `Columns` entries with their .NET types (both the
`<value>Name,Type</value>` and `<Column Name= Type=>` serializations); a column
`Alias` names the model segment. Undeclared columns join the source from usage.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| Image / Shape / CheckBox / BarCode / ZipCode | `loss.kind.image` / `loss.geometry.shapes` / `loss.kind.checkbox` / `loss.kind.barcode` | kind (WP9: Image components lower - an `Image`/`image` payload property joins `data:` image sources. WP10: CheckBox lowers — a plain `{Source.Column}` token keeps the fieldPath binding, a single formula token binds the lowered script, a `Checked` literal lowers to a constant script; static/mixed values keep the `Open` row and render unchecked. WP10: BarCode lowers — the `BarCodeType` property must be one of the closed set `code128 \| code39 \| ean13 \| qr`; a plain token keeps the fieldPath binding, a single formula token binds the lowered script, a literal lowers to the constant script; an out-of-set symbology (postal `ZipCode` included) keeps the `Open` row with the source name as payload and an unbound placement; no value source = unbound placement, no row. The rest stays WP10) |
| Chart | the closed shape lowers to a `chart` leaf (one plain `ArgumentDataColumn` category, one `ValueDataColumn` per plain `ClusteredColumnSeries`/`LineSeries`/`PieSeries`, the series `Summary` aggregate - sum when absent); a component with no `<Series>` lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, D018 / CE6) | `loss.kind.chart` | kind (WP10: stacked/spline variants and multi-series pies stay Open) |
| CrossTab / Table / Gauge / Map / RichText / Sparkline | `loss.kind.crosstab` / `loss.kind.table` / `loss.meta.exotic-kind` / `loss.kind.rich-text` | kind (RichText stays Open; the rest WP10) |
| SubReport | `loss.kind.subreport` | kind (WP10) |
| Group bands (grouping + Condition) | `{Source.Column}` conditions lower; the band content lowers into the group with the paired data band's loop alias (`{alias}.{column}`, WP23; shells pair to the nearest data band); keyless/expression conditions stay Open | `loss.group.key` / `loss.group.bands` | groups (WP8) / row-path (WP23) |
| Data band `Sort` | unmapped data-band sorting stays Open | `loss.group.sort` | groups (WP8: `sortDir` maps on groups; a data-band Sort without a group key stays Open) |
| Data band `Filter` | the `Expression` lowers (.NET dialect, `[token]` refs) into the band's repeat `filter` — truthy keeps the row; a filter without a value source keeps the Open row | `loss.filter.expression` | rhai (WP11, closed on the corpus) |
| OverlayBand | `loss.geometry.overlay` | frame (per-page overlay) |
| Extra pages | `loss.geometry.extra-pages` | frame (single page setup) |
| Named report styles (`ComponentStyle`) | `loss.style.templates` | style (WP6) |
| Embedded resources | `loss.data.resources` | kind (WP9: image resources join `data:` image sources; non-image resources stay Open) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| `{Sum(...)}`-style aggregates | sum/avg/min/max lower into `totals[]`; the rest stays Open | `loss.total.summary` | total (WP4) |
| Variables | usages resolve exactly (plain single field value → that field, anything else → lowered script); unused definitions keep per-definition Open rows | `loss.formula.variables` | rhai (WP5, closed) |
| Multi-field / fieldless expressions | lower to `data.expr` scripts; failures keep the Open rows | `loss.formula.compound` / `loss.formula.fieldless` | rhai (WP5, closed) |
| `Conditions` (conditional styling) | ignored | `loss.style.conditional` | style (WP6) |
| Per-token `Expressions` | ignored, `Text` tokens used | `loss.formula.print-state` | rhai (WP5) |
| Page-number tokens outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Unknown types / duplicate columns | string / namespaced per source (CE2) | `loss.format.field-types` / `loss.format.dup-fields` | format (CE2 closed the duplicate row) |
| Undeclared sources/fields | declared from usage with their source/model path (CE2) | `loss.param.inference` / `loss.data.relations` | param/data (CE2, closed) |

**Expressions (WP5)**: `{token}` formulas lower to whole Rhai (`.NET` dialect;
print-state tokens with a cursor lower to aliases — `{ReportTitle}` →
`report_title()`, `{Today}` → `today()`; group-line and list-pagination tokens
keep Open rows). Custom .NET methods lower to `OutOfScope
foreignRuntime`.

**Out of scope**: database connections and data source execution (`hostData`;
declared query text rides inert in `dataSources[]`).

## DevExpress REPX (experimental)

**Supported**: `Bands` as framed sections (`HeightF`, hundredths of an inch),
page/margin bands as role sections, `DetailBand` as one `repeat` over its
`DataMember` (stride = band height, fields alias-prefixed), controls with
`LocationF`/`SizeF` frames, `XRLabel`/`XRTableCell` text or
`ExpressionBindings`/`DataBindings`, `XRTable`/`XRTableRow`/`XRPanel`
recursion, `StyleSheet` into `styleHints`.

**Data contract (D019 / DM4)**: the layout declares no column types; the source
model is built from the `DataMember` and expression paths the report uses — a
row array whose item carries dotted relation paths as nested objects and the
leaves as `string` (the type the source does not declare). No type is invented.

**Not supported (dropped)**:

| Construct | catalogId | Closed by |
|---|---|---|
| XRPictureBox | `loss.kind.image` | kind (WP9: an `Image` payload sniffs as an image and joins `data:` image sources; pictures without bytes are placements without data) |
| XRChart | `loss.kind.chart` | kind (WP10: the DevExpress chart control serialization is a nested control tree outside the closed one-category/one-value shape; an empty `XRChart` lowers to the explicit empty chart, D018 / CE6) |
| XRCheckBox | `loss.kind.checkbox` | kind (WP10: `NodeKind::Checkbox` — the `CheckState` binding (`ExpressionBindings`/`DataBindings`) keeps a fieldPath/lowered-script binding, a static `Checked`/`Unchecked` state lowers to a constant script; a static text value keeps the `Open` row with the source as payload and renders unchecked) |
| XRLine / XRShape | `loss.geometry.shapes` | frame (bordered shapes) |
| XRCrossTab / XRPivotGrid / XRSparkline / XRGauge | `loss.kind.crosstab` / `loss.meta.exotic-kind` | kind (WP10) / open |
| XRSubreport | `loss.kind.subreport` | kind (WP10) |
| Group bands (grouping + `GroupFields`) | field names lower one level per key (the band anchors on the outermost); the band content binds the paired detail band's loop alias (`{alias}.{column}`, WP23); `SortOrder` → `sortDir`; `GroupUnion` WithFirstDetail/OnEveryPage map, other unions stay Open | `loss.group.key` / `loss.group.options` | groups (WP8) / row-path (WP23) |
| `XRPageInfo` DateTime / Time kinds | `loss.formula.print-state` | rhai (WP5) |

**Not supported (approximated)**:

| Construct | Behavior | catalogId | Closed by |
|---|---|---|---|
| Multi-field expressions (`[A] + [B]`) | lower to `data.expr` scripts (criteria/.NET dialect); failures keep the Open rows — WP5 closed the drop rows | `loss.formula.compound` / `loss.formula.fieldless` | rhai (WP5, closed) |
| Dotted refs (`[Person.Office]`) | full relation path stays (CE2): `employees.Person.Office` binds row-relative and the model nests `Person` → `Office` | `loss.data.relations` / `loss.param.inference` | data/param (CE2, closed) |
| `TextFormatString` | dropped | `loss.format.patterns` | format (WP6) |
| Page numbers outside page bands | dropped | `loss.format.page-numbers` | template (WP6) |
| Dangling style references | typed error | `style.reference-unknown` | — |
| `StylePriority`, padding | ignored | - (final mapping) | - |

**Expressions (WP5)**: `[token]` criteria lower to whole Rhai (`Like` to the
pattern alias, BCL `Math` ring 2, `[Sum([Field])]` to `totals[]` + call); mixed
controls lower to display-template scripts. Criteria naming a custom type
lowers to `OutOfScope foreignRuntime`.

**Out of scope**: report data source execution (`hostData`; the declared source
name rides inert in `dataSources[]`).