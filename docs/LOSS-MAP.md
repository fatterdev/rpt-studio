# LOSS-MAP — closed construct catalog (D014, WP0)

> **Status:** WP0 deliverable of `EXECUTIVE-PLAN.md` v2 / D014 (internal).
> The lossy contract is withdrawn. This table maps every import-side
> construct to the capability that closes it, the sink it falsely looks closed by
> today, or one of the four closed `OutOfScope` reasons.
>
> **D018 (2026-11-18) — coverage or error.** This catalog is the closed
> acceptance surface: every row ends `Closed` (the construct is in the IR and
> executed by designer, exporters and runtime) or `OutOfScope` for one of the
> four external boundaries. `Open` is a defect with an id, not a state: a
> construct that cannot be lowered becomes a structured error, never a
> placeholder. The ledger remains the import audit; CE6 closed every row, so
> the gate (`crates/rpt-import-core/tests/fidelity.rs`) requires **zero**
> `Open` occurrences on the pinned corpus (no baseline). Decode decisions are typed
> `ImportDiagnostic` warnings or `ImportError`s (§23), never coverage cells;
> the seven decode rows stay in the catalog and are closed as capability rows.

## 1. Contract

- **Numerator**: rows with zero `Open` occurrences on the pinned corpus.
- **Denominator**: every row except `OutOfScope`.
- A function is covered only if the behaviour lives in the IR **and** designer,
  exporters and runtime (HTML, and PDF for visual kinds) execute it. Carrying the
  source text in the file is not coverage.
- `OutOfScope` reasons (closed list): `hostData` (SQL/connection/`$P!{}`, D010),
  `fontLicense` (base-14 only, D011), `foreignRuntime` (JVM/CLR/`Packages.*`),
  `nativeLibrary` (UFL/DLL). No other reason exists.
- One row per `note_*` call-site minimum; a multi-construct call-site is split
  into one row per construct (same `file:line`) so the per-`catalogId` metric is
  precise. `catalogId` is repeatable across importers (same construct family).
- Corpus (WP0): the fixtures of `crates/rpt-import-core/tests/` plus `samples/`.
  No `char_*` tests exist yet; when they are introduced they are referenced here
  by their temporary name.
- Every `file:line` below is the line of the `.note_*` call token in
  `crates/rpt-import-core/src/<importer>.rs`, verified by grep on 2026-11-01.
- **WP3 status (geometry family closed)**: all seven importers produce
  positioned documents (WP18: `schemaVersion "2"`, direct v2 producers). The
  call-sites for
  `loss.geometry.positions`, `loss.band.page-joined`, `loss.band.page-mixed`
  and the `columnCount` note are gone — bands are framed sections, page bands
  are `role` sections, `columnCount`/`Columns` set `pageSetup.columns`. The
  rows below are kept as the closure record; the catalogIds emit zero `Open`
  occurrences on the pinned corpus (see `tests/fidelity.rs`).

### §7 checklist answers for WP0 (docs-only change, render untouched)

1. **False green risk**: a row marked closed while only a string in `Lossiness`
   carries the payload; a family invented without a `file:line`.
2. **Golden that fails on approximation**: every `note_*` call-site must appear as
   exactly one (or more, when split) row; line numbers re-verified by grep.
3. **§4 sink reused**: none — this WP adds no types; the sinks are *named* so the
   code WPs cannot reuse them silently.
4. **Forbidden status**: none may be invented (`CarriedWithPayload`, `AcceptedWall`,
   `Covered`, `ResolvedByIr-tolerant` do not exist).
5. **Schema**: unchanged (`"0"`); no producer/consumer versioning in this WP.

## 2. Legend

### Categories

`formula`, `geometry`, `style`, `formatting`, `group`, `image`, `chart`,
`barcode`, `data-source`, `parameter`, `subreport`, `rich-text`, `conditional`,
`band`, `page-number`, `meta`, `decode`, plus three additions for kind precision:
`table`, `checkbox`, `crosstab`.

### Sinks (§4 of the plan — what would fake a green today)

| sink id | meaning |
|---|---|
| `str-lists` | the construct only survives as a string in `Lossiness.{dropped,approximated,decode}` |
| `styleHints-map` | the construct is written as a free-form `styleHints` key that no consumer reads |
| `other-operator` | the construct lands in `ConditionOperator::Other`, consumers draw children once |
| `page-snap` | page geometry is snapped to a preset, losing the real size |
| `first-field` | only the first field ref binds; the formula is gone |
| `bool-page-numbers` | N-of-M page numbering collapses into `showPageNumbers: bool` |
| `f64` | numeric field values carried as binary64 |
| `payload-in-file` | the construct text is stored but nothing executes it |
| `OutOfScope-misuse` | a ring-1/ring-2 function wrongly marked `OutOfScope` |

### Closures (who closes the row, and in which WP)

| closure | WP | meaning |
|---|---|---|
| `frame` | WP3 | §3.1 positioned layout: `frame {x,y,w,h}`, signed mm, paginator owns `pageHeader`/`pageFooter`, `columns`, breaks, shapes as bordered frames |
| `total` | WP4 | §3.3 `totals[]`: the aggregate becomes a record the runtime accumulates |
| `rhai` | WP5 | §3.2: the expression lowers to Rhai (ring 1 stdlib or ring 2 alias); includes WP7 visibility and WP11 filters, which lower to the same engine |
| `style` | WP6 | §3.5 Stile struct; attributes outside the struct stay `Open` |
| `format` | WP6 | §3.5 Formato (`field.format`) + field/parameter typing |
| `template` | WP6 | §3.5 Pagina: `{page}`/`{pages}` templates replace the bool |
| `param` | WP6 | §3.5 Parametri: `prompt`/`default`/`multi` |
| `group` | WP8 | §3.4 `repeat.groups[]` |
| `kind` | WP9/WP10 | §3.5 visual kinds (rich text, image, table, checkbox, barcode, crosstab, chart, subreport) |
| `flow` | — | the current flow mapping **is** the final behaviour (content is in the IR and rendered everywhere); WP2 removes the note, no `Open` record |
| `data` | CE2 | §9 D019: the source's declared model (`dataSources[].model`) plus the `fields[].sourceId`/`modelPath` projection — repeats bind declared sources, relation paths nest in the model and stay dotted in the field path |
| `import` | CE4 | D018: the decode decision is a typed channel — a documented default is a `decode.*` warning on `ImportedProject::diagnostics`, a malformed source or unsupported construct is a typed `import.*`/`decode.*` error that aborts the import (nothing is written), nested subreport entries adopt with provenance. `decode` is not a closure: a row using it fails the exact gate |
| `OutOfScope` | — | one of the four closed reasons, cited inline |
| `open` | — | no planned capability yet; under D018 the row is a defect that stays visible in the ledger and the metric until a WP claims it |

## 3. Construct families

| catalogId | category | closure |
|---|---|---|
| `loss.decode.stage` | decode | import (D018 / CE4: typed `decode.stage` warning on `ImportedProject::diagnostics`; the MRT JSON stage is implemented) |
| `loss.decode.validation` | decode | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| `loss.decode.fallback` | decode | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| `loss.decode.no-body` | decode | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| `loss.decode.provenance` | decode | import (D018 / CE4: nested entries keep `catalogId`/`status` under the prefixed `sourceRef`) |
| `loss.meta.empty-body` | meta | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| `loss.meta.designer-panel` | meta | WP1 (losses live in the `.rpts`; the designer reads them) |
| `loss.meta.exotic-kind` | meta | kind (D018 / CE3: gauge, sparkline, map and pivot grid are first-class IR kinds executed by designer, exporters and runtime; blob fields lower to data-bound image nodes. The remaining members carry a proven external boundary: Crystal map layers and OLAP cubes are `hostData`, Crystal flash and RDL `CustomReportItem` are `foreignRuntime`. No `Open` state survives) |
| `loss.geometry.positions` | geometry | frame (WP3) |
| `loss.geometry.page-snap` | geometry | frame (WP3: preset only within 0.5 mm, else exact mm) |
| `loss.geometry.multi-column` | geometry | frame (WP3: paginator interprets `pageSetup.columns`) |
| `loss.geometry.shapes` | geometry | frame (WP3: line/rect/ellipse as bordered frames; WP12 lowers the crystal line/box corpus fixture; PR3 lowers the rounded box — a square corner ellipse becomes `styleHints.cornerRadius`, an elliptical pair keeps its `Open` row with the payload; the other importers' shape constructs stay `Open` until mapped) |
| `loss.geometry.page-breaks` | band | frame (WP3) |
| `loss.geometry.extra-pages` | band | frame (WP3 single page setup; surplus pages stay `Open` with payload until then) |
| `loss.geometry.overlay` | band | frame (WP3 per-page overlay) |
| `loss.band.page-mixed` | band | frame (WP3 page bands) |
| `loss.band.page-joined` | band | frame (WP3 page bands keep per-object frames) |
| `loss.band.page-drawings` | band | frame (WP3 page bands) |
| `loss.band.static` | band | flow |
| `loss.band.detail-static` | band | flow |
| `loss.band.nodata-background` | band | frame (WP3 empty-data branch / page background) |
| `loss.band.unmapped` | band | frame (WP3 band roles; content dropped today) |
| `loss.band.last-page` | band | frame (WP3 last-page-only footer via runtime page cursor) |
| `loss.group.bands` | group | groups (WP8: the band content lowers into `repeat.groups[]`; a band with no group/data band keeps its `Open` row) |
| `loss.group.key` | group | groups (WP8: plain field-value keys lower; PR5 adds the closed `period` bucket `day\|week\|month\|quarter\|year` and the group-only repeat, executed by the paginator, exporters and designer; hierarchical/specified-order grouping and the remaining Crystal `DateCondition` variants stay `Open` with the payload) |
| `loss.group.sort` | group | groups (WP8: `sortDir` asc/desc/none maps; Top-N and unmapped directions stay `Open` with the payload) |
| `loss.group.options` | group | group (D018 / CE3: `groups[].keepTogether`, `visibleGroupsPerPage`, `startNewPage`, `union`, `minHeightToStartNewPage` and `resetPageNumber` are first-class, executed by the positioned paginator and emitted by the exporters; importers map the Crystal `GroupAreaFormat`, the Jasper group flags, the RDL tablix member flags, the DevExpress `GroupUnion`, the BIRT `repeatHeader`/`pageBreakBefore` and the FastReport `RepeatOnEachPage`/`StartNewPage`) |
| `loss.filter.expression` | formula | rhai (WP11: the record selection/band filter lowers into `repeat.filter` - truthy keeps the row; a formula that does not lower keeps its `Open` row with the payload and the repeat renders the full collection) |
| `loss.formula.compound` | formula | rhai (WP5: lowered to `node.data.expr`, closed) |
| `loss.formula.fieldless` | formula | rhai (WP5: lowered to `node.data.expr`, closed) |
| `loss.formula.variables` | formula | rhai (D018 / CE3: `variables[]` is first-class — every declaration is executable, used or not; usages lower to `variable("id")` engine calls; the runtime evaluates report/group/row scopes with dependency discovery. Aggregate Jasper variables keep lowering into `totals[]`) |
| `loss.formula.print-state` | formula | rhai (WP5 print-state/print-time cursor aliases, closed) |
| `loss.formula.text-first-field` | formula | rhai (WP5: sink `first-field` dead — the whole formula lowers; PR4 closes `ToText`/`CStr` with a pattern through the shared `format_value`, including the numeric `ToText(x, decimals[, separator])` form and the one-argument `Date(value)` conversion) |
| `loss.total.summary` | formula | total (WP4) |
| `loss.total.definitions` | formula | total (WP4) |
| `loss.total.fieldless` | formula | total (WP4: row-count totals) |
| `loss.style.conditional` | style | style (WP6) + rhai for the rule expressions (WP5/WP7). PR5 adds the closed `styleWhen` construct: the first truthy `{condition, style}` rule overlays the base style in the runtime HTML/PDF, the designer data view and the exporters; Crystal `Display_String` lowers to the value expression and the closed literal-color formulas lower to rules. An unmapped formula keeps its row with the source payload |
| `loss.cond.suppress` | conditional | rhai (WP7 visibility/suppression — closed on the corpus) |
| `loss.cond.other-operator` | conditional | rhai (WP7: `ConditionOperator::Other` is not an import destination - importers emit `hideWhen` guards, never `condition` operators) |
| `loss.style.map` | style | style (WP6 struct; unknown keys become `Open`. `keepTogether` is covered by the atomic positioned node; PR3 closes `canGrow`, `textRotation`, `dropShadow` and the rounded corner — the four layout behavior tokens execute in the designer, runtime HTML/PDF and exporters) |
| `loss.style.refs` | style | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| `loss.style.templates` | style | style (WP6 style-template merge) |
| `loss.font.pdf` | style | OutOfScope `fontLicense` (D011) |
| `loss.format.patterns` | formatting | format (WP6 golden token test; the number grammar is self-describing, so decimal-comma locale patterns lower, and a stored date format lowers. A host-locale date default is `decode.date-default`, not a row. PR4 closes the numeric presentation flags `suppressIfZero`/`reverseSign`, the `dddd`/`ddd` weekday tokens and the bracketed negative section; `oneCurrencySymbolPerPage` (page-scoped), `TrailingMinus` and a zero-value string without zero suppression keep their rows) |
| `loss.format.field-types` | formatting | format (WP6 typed fields; a source that does not carry the type is `decode.field-type` with the string fallback — no ledger row) |
| `loss.format.dup-fields` | meta | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| `loss.format.page-numbers` | page-number | template (WP6 `{page}`/`{pages}`; body tokens render via runtime cursor) |
| `loss.format.page-numbers-bool` | page-number | template (WP6; sink `bool-page-numbers` dies) |
| `loss.param.defaults` | parameter | param (WP6) |
| `loss.param.types` | parameter | param (WP6) |
| `loss.param.builtin` | parameter | param (CE2: framework-injected parameters are first-class `fields[]` declarations with `prompt`/`default`/`multi`; the host supplies the value at fill time) |
| `loss.param.cascading` | parameter | param (WP6 `multi`; cascading prompts stay `Open`) |
| `loss.param.inference` | parameter | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| `loss.data.connections` | data-source | OutOfScope `hostData` (D010): execution stays with the host; the declared query/command text rides inert in `dataSources[]` (rpts-v2 §9) |
| `loss.data.inference` | data-source | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| `loss.data.relations` | data-source | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| `loss.data.resources` | image | kind (WP9/WP18: image resources become self-contained `image.source` data URIs; non-image resources stay `Open`) |
| `loss.kind.image` | image | kind (WP9/WP18 `NodeKind::Image` + `image.source`: payloads carrying bytes lower into self-contained `data:` URIs, placements without bytes render the empty box, non-image payloads keep their `Open` row) |
| `loss.kind.chart` | chart | kind (WP10: the closed bar/line/pie shape lowers to `NodeKind::Chart` - one plain category path and one plain value series per series, the aggregate from the series `Summary` or sum; D018 / CE6: an empty shell lowers to the explicit empty chart (`chart: { empty: true }`, warning `chart.empty`, typed `decode.chart-empty` diagnostic), while stacked/3-D/dual-axis/radar variants, multi-series pies and non-field axes keep the `Open` row with the source as payload) |
| `loss.kind.crosstab` | crosstab | kind (WP10: the closed 1×1×1 discrete shape lowers to `NodeKind::Crosstab` — grand-total levels drive the optional totals flags, the grand-total suppress flags honored; `showGrid` + empty-row/column suppression close into the def; the un-executed grid options keep ONE consolidated row naming every option; multi-level/period/formula dimensions, ambiguous measures and `Count` keep the `Open` row with the source refs as payload; OLAP grids stay `Open`) |
| `loss.kind.table` | table | kind (WP9) |
| `loss.kind.table-cell` | table | kind (WP9 cell content/corner cells) |
| `loss.kind.rich-text` | rich-text | kind (WP9 `runs[]` + PR2: literal run trees and the full Crystal run grammar (strikethrough, character spacing) lower; paragraph line spacing (multiple/exact) and left/right/first-line indents ride `runs[].paragraph`; inline field/formula references lower into the flow. RDL expression runs, source HTML rich text and foreign rich-object models keep their `Open` rows) |
| `loss.kind.checkbox` | checkbox | kind (WP10 `NodeKind::Checkbox`: plain data tokens and single formula tokens lower to the boolean value binding, `Checked`/`CheckState` literals lower to constant scripts; static/mixed values keep the `Open` row with the source as payload — the placement renders unchecked) |
| `loss.kind.barcode` | barcode | kind (WP10 `NodeKind::Barcode` + the closed symbology set `code128 \| code39 \| ean13 \| qr`: a plain data token keeps the fieldPath binding, a single formula token binds the lowered script, a literal lowers to the constant script; a symbology outside the closed set — postal codes included — keeps the `Open` row with the source name as payload and an unbound placement; no value source = unbound placement, no row. The PDF bars ship in the same PR) |
| `loss.kind.subreport` | subreport | kind (WP10 inline with parameter linking: resolvable `Subreport.links` lower — the nested `{?param}` references read the parent field (or the parent formula's inlined script, C-corrective) at every lowering site, the linked prompt definition stays out of the merged catalog; unwirnable links keep the `Open` row with the main field as payload; absent file = `Open` with the name) |
| `loss.kind.foreign` | meta | OutOfScope `foreignRuntime` |
| `loss.numeric.f64` | meta | rhai (WP5 `decimal`; sink `f64` dead — totals and scripts accumulate on exact `Decimal`) |

## 4. Crystal `.rpt` (`crystal.rs`)

FastReport-style note: the Crystal importer consumes the `rpt-model` decode
library; `file:line` below is `crates/rpt-import-core/src/crystal.rs`.

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 99 | `loss.decode.stage` | decoder-stage notes forwarded verbatim | str-lists | import (D018 / CE4: typed `decode.stage` warning on `ImportedProject::diagnostics`; the MRT JSON stage is implemented) |
| 171 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 198 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 192 | `loss.group.bands` | `groupHeader`/`groupFooter` bands dropped | str-lists | groups (WP8) |
| 199 | `loss.band.unmapped` | any other area kind dropped (`AreaSectionKind::Other`) | str-lists | frame |
| 205 | `loss.group.key` | group condition field dropped | str-lists | groups (WP8: plain keys lower; PR5 lowers the closed day/week/month/quarter/year periods and the group-only repeat; hierarchical and the remaining DateCondition variants stay Open) |
| 252 | `loss.cond.suppress` | conditional suppression formula ignored | str-lists | rhai |
| 289 | `loss.geometry.shapes` | box / line objects dropped | str-lists | frame (WP12: the crystal line/box lowers to a bordered text frame — horizontal line = top border, vertical = left border, box = four sides; the corpus fixture carries no row. Other importers keep their rows until mapped) |
| 289 | `loss.kind.image` | picture object dropped | str-lists | kind (WP9: the OLE payload joins `assets[]` hash-keyed, `to_bmp` reconstructs bare DIBs; empty payload = placement without data; a `Graphic_Location`/`location_formula` picture is a data-less placement with no row (the runtime renders the empty box + warning); crop keeps its row) |
| 749 | `loss.kind.chart` | chart object outside the closed shape dropped (graph shape outside bar/line/pie/doughnut, multi-field or formula category/value, ambiguous measure, `Count` operation) | str-lists | kind (WP10: the closed shape lowers at the dispatch (`crystal.rs:749` → `chart_node` 1005) - one plain category field, one plain value field and the summary definition attributed like a cross-tab measure; the source shape never widens silently; an object with no category or value reference lowers to the explicit empty chart, D018 / CE6) |
| 741 | `loss.kind.crosstab` | cross-tab outside the closed shape dropped (multi-level/period/formula dimensions, ambiguous measures, `Count`; OLAP grids); the un-executed grid options keep ONE consolidated row per cross-tab (cell margins, keep-columns, repeat labels, suppressed labels, region formats) | str-lists | kind (WP10: the closed 1×1×1 discrete shape lowers at the dispatch (crystal.rs:741 → `crosstab_node` 810) — grand-total levels → totals flags with the suppress flags honored, `showGrid` + empty-row/column suppression close into the def, un-executed grid options consolidate into one row; everything else keeps the `Open` row with the source refs as payload) |
| 289 | `loss.meta.exotic-kind` | map / flash / blob field dropped | str-lists | kind (D018 / CE3: blob → data-bound image; Crystal map/flash carry a `hostData`/`foreignRuntime` boundary — see §22) |
| 1565 | `loss.decode.fallback` | field object with empty data source | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 320 | `loss.total.summary` | summary mapped to a plain field | str-lists | total |
| 347 | `loss.formula.print-state` | special field (Print Date, Report Title, …) dropped in body | str-lists | rhai |
| 368 | `loss.kind.rich-text` | rich text flattened to text/field nodes | str-lists | kind (WP9: literal run trees lower to `runs[]`; field-ref objects and runs outside the closed grammar keep their rows) |
| 444 | `loss.formula.print-state` | special-field run inside a text object dropped | str-lists | rhai |
| 2285 | `loss.kind.subreport` | subreport nesting limit → placeholder | str-lists | kind |
| 2301 | `loss.kind.subreport` | subreport definition not found → placeholder | str-lists | kind |
| 2323 | `loss.kind.subreport` | subreport without body → not inlined | str-lists | kind |
| 2516 | `loss.decode.provenance` | nested ledger entries adopted with provenance (keep their `catalogId`, prefixed `sourceRef`, fresh `occurrenceId`) | str-lists | import (D018 / CE4: nested entries keep `catalogId`/`status` under the prefixed `sourceRef`) |
| 539 | `loss.decode.fallback` | nested running header/footer not inlined | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 543 | `loss.kind.subreport` | subreport inlined as section — the mapping is final (FORMAT.md subreport convention), the informational note is retired | str-lists | flow |
| 587 | `loss.band.page-mixed` | page header/footer band mapped to body section | str-lists | frame |
| 617 | `loss.formula.print-state` | special field dropped from page band | str-lists | rhai |
| 1565 | `loss.decode.fallback` | field object with empty data source in page band | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 644 | `loss.band.page-joined` | multiple page-band objects joined into one template | str-lists | frame |
| 673 | `loss.formula.print-state` | special-field run in page band dropped | str-lists | rhai |
| 720 | `loss.data.inference` | no data table → placeholder collection `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 726 | `loss.data.inference` | collection inferred from first table (no detail refs) | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 1172 | `loss.kind.subreport` | `Subreport.links` parameter linking: unwirnable links (no resolvable parameter name — permanent: the model exposes no parameter index to fall back on; running-total / SQL main side; a `{@formula}` main side whose body does not lower) | str-lists | kind (WP10: resolvable links lower — the nested `{?param}` references read the parent field (or the parent formula's inlined script, C-corrective) at every lowering site (field objects, text runs, formula bodies), the linked parameter's prompt definition never reaches the merged catalog; duplicate links on one parameter resolve first-wins, the second stays ignored (permanent convention); the subreport-side join column rides the record selection, which stays with the host data) |
| 872 | `loss.format.field-types` | database field type unmapped → string | str-lists | format |
| 953 | `loss.format.field-types` | unknown-kind field type unmapped → string | str-lists | format |
| 996 | `loss.format.field-types` | usage-referenced field type unmapped → string | str-lists | format |
| 998 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 1822 | `loss.filter.expression` | record selection formula does not lower to Rhai (ring-3 constructs go `loss.kind.foreign`) | str-lists | rhai (WP11: `DataDefinition.record_selection` lowers into the detail repeat's `filter` — `crystal.rs:495`; the no-detail case keeps an `Open` row; the password/connection test pins that `Password=`/`Pwd=` never reach the `.rpts` or the ledger) |

Silent behaviours (no note call today; rows added by this WP):

| lines | catalogId | construct | closure |
|---|---|---|---|
| 1067–1090 | `loss.geometry.page-snap` | page reconstructed as content+margins, snapped to preset | frame |
| 1092–1098 | `loss.geometry.positions` | per-object twip geometry never read; positions discarded | frame |
| 300–332, 451–463 | `loss.formula.text-first-field` | formula source text never carried; first ref binds | rhai |
| 810–832 | `loss.format.page-numbers-bool` | PageNumber/PageNofM/TotalPageCount collapse into `showPageNumbers` | template |
| 734–770 | `loss.style.conditional` | `ObjectFormat` conditional formats silently ignored | style |
| 166, 185, 234, 597 | `loss.band.static` | suppressed sections skipped (faithful) | flow |
| 266–277 | `loss.geometry.positions` | field-heading linkage lost (heading detached from its field) | frame |
| 917–926 | `loss.param.defaults` | parameter prompt/default/discrete list ignored | param |
| 937–946 | `loss.total.definitions` | summary definitions skipped; running totals as plain fields | total |
| 358–422 | `loss.kind.rich-text` | run colors and per-paragraph layout dropped | kind | WP9: run colors lower through the closed `RunStyle` (`color`/`size`); strikethrough, character spacing, paragraph indent and line spacing keep `Open` rows |
| 848–989 | `loss.data.connections` | SQL command text, connections, joins never read | OutOfScope `hostData` |

## 5. RDL / SSRS (`rdl.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 224 | `loss.decode.no-body` | no `<Body>` element | str-lists | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| 325 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 342 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 184 | `loss.data.connections` | `DataSources/DataSource` connections dropped | str-lists | OutOfScope `hostData` |
| 192 | `loss.kind.image` | embedded images dropped | str-lists | kind (WP9: `EmbeddedImages` payloads join `assets[]`; non-image/undecodable payloads keep their `Open` row) |
| 196 | `loss.kind.foreign` | `<Code>` custom code dropped | str-lists | OutOfScope `foreignRuntime` |
| 199 | `loss.kind.foreign` | `<CodeModules>` assembly references dropped | str-lists | OutOfScope `foreignRuntime` |
| 202 | `loss.kind.foreign` | `<Classes>` custom class instances dropped | str-lists | OutOfScope `foreignRuntime` |
| 205 | `loss.formula.variables` | `<Variables>` report variables dropped | str-lists | rhai |
| 223 | `loss.geometry.extra-pages` | extra `ReportSections/ReportSection` dropped | str-lists | frame |
| 444 | `loss.decode.fallback` | no `<Page>` element; A4 default | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 461 | `loss.decode.fallback` | `PageWidth` unparseable; 210 mm | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 476 | `loss.decode.fallback` | `PageHeight` unparseable; 297 mm | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 498 | `loss.decode.fallback` | `PageMargins/{Top,Right,Bottom,Left}` unparseable; 0 | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 444 | `loss.format.field-types` | field `TypeName` unmapped → string | str-lists | format |
| 450 | `loss.format.dup-fields` | field declared in more than one dataset | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 457 | `loss.format.field-types` | fields without `TypeName` → string | str-lists | format |
| 462 | `loss.data.connections` | dataset query commands dropped | str-lists | OutOfScope `hostData` |
| 498 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind (C-corrective: the same-file `Page` target reads before `ReportFile` — the name for a same-file page reference; the page→band mapping needs a real sample, external-permanent) |
| 1124 | `loss.kind.chart` | `Chart` outside the closed shape / `GaugePanel` / `Map` dropped | str-lists | kind (WP10: the closed shape lowers at the dispatch (`rdl.rs:1124` → `chart_item` 885) - `<Type>`/`<ChartType>` bar/column/line/pie/doughnut, one plain category group field and one aggregate series value per `<ChartSeries>`; an empty shell lowers to the explicit empty chart (D018 / CE6), while a stacked/3-D variant or a multi-series pie keeps the `Open` row with the payload) |
| 1124 | `loss.kind.image` | `Image` dropped | str-lists | kind (WP9: image node; `Source=Embedded` resolves through the embedded-image registry, `External`/`Database` are placements without data) |
| 1124 | `loss.geometry.shapes` | `Line` dropped | str-lists | frame |
| 1124 | `loss.meta.exotic-kind` | `CustomReportItem` dropped | str-lists | kind (D018 / CE3: `OutOfScope foreignRuntime` — a third-party control assembly) |
| 1318 | `loss.decode.fallback` | unrecognized report item dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 537 | `loss.cond.suppress` | `Visibility/Hidden` expression ignored | str-lists | rhai |
| 552 | `loss.kind.rich-text` | rich-text textboxes flattened | str-lists | kind (WP9: literal paragraph runs lower to `runs[]` with the closed grammar and `"\n"` breaks; expression runs keep the flatten + row) |
| 601 | `loss.format.page-numbers` | `Globals!PageNumber`/`TotalPages` in body dropped | str-lists | template |
| 644 | `loss.param.inference` | undeclared parameter added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 656 | `loss.formula.print-state` | `Globals!{other}` (ExecutionTime, UserID) dropped | str-lists | rhai |
| 665 | `loss.formula.fieldless` | expression with no field ref dropped | str-lists | rhai |
| 672 | `loss.total.summary` | single-field aggregate approximated as field | str-lists | total |
| 677 | `loss.formula.compound` | multi-field expression dropped | str-lists | rhai |
| 686 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 707 | `loss.kind.table-cell` | tablix corner cells dropped | str-lists | kind |
| 2025 | `loss.decode.fallback` | tablix without body cells dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 744 | `loss.band.detail-static` | static-only tablix mapped to static content | str-lists | flow |
| 782 | `loss.band.detail-static` | nested data region → nested repeat (mapping note) | str-lists | flow |
| 788 | `loss.kind.table-cell` | non-text cell content dropped | str-lists | kind |
| 801 | `loss.group.key` | tablix row/column group dropped | str-lists | groups (WP8: row-hierarchy keys lower, column groups stay Open) |
| 824 | `loss.data.inference` | tablix references undeclared dataset | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 831 | `loss.data.inference` | tablix has no `DataSetName`; first dataset used | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 836 | `loss.data.inference` | no datasets; placeholder collection `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 861 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 877 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 982 | `loss.format.patterns` | `Style/Format` strings dropped | str-lists | format |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 476–523 | `loss.geometry.positions` | report-item coordinates never read | frame |
| 230–287 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |
| 484–491 | `loss.geometry.shapes` | rectangle → empty section (geometry lost) | frame |
| 914 | `loss.format.page-numbers-bool` | `Globals!PageNumber` in band sets `showPageNumbers` | template |
| 390–409 | `loss.param.defaults` | parameter `DefaultValue` elements ignored | param |
| 921–985 | `loss.style.map` | style attributes beyond the mapped list silently ignored | style |
| 525–542 | `loss.cond.suppress` | `Hidden=true` literal skips the item (faithful) | flow |

## 6. JRXML / JasperReports (`jrxml.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 197 | `loss.kind.foreign` | `<import>` declarations dropped | str-lists | OutOfScope `foreignRuntime` |
| 201 | `loss.style.templates` | `<template>` style imports dropped | str-lists | style |
| 206 | `loss.style.templates` | `<reportFont>` declarations dropped | str-lists | style |
| 209 | `loss.kind.foreign` | `<scriptlet>` dropped | str-lists | OutOfScope `foreignRuntime` |
| 213 | `loss.filter.expression` | `<filterExpression>` does not lower to Rhai | str-lists | rhai (WP11: the Java-dialect expression lowers into the detail repeat's `filter` — `jrxml.rs:318`; a lowered filter with no detail repeat keeps an `Open` row) |
| 217 | `loss.kind.table-cell` | `<dataset>` component dataset declarations dropped | str-lists | kind |
| 222 | `loss.geometry.multi-column` | `columnCount` approximated to single flow | str-lists | frame |
| 228 | `loss.geometry.page-breaks` | `isTitleNewPage`/`isSummaryNewPage` dropped | str-lists | frame |
| 254 | `loss.param.types` | parameter class unmapped → string | str-lists | param |
| 265 | `loss.param.builtin` | built-in parameters skipped | str-lists | param (CE2: framework-injected parameters are first-class `fields[]` declarations with `prompt`/`default`/`multi`; the host supplies the value at fill time) |
| 270 | `loss.param.defaults` | `defaultValueExpression` dropped | str-lists | param |
| 287 | `loss.format.field-types` | field class unmapped → string | str-lists | format |
| 292 | `loss.format.dup-fields` | duplicate `<field>` declaration | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 321 | `loss.formula.variables` | `<variable>` declarations dropped | str-lists | rhai |
| 332 | `loss.data.connections` | `<queryString>` dropped | str-lists | OutOfScope `hostData` |
| 334 | `loss.data.inference` | collection inferred from FROM clause | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 351 | `loss.style.conditional` | `<conditionalStyle>` ignored | str-lists | style |
| 741 | `loss.style.refs` | duplicate `<style>` declaration | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 780 | `loss.style.refs` | style parent chain cycle | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 787 | `loss.style.refs` | dangling style parent | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 844 | `loss.style.refs` | undeclared style reference ignored | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 456 | `loss.kind.rich-text` | markup text treated as plain text | str-lists | kind |
| 469 | `loss.font.pdf` | PDF font attributes dropped | str-lists | OutOfScope `fontLicense` |
| 542 | `loss.format.patterns` | `pattern` / `<patternExpression>` dropped | str-lists | format |
| 555 | `loss.geometry.positions` | absolute element positions flattened | str-lists | frame |
| 565 | `loss.cond.suppress` | `printWhenExpression` ignored | str-lists | rhai |
| 592 | `loss.kind.image` | `<image>` dropped | str-lists | kind (WP9: image node; `data:image/…;base64` expressions decode into `assets[]`, classpath/URL expressions are placements without data) |
| 597 | `loss.geometry.shapes` | `<line>`/`<rectangle>`/`<ellipse>` dropped | str-lists | frame |
| 602 | `loss.geometry.page-breaks` | `<break>` dropped | str-lists | frame |
| 1025 | `loss.kind.chart` | `<chart>`/`<componentElement>` outside the closed shape dropped | str-lists | kind (WP10: `<barChart>`/`<lineChart>`/`<pieChart>` lower at the dispatch (`jrxml.rs:1025` → `chart_element` 1397) when the dataset reads one plain category and one plain value field; an element with no dataset or content lowers to the explicit empty chart (D018 / CE6), while dynamic series keys, compounds, other chart kinds and the component wrapper keep the `Open` row) |
| 1026 | `loss.kind.crosstab` | `<crosstab>` dropped (the Jasper pivot tree — row/column groups with buckets, headers, measures — is outside the closed 1×1×1 shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the JRXML crosstab keeps its `Open` row, split off the chart call-site) |
| 1241 | `loss.decode.fallback` | unsupported band element dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1331 | `loss.decode.fallback` | textField without expression dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 679 | `loss.format.page-numbers` | `$V{PAGE_NUMBER}` in body dropped | str-lists | template |
| 713 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind |
| 1579 | `loss.decode.fallback` | empty expression dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 743 | `loss.data.connections` | `$P!{X}` string-injection parameter dropped | str-lists | OutOfScope `hostData` |
| 758 | `loss.formula.compound` | single-field compound approximated as field | str-lists | rhai |
| 776 | `loss.formula.compound` | unsupported expression body dropped | str-lists | rhai |
| 788 | `loss.formula.print-state` | built-in counters (`COLUMN_NUMBER`, `REPORT_COUNT`, …) dropped | str-lists | rhai |
| 1713 | `loss.decode.fallback` | `$V{X}` not declared | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 800 | `loss.formula.variables` | variable expression not a plain field reference | str-lists | rhai |
| 812 | `loss.total.summary` | variable with `calculation` approximated as field | str-lists | total |
| 825 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 836 | `loss.param.inference` | parameter added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 849 | `loss.data.inference` | no FROM table → placeholder collection `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 887 | `loss.band.page-drawings` | drawings dropped from page band | str-lists | frame |
| 899 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 915 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 991 | `loss.band.static` | columnHeader band → static content | str-lists | frame |
| 1002 | `loss.group.key` | group (by expression) dropped | str-lists | groups (WP8: `$F{X}` lowers, compound keys stay Open) |
| 1007 | `loss.group.key` | group without expression dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 1023 | `loss.band.detail-static` | detail band with no field refs → static | str-lists | flow |
| 1055 | `loss.band.static` | columnFooter band → static content | str-lists | frame |
| 1077 | `loss.band.last-page` | lastPageFooter mapped as running footer (every page) | str-lists | frame |
| 1082 | `loss.band.last-page` | lastPageFooter dropped | str-lists | frame |
| 1094 | `loss.band.nodata-background` | noData band dropped | str-lists | frame |
| 1094 | `loss.band.nodata-background` | background band dropped | str-lists | frame |
| 2266 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 2283 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 1166 | `loss.group.bands` | group header/footer band mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 2408 | `loss.decode.fallback` | `pageWidth`/`pageHeight` unparseable | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2419 | `loss.decode.fallback` | `pageWidth`/`pageHeight` missing; A4 assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2435 | `loss.decode.fallback` | margin attribute unparseable; 0 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 1173–1228 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |
| 939–941, 1115 | `loss.format.page-numbers-bool` | `$V{PAGE_NUMBER}` in running band collapses into `showPageNumbers` | template |
| 409–432 | `loss.style.map` | style attributes outside the emitted `StyleHints` keys ignored | style |
| 298–324 | `loss.formula.variables` | variable `calculation` types (Sum/Count) not modeled | total |
| L100–103 | — | px @72 dpi → mm conversion is the §3.1 unit contract | flow |

## 7. BIRT `.rptdesign` (`birt.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 161 | `loss.data.connections` | data source connections dropped | str-lists | OutOfScope `hostData` |
| 164 | `loss.data.connections` | cube definitions dropped | str-lists | OutOfScope `hostData` |
| 275 | `loss.decode.fallback` | library references dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 170 | `loss.style.templates` | theme reference dropped | str-lists | style |
| 408 | `loss.style.refs` | duplicate style declaration | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 220 | `loss.param.types` | parameter dataType unmapped → string | str-lists | param |
| 234 | `loss.param.defaults` | parameter `defaultValue` dropped | str-lists | param |
| 239 | `loss.param.cascading` | non-scalar parameter declarations dropped | str-lists | param |
| 262 | `loss.data.connections` | data set queries dropped | str-lists | OutOfScope `hostData` |
| 278 | `loss.format.dup-fields` | column declared in more than one data set | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 285 | `loss.format.field-types` | unsupported column dataType → string | str-lists | format |
| 724 | `loss.style.refs` | undeclared `styleName` ignored | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 361 | `loss.style.conditional` | highlight rules ignored | str-lists | style |
| 366 | `loss.format.patterns` | format strings dropped | str-lists | format |
| 407 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 418 | `loss.param.inference` | parameter added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 920 | `loss.decode.fallback` | empty expression dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 450 | `loss.total.summary` | `Total.*` aggregate approximated as field | str-lists | total |
| 454 | `loss.formula.compound` | single-field compound approximated as field | str-lists | rhai |
| 461 | `loss.formula.compound` | unmappable JavaScript expression dropped | str-lists | rhai |
| 488 | `loss.kind.rich-text` | HTML text tag-stripped to plain text | str-lists | kind |
| 563 | `loss.format.page-numbers` | page-number auto-text in body dropped | str-lists | template |
| 570 | `loss.format.page-numbers` | other auto-text types dropped | str-lists | template |
| 590 | `loss.kind.image` | image dropped | str-lists | kind (WP9: image node; `imageName` resolves `embedded-images` into `assets[]`, URL/dynamic sources are placements without data) |
| 1237 | `loss.kind.chart` | extended item (charts etc.) outside the closed shape dropped (both call-sites: page bands 1237, body/cells 1927) | str-lists | kind (WP10: the `Chart` extended item lowers at the dispatch (`birt.rs:1237`/`1927` → `chart_item` 1274) when the chart model parses to `ChartWithAxes` bar/line or `ChartWithoutAxes` pie with one plain row category and aggregate value series; a missing model lowers to the explicit empty chart (D018 / CE6), while another chart kind or a multi-series pie keeps the `Open` row) |
| 1981 | `loss.decode.fallback` | unsupported report item dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 651 | `loss.formula.compound` | data item binding unmappable | str-lists | rhai |
| 674 | `loss.band.detail-static` | table without field cells → static | str-lists | flow |
| 684 | `loss.band.static` | table header rows → static content | str-lists | flow |
| 694 | `loss.band.static` | table footer rows → static content | str-lists | flow |
| 725 | `loss.band.detail-static` | list without field refs → static | str-lists | flow |
| 735 | `loss.band.static` | list header content → static | str-lists | flow |
| 742 | `loss.band.static` | list footer content → static | str-lists | flow |
| 785 | `loss.band.detail-static` | nested data regions → nested repeats (mapping note) | str-lists | flow |
| 792 | `loss.data.inference` | data region without dataSet → `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 863 | `loss.group.key` | group without `keyExpr` dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 867 | `loss.group.key` | group with `keyExpr` dropped | str-lists | groups (WP8: `row["X"]` lowers) |
| 896 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 958 | `loss.format.page-numbers` | non-page auto-text dropped from page band | str-lists | template |
| 971 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 1010 | `loss.geometry.extra-pages` | extra master pages dropped | str-lists | frame |
| 2413 | `loss.decode.no-body` | no `<body>` element | str-lists | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| 2466 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 2483 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 2496 | `loss.decode.fallback` | no page setup; letter assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2517 | `loss.decode.fallback` | master page without type or size; letter assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2527 | `loss.decode.fallback` | unknown page type; letter assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2546 | `loss.decode.fallback` | margins unparseable; 0 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1155 | `loss.geometry.multi-column` | multi-column master page approximated | str-lists | frame |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 751–766 | `loss.kind.table` | grid/free-form cell spans, widths, positions lost | kind |
| 292–369 | `loss.style.map` | style properties outside the emitted keys ignored | style |
| 1096–1188 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 8. FRX / FastReport .NET (`frx.rs`)

> Correction vs earlier assumptions: `.frx` here is the FastReport .NET XML
> layout, not Visual FoxPro. Units: objects are px @96 dpi, page attributes are mm.

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 198 | `loss.format.dup-fields` | column declared in more than one data source | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 205 | `loss.format.field-types` | unsupported column `DataType` → string | str-lists | format |
| 211 | `loss.data.relations` | `<Relations>` dropped | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 221 | `loss.param.types` | parameter `DataType` unmapped → string | str-lists | param |
| 238 | `loss.total.definitions` | `<Total>` definitions dropped | str-lists | total |
| 460 | `loss.style.refs` | duplicate style declaration | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 307 | `loss.data.connections` | `TableDataSource`/`BusinessObjectDataSource` connections and queries | str-lists | OutOfScope `hostData` (WP11: the consolidated row was missing — IMPORT-SUPPORT declared it; now emitted) |
| 511 | `loss.style.refs` | undeclared `EvenStyle`/`Style` ignored | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 301 | `loss.format.patterns` | `Format` attribute dropped | str-lists | format |
| 346 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 390 | `loss.total.summary` | total approximated as field | str-lists | total |
| 396 | `loss.total.fieldless` | total without field ref dropped | str-lists | total |
| 405 | `loss.formula.fieldless` | `[Now()]`-style token dropped | str-lists | rhai |
| 415 | `loss.formula.compound` | computed single-ref token approximated as field | str-lists | rhai |
| 421 | `loss.formula.compound` | token referencing several data sources dropped | str-lists | rhai |
| 435 | `loss.data.relations` | multi-hop qualified reference de-qualified | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 439 | `loss.data.relations` | reference with undeclared source head | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 483 | `loss.format.page-numbers` | `[PageN]` token in body dropped | str-lists | template |
| 506 | `loss.formula.compound` | text object with several field references dropped | str-lists | rhai |
| 512 | `loss.formula.compound` | text object with unmappable part dropped | str-lists | rhai |
| 518 | `loss.formula.compound` | mixed text object approximated as field, literals lost | str-lists | rhai |
| 536 | `loss.geometry.positions` | absolute object positions flattened | str-lists | frame |
| 550 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind |
| 564 | `loss.kind.image` | `PictureObject` dropped | str-lists | kind (WP9: image node; an `Image=` payload sniffs as an image and joins `assets[]`, pictures without bytes are placements without data) |
| 564 | `loss.geometry.shapes` | `ShapeObject` dropped | str-lists | frame |
| 1192 | `loss.kind.checkbox` | `CheckBoxObject` value not a boolean (static/mixed text) → unchecked placement | payload | kind (WP10: plain tokens/formulas lower to the boolean binding, `Checked` literals to constant scripts) |
| 564 | `loss.kind.barcode` | `ZipCodeObject` dropped (postal symbology outside the closed set) | str-lists | kind |
| 564 | `loss.geometry.shapes` | `LineObject` dropped | str-lists | frame |
| 564 | `loss.kind.rich-text` | `RichObject` dropped | str-lists | kind |
| 564 | `loss.kind.table` | `TableObject` dropped | str-lists | kind |
| 564 | `loss.kind.crosstab` | `MatrixObject` dropped (the FastReport matrix is code-populated at runtime - `AddValue` calls; the static file does not describe row/column/measure bindings) | str-lists | kind (WP10: the closed 1x1x1 shape lowers on the crystal importer; the FRX matrix stays `Open` until a file that describes the descriptors shows the shape) |
| 1491 | `loss.decode.fallback` | unknown band object dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 625 | `loss.band.page-drawings` | drawing object dropped from page band | str-lists | frame |
| 637 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 653 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 687 | `loss.geometry.extra-pages` | extra report pages dropped | str-lists | frame |
| 1580 | `loss.decode.no-body` | no `<ReportPage>` (body side) | str-lists | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| 1628 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 1666 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 806 | `loss.data.inference` | data band without DataSource → `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 661 | `loss.filter.expression` | data band `Filter` does not lower to Rhai (missing `Expression` included) | str-lists | rhai (WP11: the `.NET`-dialect `Expression` lowers into the band's repeat `filter` — `frx.rs:1935`; a filter without a value source keeps the row and the placement renders the full collection) |
| 821 | `loss.band.detail-static` | nested data bands → nested repeats (mapping note) | str-lists | flow |
| 843 | `loss.group.key` | group by condition dropped | str-lists | groups (WP8: single-token conditions lower) |
| 848 | `loss.group.key` | group without condition dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 855 | `loss.group.bands` | group header/footer content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 866 | `loss.geometry.overlay` | overlay band dropped | str-lists | frame |
| 1932 | `loss.decode.fallback` | unsupported band dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 886 | `loss.band.static` | column/data header/footer/child bands → static sections | str-lists | flow |
| 1986 | `loss.decode.fallback` | no `<ReportPage>` (page-setup side); A4 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2005 | `loss.decode.fallback` | `PaperWidth`/`PaperHeight` unparseable | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2014 | `loss.decode.fallback` | `PaperWidth`/`PaperHeight` missing; A4 assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2030 | `loss.decode.fallback` | margin attribute unparseable; 0 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 946 | `loss.geometry.multi-column` | `Columns` > 1 approximated | str-lists | frame |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 279–336 | `loss.style.map` | style attributes outside the emitted keys ignored | style |
| 892–962 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 9. MRT / Stimulsoft (`mrt.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 121 | `loss.decode.stage` | JSON serialization form converted to XML; geometry assumed cm | str-lists | import (D018 / CE4: typed `decode.stage` warning on `ImportedProject::diagnostics`; the MRT JSON stage is implemented) |
| 322 | `loss.data.connections` | database connections dropped | str-lists | OutOfScope `hostData` |
| 325 | `loss.data.resources` | embedded resources dropped | str-lists | kind (WP9: image resources join `assets[]`; non-image resources keep their `Open` row) |
| 329 | `loss.data.relations` | dictionary relations dropped | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 334 | `loss.style.templates` | named report styles not resolved | str-lists | style |
| 355 | `loss.data.connections` | data source queries dropped | str-lists | OutOfScope `hostData` |
| 393 | `loss.format.field-types` | unsupported column types → string | str-lists | format |
| 437 | `loss.formula.variables` | variable definitions dropped | str-lists | rhai |
| 456 | `loss.format.dup-fields` | column duplicated within one data source | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 467 | `loss.format.dup-fields` | column duplicated across data sources | str-lists | format (CE2: columns are namespaced per source/dataset — alias-qualified `fields[].path` with `sourceId`/`modelPath`; a repeated declaration in one source merges, a kind conflict is the explicit `mixed` leaf) |
| 481 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 509 | `loss.data.relations` | multi-hop dotted reference de-qualified | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 513 | `loss.data.relations` | reference with undeclared source head | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 538 | `loss.total.summary` | aggregate token approximated as field | str-lists | total |
| 543 | `loss.formula.compound` | aggregate token with 0 or >1 field refs dropped | str-lists | rhai |
| 554 | `loss.formula.variables` | variable approximated as field | str-lists | rhai |
| 559 | `loss.formula.variables` | variable value not a single field reference | str-lists | rhai |
| 571 | `loss.formula.fieldless` | token with no field reference dropped | str-lists | rhai |
| 587 | `loss.formula.compound` | single-ref non-plain expression approximated as field | str-lists | rhai |
| 593 | `loss.formula.compound` | expression referencing several fields dropped | str-lists | rhai |
| 638 | `loss.format.page-numbers` | page-number token in body dropped | str-lists | template |
| 661 | `loss.formula.compound` | text component with several field references dropped | str-lists | rhai |
| 667 | `loss.formula.compound` | text component with unmappable part dropped | str-lists | rhai |
| 673 | `loss.formula.compound` | mixed text component approximated as field | str-lists | rhai |
| 732 | `loss.style.conditional` | `Conditions` (conditional styling) ignored | str-lists | style |
| 737 | `loss.formula.print-state` | per-token `Expressions` ignored | str-lists | rhai |
| 753 | `loss.geometry.positions` | absolute component positions flattened | str-lists | frame |
| 789 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind |
| 1439 | `loss.kind.image` | `StiImage` dropped | str-lists | kind (WP9: image node; the `Image`/`image` payload property joins `assets[]`, components without a payload are placements without data) |
| 1439 | `loss.kind.chart` | `StiChart` outside the closed shape dropped | str-lists | kind (WP10: the closed shape lowers at the dispatch (`mrt.rs:1439` → `chart_node` 1871) - one plain `ArgumentDataColumn` category, one `ValueDataColumn` per plain `ClusteredColumnSeries`/`LineSeries`/`PieSeries`, the series `Summary` aggregate (sum when absent); an empty shell lowers to the explicit empty chart (D018 / CE6), while stacked variants and multi-series pies keep the `Open` row) |
| 1439 | `loss.geometry.shapes` | `StiShape` dropped | str-lists | frame |
| 1627 | `loss.kind.checkbox` | `StiCheckBox` value not a boolean (static/mixed text) → unchecked placement | payload | kind (WP10: plain tokens/formulas lower to the boolean binding, `Checked` literals to constant scripts) |
| 1777 | `loss.kind.barcode` | `StiBarCode` — `BarCodeType` outside the closed set (postal `StiZipCode` included) / value not a single text source → unbound placement | payload | kind (WP10: plain tokens/formulas lower to the value binding, literals to constant scripts; no value source = placement without a row) |
| 1439 | `loss.kind.crosstab` | `StiCrossTab` dropped (the Stimulsoft cross-tab tree carries rendered cells, not the closed 1x1x1 bucket shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the MRT cross-tab keeps its `Open` row) |
| 1439 | `loss.kind.table` | `StiTable` dropped | str-lists | kind |
| 1439 | `loss.kind.rich-text` | `StiRichText` dropped | str-lists | kind |
| 1439 | `loss.meta.exotic-kind` | `StiGauge` / `StiMap` / `StiSparkline` dropped | str-lists | kind (D018 / CE3: gauge/sparkline/map nodes — see §22) |
| 1544 | `loss.decode.fallback` | unknown component type dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 864 | `loss.data.inference` | data band without `DataSourceName` → `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 881 | `loss.group.sort` | data band sorting dropped | str-lists | groups (WP8: `sortDir` maps; unmapped sorts stay Open) |
| 867 | `loss.filter.expression` | data band `Filter` does not lower to Rhai (missing `Expression` included) | str-lists | rhai (WP11: the `.NET`-dialect `Expression` lowers into the band's repeat `filter` — `mrt.rs:2193`; a filter without a value source keeps the row and the placement renders the full collection) |
| 888 | `loss.band.detail-static` | nested data bands → nested repeats (mapping note) | str-lists | flow |
| 914 | `loss.group.key` | group by condition dropped | str-lists | groups (WP8: single-token conditions lower) |
| 919 | `loss.group.key` | group without condition dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 926 | `loss.group.bands` | group band content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 937 | `loss.geometry.overlay` | overlay band dropped | str-lists | frame |
| 956 | `loss.band.static` | column/header/footer/child bands → static sections | str-lists | flow |
| 1001 | `loss.band.page-joined` | multiple page-band components joined | str-lists | frame |
| 1016 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 2428 | `loss.decode.fallback` | `ReportUnit` unsupported; hundredths of inch assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2439 | `loss.decode.fallback` | `ReportUnit` missing; hundredths of inch assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1066 | `loss.geometry.extra-pages` | extra pages flow into the same document | str-lists | frame |
| 2469 | `loss.decode.no-body` | no `<Pages>` found | str-lists | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| 1092 | `loss.band.static` | page-level components mapped to body section | str-lists | flow |
| 2607 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 2623 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 2635 | `loss.decode.fallback` | no page; A4 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2668 | `loss.decode.fallback` | page has no size; A4 assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 2718 | `loss.decode.fallback` | size/margin value unparseable; 0 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 683–740 | `loss.style.map` | style attributes outside the emitted keys ignored | style |
| 1191–1209 | `loss.decode.fallback` | `PaperSize` enum fallback (Letter/Legal/A4) | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1227–1229 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 10. REPX / DevExpress XtraReports (`repx.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 452 | `loss.style.refs` | duplicate `<StyleSheet>` entry | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 512 | `loss.style.refs` | undeclared style reference ignored | str-lists | style (D018 / CE4: duplicate → `style.duplicate` warning; cycle/dangling/undeclared → typed `style.*` errors) |
| 255 | `loss.format.patterns` | `TextFormatString` dropped | str-lists | format |
| 262 | `loss.param.inference` | field added from usage | str-lists | param (CE2: a usage without a declaration declares it — `prompt` for parameters, `sourceId`/`modelPath` for fields; no inference row) |
| 288 | `loss.data.relations` | qualified reference de-qualified to last segment | str-lists | data (CE2: the full relation path stays in `fields[].path` and nests as objects in the model; the runtime resolves it row-relative) |
| 308 | `loss.formula.compound` | computed token approximated as field | str-lists | rhai |
| 313 | `loss.formula.compound` | computed token with 0 or >1 refs dropped | str-lists | rhai |
| 320 | `loss.formula.fieldless` | token with no field reference dropped | str-lists | rhai |
| 330 | `loss.formula.compound` | token referencing several fields dropped | str-lists | rhai |
| 401 | `loss.format.page-numbers` | page-number token in body dropped | str-lists | template |
| 424 | `loss.formula.compound` | control text with several field references dropped | str-lists | rhai |
| 430 | `loss.formula.compound` | control with unmappable part dropped | str-lists | rhai |
| 436 | `loss.formula.compound` | mixed control text approximated as field | str-lists | rhai |
| 457 | `loss.geometry.positions` | absolute control positions flattened | str-lists | frame |
| 489 | `loss.formula.print-state` | `XRPageInfo` DateTime/Time dropped | str-lists | rhai |
| 497 | `loss.format.page-numbers` | `XRPageInfo` in body dropped | str-lists | template |
| 509 | `loss.kind.subreport` | `XRSubreport` external → placeholder | str-lists | kind |
| 1083 | `loss.kind.image` | `XRPictureBox` dropped | str-lists | kind (WP9: image node; an `Image` payload sniffs as an image and joins `assets[]`, pictures without bytes are placements without data) |
| 1083 | `loss.kind.chart` | `XRChart` dropped (the DevExpress chart control serialization is a nested control tree outside the closed one-category/one-value shape; an empty `XRChart` lowers to the explicit empty chart, D018 / CE6) | str-lists | kind |
| 1332 | `loss.kind.checkbox` | `XRCheckBox` value not a boolean (static text) → unchecked placement | payload | kind (WP10: `CheckState` member/static state and plain tokens lower to the boolean binding) |
| 1083 | `loss.geometry.shapes` | `XRLine` / `XRShape` dropped | str-lists | frame |
| 1083 | `loss.kind.crosstab` | `XRCrossTab` dropped (the DevExpress cross-tab tree is outside the closed 1x1x1 bucket shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the REPX cross-tab keeps its `Open` row) |
| 1083 | `loss.meta.exotic-kind` | `XRPivotGrid` / `XRSparkline` / `XRGauge` dropped | str-lists | kind (D018 / CE3: multi-level crosstab / sparkline / gauge nodes — see §22) |
| 1125 | `loss.decode.fallback` | unknown control type dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 574 | `loss.formula.print-state` | `XRPageInfo` DateTime/Time dropped from page band | str-lists | rhai |
| 606 | `loss.band.page-joined` | multiple page-band controls joined | str-lists | frame |
| 622 | `loss.band.page-mixed` | margin band with drawings mapped to body section | str-lists | frame |
| 652 | `loss.data.connections` | report data source definitions dropped | str-lists | OutOfScope `hostData` |
| 1588 | `loss.decode.no-body` | no `<Bands>` found | str-lists | import (D018 / CE4: typed `import.no-body` error; nothing is written) |
| 1640 | `loss.meta.empty-body` | no body content mapped | str-lists | import (D018 / CE4: typed `import.empty-body` error; a nested subreport keeps the `loss.kind.subreport` decision) |
| 1657 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | import (D018 / CE4: typed `import.validation` error from `v2build::finish`; nothing is written) |
| 752 | `loss.group.key` | group without `GroupFields` dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 755 | `loss.group.key` | `GroupFields` entries dropped | str-lists | groups (WP8: field names lower per level) |
| 765 | `loss.group.bands` | group band content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 779 | `loss.data.inference` | detail band without `DataMember` → `data` | str-lists | data (CE2: the repeat binds a declared `dataSources[]` source with a model — the declared dataset/data member, else the single/first declared source, else a source declared from the region's own columns; never a placeholder collection) |
| 793 | `loss.band.detail-static` | nested detail bands → nested repeats (mapping note) | str-lists | flow |
| 1824 | `loss.decode.fallback` | unsupported band dropped | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 828 | `loss.decode.fallback` | `static_band` note path (currently dead: both callers pass `None`) | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1872 | `loss.decode.fallback` | `PageWidth`/`PageHeight` unparseable | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1881 | `loss.decode.fallback` | `PageWidth`/`PageHeight` missing; letter assumed | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |
| 1900 | `loss.decode.fallback` | `Margins` component unparseable; 0 used | str-lists | import (D018 / CE4: documented default → `decode.*` warning; unparseable/unsupported/unknown/incomplete → typed error) |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 462–483 | `loss.kind.table` | XRTable/XRTableRow geometry not preserved | kind |
| 194–249 | `loss.style.map` | style attributes outside the emitted keys ignored (incl. strikeout) | style |
| 834–893 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 11. Cross-importer sinks (IR- and pipeline-level)

| catalogId | construct | sink | closure |
|---|---|---|---|
| `loss.style.map` | `styleHints` is a free `Map<String, Value>`; a key written and ignored by `css.rs` looks saved but is a loss | styleHints-map | style (WP6 struct; unknown attribute = `Open`) |
| `loss.format.page-numbers-bool` | `showPageNumbers: bool` collapses N-of-M formats (all importers) | bool-page-numbers | template (WP6) |
| `loss.cond.other-operator` | `ConditionOperator::Other(String)` accepts any operator; the consumer draws children once | other-operator | rhai (WP7) |
| `loss.numeric.f64` | numeric field values ride on `serde_json` binary64 end to end | f64 | rhai (WP5 `decimal`: serde_json `arbitrary_precision` keeps the literal text, totals/scripts accumulate on `Decimal`) |
| `loss.meta.designer-panel` | the designer never re-reads `import-report.json`; losses are invisible in the canvas | str-lists | WP1 (`losses[]`/`decisions[]` in the `.rpts`, mirrored in `extension/src/ir.ts`) + WP12 (the Losses panel reads them: filters, jump, resolve; `loss-ledger.md` is the deterministic projection) |

## 12. Acceptance status (WP0)

- Every `note_*` call-site of the seven importers is a row: crystal 32/32,
  rdl 42/42, jrxml 62/62, birt 49/49, frx 44/44, mrt 51/51, repx 36/36
  (316 call-sites; multi-construct sites split per construct).
- Silent behaviours observed in the importer sources are catalogued above.
- `OutOfScope` rows cite only the four closed reasons (`hostData`,
  `fontLicense`, `foreignRuntime`; `nativeLibrary` has no call-site on the
  current corpus — it will be claimed by the Crystal UFL ring in WP5).
- Rows marked `kind` (the exotic family) are closed by CE3 and stay in the
  denominator and the
  ledger until a WP claims them; they may not be re-labelled `OutOfScope`
  without one of the four reasons (§4 sink ban).
- `char_*` tests: none exist yet (temporary-name clause is vacuous at WP0).

## 13. WP2 migration status — complete

- **Machinery**: `rpt-import-core::LossLedger` (`open`/`out_of_scope`/`decode`/
  `adopt`) emits `rpt_core::LossEntry` values with `OccurrenceNamer`-derived
  `occurrenceId`s; the importer `Ctx` carries the ledger into
  `ProjectIr.losses` (validated by `rpt-core`).
- **Migrated: all seven importers** (crystal, rdl, jrxml, birt, frx, mrt, repx).
  Every `note_*` call-site of each importer is a catalogued ledger entry with a
  stable `sourceRef` and — where §3.3 of the plan demands it — the source
  payload (formulas, patterns, keys, group conditions). Rows whose closure is
  `flow` retired the note without an entry: the current mapping **is** the
  final behaviour (e.g. static bands, nested data regions → nested repeats).
  `OutOfScope` rows cite one of the four closed reasons inline (`hostData`,
  `foreignRuntime`, `fontLicense`); `nativeLibrary` has no call-site on the
  current corpus.
- **Bridge retired**: the three-string `Lossiness` (`dropped`/`approximated`/
  `decode`) and the `note_*` wrappers are deleted. `ImportReport` carries only
  `source`; `import-report.json` is the `ir.losses` array itself.
- **Baseline** (`crates/rpt-import-core/tests/fidelity.rs`): the pinned corpus
  is the seven `samples/` files plus the crystal code-built fixture in the
  test. The corpus baseline pins the per-`catalogId` `Open` counts for all six
  sample importers (exact counts, both directions); the crystal side is pinned
  on the code-built fixture. The "cannot rise" gate arms after each capability
  merges, per EXECUTIVE-PLAN §5 WP2 — the `fidelity.rs` bridge assertion still
  fails on any ledger entry outside the pinned counts.

## 14. WP4 status — totals close the aggregate family

`totals[]` (D014 / WP4, `docs/FORMAT.md` §Totals) is the IR shape; the runtime
(HTML + PDF), the designer preview and the four exporters execute it. The
whole-formula aggregate rows close **without a ledger entry** — the construct
is in the IR:

- **`loss.total.summary` → 0 on the corpus.** Crystal summaries lower via the
  decoded `SummaryField` (exact `SummaryOperation` mapping; `Count` and the
  two-field/percentile operations stay Open — their semantics do not match a
  kind); Crystal running totals lower to `runningValue` when never-reset and
  unconditioned (`Sum` only), and the previously **silent** binding to the
  `#{name}` catalog field now carries a loud `Open` row when it does not map;
  summaries placed inside the detail band keep their evaluation-time
  semantics (Open). SSRS `=Fn(Fields!X.Value)` with an explicit scope argument
  or a compound argument stays Open (`loss.total.summary` /
  `loss.formula.compound`). Jasper variables with `calculation`
  Sum/Average/Lowest/Highest/DistinctCount and `resetType` Report/Page lower
  (Group/Column resets stay Open); `REPORT_COUNT`/`PAGE_COUNT` lower to
  report/page row counts; the `calculation`-less variable alias binding is
  exact and needs no note. BIRT `Total.sum/avg/min/max/countDistinct/
  runningSum` lower; the rest stays Open. FRX `<Total>` definitions lower
  through their usages (Sum/Min/Max/Average), inline `[Sum([X])]` tokens too;
  FastReport `Count` stays Open.
- **`loss.total.definitions` → 0 on the corpus.** The FRX dictionary note
  retires when every definition either lowered into `totals[]` or carries its
  per-usage row; unused definitions keep the note.
- **`loss.total.fieldless`** survives as the per-usage row for fieldless
  total expressions (no deterministic row source without a field).
- **Count semantics**: the IR `count` counts rows of the row source; sources
  that count *non-null values* (Crystal `Count({X})`, SSRS `Count(expr)`,
  BIRT `Total.count`, FastReport/Stimulsoft/DevExpress `Count`) stay Open
  until a value-count kind exists — a silently dropped value filter would be
  a fake match.
- **Baseline** (fidelity.rs, same PR): the corpus drops to 12 rows
  (`loss.formula.variables` 3→2, the totals family 5→0); the crystal fixture
  moves its summary to the ReportFooter (where summaries live) and drops the
  `loss.total.summary` row (zero rows are asserted by absence). The geometry
  and totals families are now zero on the corpus.
## 15. WP5 status — Rhai closes the formula families

The expression engine (D014 / WP5, `docs/EXPRESSIONS.md`) is the alias table +
`crates/rpt-expr` (sandboxed Rhai 1.27, `decimal` feature, `set_max_operations(10_000)`,
depth 32, no file imports, no string `eval`, looping enabled) + the lowerers in
`crates/rpt-import-core/src/expr/` (one shared recursive-descent engine
parameterized per dialect: Crystal statements / Basic, VB/SSRS, Java, JS/BIRT,
.NET criteria for FRX/MRT/REPX) + runtime evaluation (`rpt-runtime-core::exprs`)
+ the preview facade (`rpt-runtime-wasm::eval_expr`, consumed by
`renderIr.ts` — one engine, no TS mirror). The construct is in the IR
(`bindings[].expr = { lang: "rhai", source }`, docs/FORMAT.md §Expressions):
closed rows produce **no ledger entry**.

- **`loss.formula.compound` → 0 on the corpus.** Compound and multi-field
  expressions lower to whole Rhai and compile on the engine at import time.
  A lowered script binding carries **no** fallback `fieldPath` (validate
  rejects the pair). Failure keeps the Open row with the source payload.
  Mixed text objects (literal + tokens) lower to display-template scripts:
  the literals concatenate with the rendered cursor calls (no arithmetic
  rewrite of a display template — the design call the FRX/MRT/REPX fixtures
  pin).
- **`loss.formula.fieldless` → 0 on the corpus.** Zero-field formulas
  (`[Now()]`, print-state aliases) lower to scripts on the node; the `first-field`
  sink is dead for good (`loss.formula.text-first-field` too — the whole formula
  lowers, the first ref never substitutes it).
- **`loss.formula.print-state` → 0 on the corpus.** Print-state and
  evaluation-time tokens lower to cursor aliases (`page_number()`,
  `total_pages()`, `record_number()`, `print_date()`, `report_title()`, …); the
  pass attributes (`WhilePrintingRecords`, …) are compile-time no-ops (the pass
  is the placement, docs/RUNTIME.md). Tokens without a cursor yet (Jasper
  `COLUMN_NUMBER`/`COLUMN_COUNT`, MRT `GroupLine` family, `XRPageInfo`
  DateTime) keep Open rows — a ring-2 hole is never `OutOfScope`.
- **`loss.formula.variables` → 2 on the corpus (per-definition rows).** Usages
  resolve individually and exactly: a variable whose value is a plain single
  field reference binds that field (no note), anything else inlines its value
  expression and lowers it. The blanket definitions note retired; definitions
  with **no usage** keep one Open row each (the corpus has one per mrt
  fixture: `Title`, defined but never displayed). Jasper/RDL variables resolve
  through the same inline mechanism (depth-limited).
- **Ring 3 is positive identification, never a silent drop.** Crystal UFL
  calls → `loss.kind.foreign` `OutOfScope nativeLibrary`; JDK/Groovy class
  calls and `new X()` beyond the aliases → `foreignRuntime` (the qualified-name
  chain is detected in the lowerer — see `tests/jrxml.rs` acceptance); custom
  .NET methods in FRX/MRT/REPX → `foreignRuntime` (BCL `Math` is ring 2 and
  lowers); RDL `Code.` members → `foreignRuntime`; BIRT `Packages.*` →
  `foreignRuntime`; `$P!{}` → `hostData`.
- **`loss.numeric.f64` → closed.** serde_json runs with `arbitrary_precision`
  (the number's literal text survives parse/serialize round trips), script
  fractional literals lower to `parse_decimal`, and the totals engine
  accumulates on exact `Decimal` (`rpt-runtime-core::totals`): `0.1 + 0.2 +
  0.3` sums to exactly `0.6`. The `f64` sink is dead.
- **Baseline** (fidelity.rs, same PR): the corpus metric drops to 11 catalog
  rows; `loss.formula.compound`, `loss.formula.fieldless` and
  `loss.formula.print-state` leave the baseline (zero rows are asserted by
  absence); `loss.formula.variables` keeps 2 per-definition rows. The crystal
  fixture keeps `loss.cond.suppress` (WP7 visibility) and loses its
  print-state row (the `Print Date` special field lowers to `print_date()`).

## 16. WP6 status — style, format, page numbers, parameters

The four §3.5 capabilities landed together (D014 / WP6): the closed `NodeStyle`
struct (`docs/FORMAT.md` §Node style), `fields[].format` over the closed token
grammar (§Formatting), `{page}`/`{pages}` templates (§Page tokens) and the
parameter trio `prompt`/`default`/`multi` (§Parameters). The construct is in
the IR and designer, exporters and runtime (HTML + PDF) execute it:

- **`loss.style.map` — closed.** The free `styleHints` map is gone: every
  importer writes the struct, and a source attribute outside the struct emits
  one `Open` row per distinct attribute instead of landing in the file. The
  struct also **gains coverage the map era dropped silently**: Crystal borders
  / colors / vertical alignment, RDL borders/padding/vertical-align/line-height,
  jrxml `<box>` padding + pen, BIRT page-break/padding, FRX/MRT/REPX vertical
  alignment and strikeout. The corpus notes zero `loss.style.map` rows (the
  corpus styles map entirely into the struct). PR3 closed the last four
  positioned constructs (`canGrow`, `textRotation`, `dropShadow`, the rounded
  box corner); see §27.
- **`loss.style.conditional` / `loss.style.templates`** keep their
  rows: conditional-format rule expressions have no conditional-style construct
  yet (needs the rhai rules of WP7); jrxml `<template>`/`<reportFont>` and the
  BIRT theme are external/library references that cannot be inlined (the
  same explicit treatment as absent subreport files). Both are zero on the corpus, so the gate
  holds.
- **`loss.format.patterns` — zero on the corpus.** Recognized .NET/Java/BIRT
  tokens translate to closed `FieldFormat`s (`crates/rpt-import-core/src/
  pattern.rs`); the repx XRPageInfo `TextFormatString` lowers into the page
  template. Crystal's stored `FieldFormat` leaves are mapped too (numeric
  decimals/thousands/currency, boolean output types, stored date orders; the
  value-type default `#,##0.00` applies when no leaf exists). Unmappable
  tokens keep the `Open` row and the raw value renders.
- **`loss.format.page-numbers` / `loss.format.page-numbers-bool` — closed.**
  The `bool-page-numbers` sink is dead: importers emit `{page}`/`{pages}`
  template text nodes (keeping the source frame) instead of flipping
  `showPageNumbers`, and body constructs no longer drop. The runtime cursor
  substitutes the tokens in positioned HTML/PDF and the PDF margin boxes; flow
  body tokens stay literal (documented degradation — margin boxes are the
  supported surface).
- **`loss.param.defaults` — zero on the corpus.** Crystal `ParameterField`
  (prompt/initial/default values/multi), RDL literal `<DefaultValue>` (typed;
  expression defaults stay `Open`), jrxml literal `defaultValueExpression`
  (per-parameter rows replace the aggregate note) and BIRT literal
  `defaultValue` map onto `prompt`/`default`/`multi`. Range defaults and
  discrete pick lists keep per-parameter rows.
- **`loss.param.types` / `loss.param.cascading`** keep their rows for the
  genuinely unmappable declarations (custom classes; cascading prompt groups).
  Multi-value parameters map (`java.util.List/Collection`, BIRT
  `paramType="multi-value"`); both are zero on the corpus.
- **Baseline** (fidelity.rs, same change): the corpus drops to 9 catalog rows —
  `loss.format.patterns` (1→0) and `loss.param.defaults` (1→0) leave the
  baseline; `loss.style.map` and the page-number families are zero (asserted
  by absence). Crystal fixture unchanged.

## 17. WP7 status — visibility closes the conditional-suppression family

The §3.5 visibility capability landed (D014 / WP7): `visibilities[]` is in the
IR (`docs/FORMAT.md` §Visibility) and designer (data view), exporters and
runtime (HTML + PDF) execute it:

- **`loss.cond.suppress` — closed on the corpus.** Crystal `Suppress` formulas
  and RDL `Hidden` expressions lower **direct** to the hide-when guard (the
  source formula *is* the suppress condition — statement-based formulas keep
  working); jrxml `printWhenExpression` lowers **negated** (show-when →
  hide-when). The crystal fixture's suppress formula lowers to the guard
  (`field("Command.name") == "x"`, truthy → hidden); the rdl and jrxml test
  fixtures assert their guards. A guard that does not lower keeps the
  `Open` row with the source payload and the `expr: null` marker — the object
  stays hidden, never the killed always-visible sink; a ring-3 guard goes
  `loss.kind.foreign` OutOfScope. The crystal fixture's baseline loses the row
  (corpus 9 → the crystal side at 5).
- **`loss.cond.other-operator` — dead as an import destination.** The
  importers emit `visibilities[]` entries, never `conditions[]` operators;
  `ConditionOperator::Other` survives only as the additive-reader tolerance
  for newer producers (explicit empty value, unchanged).
- **Runtime semantics** (docs/RUNTIME.md): the guard evaluates per placement —
  row scopes active inside repeats; the positioned paginator evaluates at
  placement (a hidden subtree never enters the page stream; the page cursor
  is known, the total is not — guards reading it evaluate against an absent
  value); flow evaluates where the node is placed; the positioned static slot
  stays reserved (frames are absolute). Unresolved/failed guards hide +
  `visibilityFailed` warning (+ the HTML comment); PDF carries the warning.
- **Baseline** (fidelity.rs, same change): `loss.cond.suppress` leaves the
  crystal fixture baseline; the corpus baseline is unchanged at 9 rows (the
  pinned corpus files carry no visibility constructs beyond the crystal
  fixture).
## 18. WP8 status — groups close the group families

The §3.4 groups capability landed (D014 / WP8): `repeats[].groups[]` is in the
IR (`docs/FORMAT.md` §Groups, invariant 15) and the runtime paginator, the
designer data view and the four exporters execute it:

- **`loss.group.bands` — closed on the corpus.** Crystal `GroupHeader`/
  `GroupFooter` areas pair to their group definitions (name-key pairing, the
  rpt-rs convention, innermost-first fallback) and their content lowers into
  the group's bands; jrxml `<groupHeader>`/`<groupFooter>` bands, frx/mrt
  `GroupHeaderBand`/`GroupFooterBand` content and the repx `GroupHeaderBand`
  band lower the same way (the frx/mrt/repx shells pair to the nearest data
  band — headers lean to the following band, footers to the preceding one,
  because some serializers store the group header after the data band). The
  corpus and the crystal fixture baselines lose the family (asserted by
  absence).
- **`loss.group.key` — closed on the corpus.** Plain field-value keys lower:
  crystal `condition_field`, jrxml `$F{X}` `groupExpression`, birt
  `row["Column"]` `keyExpr`, rdl row-hierarchy `=Fields!X.Value`
  `GroupExpressions` (one level per expression), frx/mrt single-token
  `Condition`/`{Source.Column}`, repx `GroupFields` field names (one level per
  key, the band anchoring on the outermost). PR5 closes the calendar periods:
  Crystal `Daily`/`Weekly`/`Monthly`/`Quarterly`/`Annually` lower to
  `GroupDef.period` (`day`/`week`/`month`/`quarter`/`year`), the paginator
  buckets the ISO date key to its period start, the designers' data view
  mirrors it and the exporters declare `data-group-period`. A period group with
  no detail band lowers to a **group-only repeat** (empty row children, the
  bands still execute), so the source shape is represented rather than dropped.
  What stays `Open` (none occur on the corpus): the remaining Crystal
  `DateCondition` variants (bi-weekly, semi-monthly, semi-annual, time-of-day,
  boolean transition), specified-order (`hierarchical`) grouping and
  expression/compound keys in every dialect — each keeps its row with the
  source payload; a period group on a non-date field is a typed
  `import.group-period` error.
- **`loss.group.sort` — mapped, corpus unaffected.** `sortDir` (`asc`/`desc`/
  `none`) maps from crystal `Sort.direction`, rdl member `SortExpressions`
  direction, birt `sort-direction`, repx `GroupField` `SortOrder`. Crystal
  Top-N/Bottom-N group sorts and unmapped direction values keep their rows
  (rows keep the data order — never a guessed order).
- **`loss.group.options` — closed by D018 / CE3.** The pagination options are
  first-class `groups[]` members executed by the positioned paginator and
  emitted by the exporters: crystal keep-together / visible-groups-per-page /
  area `newPageBefore`, jrxml
  `isStartNewPage`/`isResetPageNumber`/`minHeightToStartNewPage`, repx
  `GroupUnion`/`KeepTogether`/`StartNewPage`. None occur on the corpus (the
  repx fixture's `GroupUnion="WithFirstDetail"` maps to the union value).
- **Runtime semantics** (docs/RUNTIME.md): the positioned paginator
  stable-sorts the rows by the group keys (Decimal-exact comparisons),
  breaks at key change (header with the group's first row active, footer with
  the last, closing innermost-first, header keep-with-next, `repeatHeader`
  re-print on continuation pages), and group-scope totals resolve per
  instance (`runningValue`/`rowNumber` included). Nested repeats with groups
  render flat + `groupsUnsupported`; flow documents cannot carry groups
  (validate rejects, like frames/roles/columns).
- **Baseline** (fidelity.rs, same change): `loss.group.bands` (3) and
  `loss.group.key` (4) leave the corpus baseline — 9 → 7 rows; the crystal
  fixture baseline loses its two group rows — 5 → 3 rows.

## 19. WP9 status — runs, images and tables close the kind families

The WP9 capability landed (D014): rich runs, images and tables are in the IR
(`docs/FORMAT.md` §Runs/§Images/§Tables, invariants 16-18) and the runtime, the
designer preview and the four exporters execute them:

- **`loss.kind.rich-text` — closed on the corpus.** Crystal text objects lower
  to one rich text node (per-run styles through the closed `RunStyle`,
  paragraph boundaries as `"\n"` break runs); PR2 (§26) closed the remaining
  Crystal rows: mixed field-ref objects, paragraph line spacing/indents and the
  run character spacing/strikethrough lower inline. RDL textboxes whose
  `Paragraphs` carry only literal `TextRun`s lower the same way (run-level
  `<Style>` subset; expression runs keep the flatten + row). What stays `Open`
  (none occur on the corpus): rdl expression runs, jrxml `textElement`
  `markup`, birt HTML text, frx `RichObject`, mrt `StiRichText` — each keeps
  its row with the source payload.
- **`loss.kind.image` — closed on the corpus.** Crystal OLE pictures
  (`to_bmp` reconstructs bare DIBs) and every other importer's bytes-bearing
  image construct join `assets[]` keyed by sha256 (`img-<12hex>`, dedup — the
  same picture in two placements shares one asset; the ledger never carries
  the base64). jrxml data-URI `<imageExpression>`s decode into assets;
  classpath/URL expressions, empty payloads and runtime graphic-swap formulas
  are placements without data — the runtime renders the empty box +
  `missingAsset`, **no row** for the placement itself; a graphic-swap formula
  ignores any static bytes the source also carries (the formula is the source
  of truth). Non-image payloads
  (metafiles, undecodable base64) keep their `Open` row with the sha256 as
  payload. Closes in the same change: rdl `EmbeddedImages`/`Image` items,
  birt `embedded-images`, frx `PictureObject`, mrt `Image` components + image
  `Resources` (non-image resources stay `Open` on `loss.data.resources`),
  repx `XRPictureBox`.
- **Runtime semantics** (docs/RUNTIME.md): runs render in flow + positioned
  HTML (`<span>` per styled run, `<br>` per break) and in the PDF (face
  switches per run over the base-14 set); images embed as HTML data URIs and
  as PDF XObjects (JPEG `/DCTDecode` verbatim, PNG raw samples + `/SMask`,
  BMP incl. bare DIBs — anything else warns `unsupportedImage`); tables
  render `<table class="rs-table">` with the authored `colgroup`/spans, cells
  evaluate like body leaves (guards included), flow breaks whole rows,
  positioned clips + warns `tableOverflow`/`positionedOverflow`.
- **Baseline** (fidelity.rs, same change): `loss.kind.image` (2) leaves the
  corpus baseline - 7 -> 6 rows; the crystal fixture baseline closes the
  rich-object and picture rows at the fixture level in the same change (the
  `loss.geometry.shapes` row closes in WP12, §20).

## 20. WP12 status — panel, resolve and deterministic ledger

The panel + ledger capability landed (D014 / WP12). The ledger is no longer
write-only: the designer reads it, the author can close a row with its
capability, and the file carries the deterministic projection.

- **Panel**: the designer's Losses webview view reads the open IR's `losses[]`
  (never a stale import report), filters by `status` / `catalogId` / importer
  (`meta.importer`, additive), and jumps to the first `nodeIds` hint that still
  exists. A dangling hint disables the jump button — it is a hint, not an
  invariant, and never an error.
- **Resolve**: the closed patch set is `binding` (WP5), `filter` (WP11),
  `visibility` (WP7), `chart` / `crosstab` / `barcode` (WP10), `format` /
  `style` / `param` (WP6), `groupKey` (WP8). The patch kind must match the
  row's catalog; a script patch compiles on the sandboxed Rhai engine before
  the row leaves `losses[]`. The host applies the patch, removes the occurrence
  and records `{ occurrenceId, catalogId, sourceRef, patch }` in `decisions[]`.
  Decode/inference rows have no capability and offer no resolve.
- **Re-import replay**: a decision whose `occurrenceId` returns is reapplied
  (row leaves `losses[]`); an orphan decision is conserved; a decision whose
  target no longer applies keeps the row `Open` (pending). No prune, ever.
- **Deterministic projection**: `loss-ledger.md` renders the same bytes for the
  same IR (sorted by occurrence id; no timestamp). Assets appear as id + media
  type + sha256 + byte length — never base64; every string passes the
  `Password=`/`Pwd=` redaction (the WP11 producer-side test stays the first
  guard).
- **Acceptance gate** (`crates/rpt-import-core/tests/fidelity.rs`,
  `corpus_ledger_contains_only_out_of_scope_and_uncovered_opens`): on the
  pinned corpus every remaining `Open` row is one of the decode rows
  (`loss.decode.stage`, `loss.formula.variables` — the documented unused-
  definition note, `loss.kind.chart` — the empty-shell fixtures); no
  `loss.geometry.*` and no ring-1/2 formula **occurrence** survives (the
  per-definition unused-variable note stays — no formula is carried or
  executed). The crystal fixture's last geometry row (`Line1`) closed into a
  bordered frame in the same change, so that fixture carries no `Open`
  occurrence at all. CE2 closed the five data-contract rows
  (`loss.data.inference`, `loss.data.relations`, `loss.format.dup-fields`,
  `loss.param.builtin`, `loss.param.inference`): the corpus carries no
  occurrence of them.

## 21. WP13 status — coverage gate and negative-closure review

The gate landed (D014 / WP13). The catalog is cross-checked against the corpus
mechanically, the metric is pinned in both directions, and every closure that
is **not** "the construct is in the IR and executed" is reviewed once, here.

**D018 (2026-11-18) superseded the acceptance language of this section; CE6
closed it (2026-11-18).** Every catalog row now ends `Closed` or `OutOfScope`:
the coverage gate requires **zero** `Open` rows on the pinned corpus, the
CE1 ratchets (`docs/coverage-baseline.json`, `docs/doctrine-baseline.json`) are
removed, and the retired doctrine vocabulary has zero occurrences.

### The gate

`crates/rpt-import-core/tests/fidelity.rs`:

- `catalog_tables_reference_only_section_3_rows` — catalog integrity: every
  backticked `loss.*` id in **any** table of this document is a §3 row (no
  construct in a list without a voice), §3 carries no duplicate ids, every
  closure cell classifies into the §2 legend, and every `OutOfScope` cell cites
  one of the four closed reasons. The test reads this file at test time — the
  document is the single source of truth.
- `catalog_coverage_gate_is_exact_on_the_pinned_corpus` - capability side:
  on the pinned corpus (the seven samples + the code-built crystal fixture)
  **every** capability row emits zero `Open` occurrences (D018 / CE6). The test
  also computes the metric and pins its numbers: catalog 68, `OutOfScope` 3,
  denominator 65, closed 65, decode 0, unclaimed 0.

The zero-`Open` corpus gate (`corpus_has_zero_open_rows_per_catalog`), the
ledger audit (`corpus_ledger_contains_only_out_of_scope_entries`) and the
password test stay green alongside it.

### The metric (README numerator)

| | rows |
|---|---|
| catalog rows (§3) | 68 |
| `OutOfScope` — excluded from the denominator | 3 |
| **denominator** | **65** |
| **closed end to end** - construct in the IR, executed by designer/exporters/runtime, zero `Open` on the corpus | **65 (100%)** |
| not closed | 0 |

CE2 closed the five data-contract rows (collection inference, relation paths,
duplicate field names, built-in parameters, usage-derived parameters); CE3
closed first-class variables (`loss.formula.variables`), the group pagination
options (`loss.group.options`) and the exotic-kind family
(`loss.meta.exotic-kind`); CE4 closed the seven decode rows as capability rows:
the construct is now the typed `ImportDiagnostic`/`ImportError` channel
(§23), not a coverage gap. The rows stay in the catalog and the denominator —
nothing is deleted to raise the percentage. Capability rows count closed
because the construct executes (pinned by the WPs' own fixtures).

### Negative-closure review

**A. `OutOfScope` — the three rows and the reserved reason.**

| row | reason | audit |
|---|---|---|
| `loss.data.connections` | `hostData` (D010) | All seven importers keep SQL/connection/query **execution** with the host; WP18 declares the source query/command text inertly in `dataSources[]` (documentation only, never executed). WP11 added the consolidated FRX row that IMPORT-SUPPORT declared; `connection_secrets_never_reach_the_file_or_the_ledger` pins that `Password=`/`Pwd=` reach neither the `.rpts` nor the ledger. Ring 3 by construction (the engine never executes SQL). |
| `loss.font.pdf` | `fontLicense` (D011) | jrxml `pdfFontName`/`pdfEncoding`/`isPdfEmbedded` never enter core; the runtime is base-14 only and typographic fidelity stays the browser print path. Ring 3 (embedded-font licensing). |
| `loss.kind.foreign` | `foreignRuntime` | RDL `<Code>`/`<CodeModules>`/`<Classes>`; jrxml `<import>`/`<scriptlet>` and JDK/Groovy class calls; BIRT `Packages.*`/Java; FRX/MRT/REPX custom .NET methods. Positive identification only: the lowerer detects the qualified-name chain and emits the reason (pinned by `tests/expr.rs` and the importer tests); a BCL `Math` call is ring 2 and lowers. Ring 3. |
| — | `nativeLibrary` | No corpus call-site yet; the Crystal UFL ring claims it — `tests/expr.rs` pins the qualified additional-function call → `nativeLibrary:`. The closed reason exists in code and test before any corpus file needs it. |

None of the four reasons is used for a ring-1/2 function (the alias boundary
is [EXPRESSIONS.md](EXPRESSIONS.md)); no payload blob rides an `OutOfScope`
row.

**B. Decode rows (7) — closed by CE4 as capability rows.**

| row | implemented behaviour |
|---|---|
| `loss.decode.stage` | the decoder-stage note is a typed `decode.stage` warning on `ImportedProject::diagnostics`; the MRT JSON serialization is a supported decode path (the source `ReportUnit` is carried through) |
| `loss.decode.validation` | a produced document that fails `validate()` aborts the import with a typed `import.validation` error; nothing is written |
| `loss.decode.fallback` | documented defaults are `decode.page-default`/`decode.unit-default` warnings; unparseable/unsupported/unknown/incomplete constructs are typed `decode.*` errors that abort the import |
| `loss.decode.no-body` | the required body element is absent → typed `import.no-body` error; nothing is written |
| `loss.decode.provenance` | nested subreport ledger entries keep their `catalogId`/`status` under a prefixed `sourceRef`; nested diagnostics adopt under the same prefix |
| `loss.meta.empty-body` | a body element that maps no content → typed `import.empty-body` error; a nested subreport with no body keeps the `loss.kind.subreport` decision |
| `loss.style.refs` | duplicate declarations dedupe to the first with a `style.duplicate` warning; cycle/dangling/undeclared references are typed `style.*` errors (a `style.external` warning when the source declares a provider) |

These rows are capability rows: the construct is the typed diagnostic/error
channel, surfaced to the host and exercised by the importer tests. None is a
candidate for `OutOfScope`; none is silently dropped, and none is deleted from
the catalog (D018: rows are not removed to raise the percentage).

**C. Unclaimed rows (0) — CE3 closed both.**

- `loss.meta.exotic-kind` — closed by D018 / CE3: gauge, sparkline, map and
  pivot grid are first-class IR kinds (designer, exporters, runtime HTML and
  PDF); Crystal blob fields lower to data-bound image nodes; Crystal map
  layers and OLAP cubes carry a `hostData` boundary, Crystal flash and RDL
  `CustomReportItem` a `foreignRuntime` boundary (see the per-construct rows in
  §4–§8). No `Open` state survives.
- `loss.group.options` — closed by D018 / CE3: `keepTogether`,
  `visibleGroupsPerPage`, `startNewPage`, `union`, `minHeightToStartNewPage`
  and `resetPageNumber` are first-class `groups[]` members executed by the
  positioned paginator and emitted by the exporters; the importers map the
  Crystal `GroupAreaFormat`, the Jasper group flags, the RDL tablix member
  flags and the DevExpress `GroupUnion`.

**D. Capability rows with a documented corpus note (0) - the chart empty shell
closed in CE6.**

- `loss.kind.chart` (the RDL + BIRT empty shells). The pinned samples carry
  empty `<Chart/>` shells (no type, no series, no model); D018 / CE6 lowers
  them to the **explicit empty chart** (`chart: { empty: true }`, D018): the
  node keeps the placement, the runtime draws the bare axes and warns
  `chart.empty`, and a typed `decode.chart-empty` diagnostic names the source
  gap - no coverage row, no invented definition. The closed-shape lowering is
  pinned by inline fixtures in `tests/rdl.rs`, `tests/birt.rs`,
  `tests/jrxml.rs`, `tests/crystal.rs` and `tests/mrt.rs`; the explicit empty
  chart is pinned by the RDL/BIRT corpus tests and the import smoke test.
  Stacked/3-D/dual-axis variants keep their rows everywhere.

**E. `flow` closures (2 rows) — closed, not negative.**

`loss.band.static` and `loss.band.detail-static`: the current mapping (a
static band becomes a static section; a nested data region becomes a nested
repeat) **is** the final behavior — WP2 retired the notes, no `Open` record
exists, and the corpus exercises the mapping with zero opens.

### Anti-regressions pinned by the review (§1's forbidden statuses)

- No geometry row and no ring-1/2 formula occurrence survives on the corpus.
- No `Open` disappears without the construct in the IR (capability) or a
  `decisions[]` record (resolve) - the gate fails on any `Open` row on the
  pinned corpus.
- No ring-2 hole is marked `OutOfScope`; the three `OutOfScope` rows are ring 3.
- No payload-in-file closure: a row closes only with the construct executed by
  designer, exporters and runtime.

### Doc drift found by the review (fixed in the same change)

- `IMPORT-SUPPORT.md` still mapped crystal/BIRT page numbers to
  `showPageNumbers` (WP6 retired the bool as an import destination) and labeled
  the `loss.geometry.multi-column` entries `decode` while §3 and the code close
  them with the WP3 columns mapping (the gutter/width drop reports when
  present).
- `FORMAT.md`'s import-convention bullets repeated the same stale
  `showPageNumbers` mapping (six spots), plus one typo.
- D014 (DECISIONS.md) wrote "one of two closed reasons" while the program — and
  D014's own ring-3 paragraph — has four.
- ARCHITECTURE/ROADMAP/extension README still said "Puck canvas-only" (D013
  replaced the canvas engine; the corresponding TODO item is closed).
- README (root) still advertised the retired lossy contract as the
  current one.

### §7 checklist (WP13)

1. **Falso verde**: a capability row counted closed while the corpus still
   emits its `Open` (the gate fails, counts pinned); a row counted covered by
   absence (`decode`/`open` rows stay in the denominator); an `OutOfScope`
   reason outside the four (catalog-integrity test fails).
2. **Golden**: `catalog_coverage_gate_is_exact_on_the_pinned_corpus` — the
   metric exact (68/3/65/49/16) and per-row exact (only the two documented
   notes may be non-zero); `catalog_tables_reference_only_section_3_rows` —
   every table id ∈ §3, every closure classified, every reason cited.
3. **Sink del §4 riusato**: nessuno — this WP adds tests and documentation
   only; the review re-checks the sink bans (no `payload-in-file`, no
   `OutOfScope-misuse`, no `str-lists`).
4. **Status vietato**: an `Open` that disappears without the construct in the
   IR; an `OutOfScope` on a ring-1/2 function; a capability row counted closed
   with `Open` occurrences on the corpus.
5. **Schema**: unchanged (`"0"`/`"1"`); no IR change.

## 22. CE3 status — variables, group options, exotic kinds (D018)

CE3 closes the three remaining non-decode rows. Every closure is the construct
in the IR **and** executed by the designer, the exporters and the runtime; the
corpus gate now flags only the chart empty-shell note.

### `loss.formula.variables` — closed

`variables[]` is a top-level additive registry (rpts-v2 §10.1,
[FORMAT.md](FORMAT.md) §Variables): id, name, a lowered Rhai `expr`, a closed
`scope` (`report`/`group`/`row`), an optional `initial` fallback and the
`resetOn` instance key. A usage lowers to `variable("id")` — the engine call,
never the inlined source text — and the runtime evaluates **every** definition
(used or not) per its instance, with dependency discovery and a cycle warning.
MRT `<Variables>` (including the previously dropped unused `Title`), Jasper
`<variable>` without `calculation` and RDL `<Variables>` import as definitions;
aggregate Jasper variables keep lowering into `totals[]`. The MRT corpus
fixtures now carry zero `Open` rows (the baseline lost the two documented
notes). Evidence: `tests/v2.rs` (variable validation), `rpt-runtime-core`
`tests/exprs.rs` (used/unused execution, dependency, cycle), `tests/mrt.rs`,
`tests/jrxml.rs`, `tests/rdl.rs`.

### `loss.group.options` — closed

`groups[]` gains `keepTogether`, `visibleGroupsPerPage`, `startNewPage`,
`union` (`none`/`withFirstDetail`/`onEveryPage`), `minHeightToStartNewPage` and
`resetPageNumber` (FORMAT.md §Groups). The positioned paginator implements each
option (instance extent measurement, per-page instance cap, page breaks,
header reprint, displayed-page reset); the exporters emit the static options as
target attributes/CSS and the host group walker applies them. Importers map the
Crystal `GroupAreaFormat` (keep-together, visible-groups-per-page,
repeat-header, area `newPageBefore`), the Jasper group flags
(`isStartNewPage`, `isResetPageNumber`, `minHeightToStartNewPage`,
`isReprintHeaderOnEachPage`), the RDL tablix member flags (`PageBreak`/
`BreakLocation`, `KeepTogether`, `RepeatOnNewPage`), the DevExpress
`GroupUnion`/`KeepTogether`/`StartNewPage`, the BIRT `repeatHeader`/
`pageBreakBefore` and the FastReport `RepeatOnEachPage`/`StartNewPage`. Unknown
union values fail the import loudly. Evidence: `rpt-runtime-core`
`tests/groups.rs` (page breaks, per-page cap, keep-together, union),
`rpt-export-core` `tests/groups.rs`, `tests/crystal.rs`, `tests/jrxml.rs`,
`tests/rdl.rs`, `tests/repx.rs`.

### `loss.meta.exotic-kind` — closed, per-kind disposition

| construct | disposition |
|---|---|
| gauge (MRT `Gauge`, REPX `XRGauge`, RDL `GaugePanel`) | **implemented**: `NodeKind::Gauge` + `gauge` def (kind, value path, min/max, bands) → designer, exporters (`rs-gauge`), runtime HTML SVG + PDF vector ops (`crates/rpt-runtime-core/src/gauge.rs`) |
| sparkline (MRT `Sparkline`, REPX `XRSparkline`) | **implemented**: `NodeKind::Sparkline` + `sparkline` def (category/value path, agg, markers) → designer, exporters (`rs-sparkline`), runtime HTML + PDF (`sparkline.rs`) |
| pivot grid (REPX `XRPivotGrid`) | **implemented**: multi-level `CrosstabDef.rowKeys`/`colKeys` (the single-level shape is unchanged); the REPX importer maps `RowArea`/`ColumnArea`/`DataArea` fields; runtime matrix + HTML/PDF execute the levels |
| map (MRT `Map`, RDL `Map`, Crystal `Map`) | **implemented as the host-data adapter**: `NodeKind::Map` + `map` def (feature collection, name/value/geometry paths) renders a GeoJSON choropleth in HTML + PDF; MRT maps lower their key/value columns. The geometry is host data by contract. RDL maps carry their spatial layers outside the report (`hostData`, OutOfScope row); the Crystal `Map` object is a decoder typed marker with no layer/region binding (`hostData`, OutOfScope row) — the IR map node is the adapter the host binds |
| blob field (Crystal `BlobField`) | **implemented**: a data-bound image node (`image.path`), resolved per row in HTML and embedded in PDF (`data-path:` adapter bridge) |
| flash (Crystal `Flash`) | **OutOfScope `foreignRuntime`**: SWF execution requires the Flash player |
| custom report item (RDL `CustomReportItem`) | **OutOfScope `foreignRuntime`**: rendered by a third-party control assembly |
| OLAP grid (Crystal `OlapGrid`) | **OutOfScope `hostData`**: the cube is host data; the decode model exposes a typed marker only |

No construct is carried without execution: an unimplemented shape fails the
import with a structured error (RDL gauge without a pointer, REPX pivot grid
outside one measure, …), never a placeholder or an `Open` row.

### Baseline

The CE3 metric moved from 54/65 to 57/65 closed (0 unclaimed, 1 documented
note at the time - the chart empty shell, closed in CE6, §25).

## 23. CE4 status — decode rows & typed diagnostics (D018)

CE4 closed the seven decode rows as capability rows. A decode decision is no
longer a coverage gap: it is either a typed `ImportDiagnostic` warning on
`ImportedProject::diagnostics` (an optional source value with a documented
default, a deduped style declaration) or an `ImportError`
(`{ code, sourceRef, message }`) that aborts the import and produces nothing.
The construct the row names is now the diagnostic channel itself, executed by
every importer and surfaced to the host; the rows stay in the catalog and the
denominator (68 rows, 65 in scope). The channel and its code list are
documented in [IMPORTS.md](IMPORTS.md) §Decode diagnostics; the gate is
`crates/rpt-import-core/tests/fidelity.rs` (zero `Open` on the pinned corpus,
D018 / CE6).

### Per-row disposition

- `loss.decode.stage` — **implemented**: the MRT JSON serialization is a
  supported decode path (the source's own `ReportUnit` is carried through
  instead of an injected centimeters default), and the crystal reader notes
  become `decode.stage` warnings.
- `loss.decode.validation` — **typed error** `import.validation`: a produced
  document that fails `rpt_core::v2::validate` aborts the import; the caller
  receives nothing to write (`v2build::finish`).
- `loss.decode.fallback` — **split**: optional values with a documented format
  default are `decode.page-default` / `decode.unit-default` warnings; a
  present-but-unparseable value is `decode.value-unparseable`, a value outside
  a closed set is `decode.value-unsupported`, an unknown construct is
  `decode.construct-unknown`, a missing required sub-element/expression is
  `decode.construct-incomplete`, a dangling source reference is
  `decode.reference-unknown`, an external library reference is
  `import.external-library` — every error aborts the import.
- `loss.decode.no-body` — **typed error** `import.no-body`: the required body
  element (`Body`/`body`/`ReportPage`/`Pages`/`Bands`) is absent.
- `loss.meta.empty-body` — **typed error** `import.empty-body`: the body
  element exists but mapped no content; a nested subreport with no body keeps
  the `loss.kind.subreport` inlining decision.
- `loss.decode.provenance` — **implemented**: nested subreport ledger entries
  keep their `catalogId`/`status` under a `subreport 'X': ` prefixed
  `sourceRef`, and the nested typed diagnostics adopt under the same prefix
  (`LossLedger::adopt`/`adopt_diagnostics`).
- `loss.style.refs` — **implemented**: duplicate declarations dedupe to the
  first (`style.duplicate` warning); a cyclic parent chain is `style.cycle`, a
  dangling parent `style.parent-unknown`, an undeclared element style
  `style.reference-unknown` (errors) — except when the source declares an
  external style provider (jrxml `<template>`, BIRT `<theme>`), where the
  reference is a `style.external` warning.

### Baseline

The CE4 metric moved from 57/65 to 64/65 closed (0 decode rows, 0 unclaimed,
1 documented note at the time - the chart empty shell, closed in CE6, §25). The
catalog stays 68 rows: 3 `OutOfScope` + 65 in the denominator - no row is
deleted.

Evidence: `crates/rpt-import-core/tests/{birt,frx,jrxml,mrt,rdl,repx,crystal}.rs`
(the malformed-source error codes, the typed warnings, the style resolution and
the nested provenance), `tests/fidelity.rs` (the corpus gate), `lib.rs` (the
`ImportError`/`ImportDiagnostic` contract and the ledger unit tests),
`v2build.rs` (`import.validation`).

## 25. CE6 status - final purge and zero gates (D018)

CE6 closed the program. The retired doctrine vocabulary has zero occurrences in
`AGENTS.md`, `README.md`, `docs/`, `crates/`, `extension/src`,
`extension/webview/src`, `extension/scripts`, `extension/runtime` and the JSON
schemas; `extension/scripts/test-doctrine.mjs` fails on any new occurrence (the
`docs/doctrine-baseline.json` ratchet is deleted). `docs/coverage-baseline.json`
is deleted too: `crates/rpt-import-core/tests/fidelity.rs` requires **zero**
`Open` rows on the pinned corpus (seven samples + the code-built crystal
fixture).

**The chart empty shells.** The last two `Open` occurrences were the RDL
`<Chart Name="QtyChart"/>` and the BIRT `QtyChart` extended item: the sources
declare a chart placement with no definition (no type, no series, no model).
They now lower to the **explicit empty chart** (`chart: { empty: true }`, a
first-class IR state, `docs/FORMAT.md` §Chart): the node keeps the placement,
the runtime draws the bare axes and warns `chart.empty`, and the importer emits
a typed `decode.chart-empty` diagnostic naming the source gap. No catalog row
is deleted or reclassified; the same lowering exists for the Crystal, JRXML,
MRT and REPX importers (an element with no chart content), while a *partial*
definition or a shape outside the closed set keeps its `Open` row.

**Final metric.** 68 catalog rows; 3 `OutOfScope`; denominator 65; **65
`Closed`**; 0 `Open`; 0 decode cells; 0 unclaimed; 0 documented notes. The four
`OutOfScope` reasons and their audit (§21 A) are unchanged.

## 26. PR2 status — rich text paragraphs and inline fields (D018)

The real Crystal corpus (119 reports, local, not committed) exposed 260
`loss.kind.rich-text` rows after PR1: 121 paragraph line spacing, 81 embedded
field references, 58 paragraph indent. PR2 closed all three by extending the
run shape instead of flattening:

- **Inline dynamic runs.** `runs[]` entries carry `fieldPath` xor `expr`
  (literal xor dynamic, no fallback). The runtime HTML and PDF resolve the
  value in the run's slot with the field/expr binding rules; the designer
  preview resolves the same way; the four exporters emit the target's engine
  call keyed by `<textNodeId>#<runIndex>` (`rs-run` / `Model.Runs` / `runs`).
- **Paragraph metrics.** `runs[].paragraph` (the first run after a `"\n"`)
  carries `lineSpacing` (`multiple` or `exact` mm) and `indent`
  (`left`/`right`/`firstLine`, signed first line). HTML uses
  `line-height`/margins/`text-indent` on block `<span class="rs-paragraph">`
  wrappers; the PDF layout wraps each paragraph with its own width and line
  pitch; documents without paragraph attributes keep the historical `<br>`
  flow byte for byte.
- **The Crystal run grammar is closed.** `RunStyle` also carries `strike` and
  `letterSpacing` (mm), so the two character-spacing rows the corpus exposes
  through field runs execute too. `note_paragraph_attributes` and the
  flatten path are gone.
- **Metric.** `loss.kind.rich-text: 0` on the real corpus (260 → 0); 115/119
  reports import and validate (the four legitimate failures are unchanged).
  The pinned corpus still emits zero `Open` rows. No catalog row was deleted.
  Neutral fixtures: `crates/rpt-import-core/tests/crystal.rs`
  (`rich_text_paragraphs_carry_spacing_indents_and_inline_fields`,
  `text_embedded_fields_stay_in_one_rich_node`),
  `crates/rpt-runtime-core/tests/render.rs`, `tests/pdf.rs` and
  `crates/rpt-export-core/tests/rich_text.rs`.

## 27. PR3 status — layout behavior tokens (D018)

The real Crystal corpus (119 reports, local, not committed) exposed 49 rows
outside the closed style struct after PR2: 45 `loss.style.map` `canGrow`, 2
`textRotation`, 1 `hasDropShadow` and 1 `loss.geometry.shapes` rounded box. PR3
closed all four by extending the closed style struct instead of flattening:

- **`canGrow`.** A positioned text/field leaf grows to its measured content
  height (the same AFM wrap/paragraph metrics the PDF painter uses, so HTML and
  PDF agree), an image to its intrinsic aspect height at the frame width, a
  container to its children's extent. The growth extends the enclosing body
  box, repeat row or group band; the following siblings/rows shift and the
  paginator breaks on the grown height. The designer and exporters carry the
  token (`height: auto` for leaves; the static container extent is
  materialized).
- **`textRotation`.** A closed quarter-turn set (`0|90|180|270`) on text/field
  leaves: HTML rotates the swapped content box, the PDF applies the same text
  matrix; the importer maps Crystal `TextRotationAngle` (`Rotate90`/`Rotate270`
  and an in-set `Other` value) and keeps an out-of-set angle `Open`.
- **`dropShadow`.** The documented preset (1.5 mm offset, no blur, 35% black):
  HTML `box-shadow`, PDF a translucent rounded fill behind the box.
- **`cornerRadius`.** A square radius in mm: HTML `border-radius`, PDF a
  rounded rectangle path (fill and per-side strokes). The Crystal box corner
  ellipse lowers when square; an elliptical pair keeps its `Open` row with the
  payload.
- **Metric.** `loss.style.map: 0` and `loss.geometry.shapes: 0` on the real
  corpus; the remaining 72 `Open` rows belong to PR4 (formats/formulas) and PR5
  (group periods/conditional styles). 115/119 reports import and validate (the
  four legitimate failures are unchanged). The pinned corpus still emits zero
  `Open` rows. No catalog row was deleted. Neutral fixtures:
  `crates/rpt-import-core/tests/crystal.rs`
  (`layout_behavior_tokens_lower_into_the_closed_style_struct`),
  `crates/rpt-import-core/tests/fidelity.rs` (Rotated1/Grow1/Shadow1/Box1),
  `crates/rpt-runtime-core/tests/render.rs` and `tests/pdf.rs`
  (`layout_behavior_tokens_render_in_positioned_html` / `..._in_the_pdf`) and
  `crates/rpt-export-core/tests/layout_tokens.rs`.

## 28. PR4 status — formula and format remainder (D018)

The real Crystal corpus exposed 39 `loss.formula.text-first-field` and 28
`loss.format.patterns` rows after PR3. PR4 closed both families by executing the
constructs through one shared formatter:

- **One formatter.** `rpt_core::format` owns the closed grammar's rendering
  (`format_number`, `format_date`, `format_boolean`, `format_value`,
  `apply_format`). The runtime re-exports it; the expression engine registers
  `format_value`; the designer's `renderIr.ts` mirrors it; the exporters keep
  emitting the engine call. No second date/number implementation remains in
  Rust.
- **`ToText`/`CStr` patterns.** A literal pattern lowers to
  `format_value(value, "pattern")` and validates at import time. The value
  dispatches by its own type (date string → date, number → number, boolean →
  boolean). The numeric `ToText(value, decimals[, thousandsSeparator])` form
  composes `0` / `0.00` / `#,##0.00`; Crystal's lone `#` placeholder lowers to
  `0`. A non-literal pattern or a pattern outside the grammar keeps its `Open`
  row.
- **Numeric presentation flags.** `FieldFormat` gains optional
  `suppressIfZero` (zero magnitude → empty string) and `reverseSign` (the
  displayed sign flips; zero stays zero), carried through v1/v2, the runtime,
  the designer and the exporter bridge. `oneCurrencySymbolPerPage` stays `Open`
  (page-scoped); `TrailingMinus` and a zero-value string without suppression
  keep their rows.
- **Weekday and negative formats.** The date grammar gains `dddd`/`ddd`
  (full/abbreviated English weekday) and the number grammar gains a
  `;negative` section; a `(…)` section is bracketed. Crystal `Bracketed` lowers
  to it, and the stored weekday element/position/enclosure/separator compose
  the weekday token with its literals.
- **Statement formulas inline as blocks.** A referenced statement-based
  formula lowers to a Rhai block expression (its final statement is the value),
  and the expression-depth ceiling is Rhai's default 64 so real-world nested
  formula references compile. `Date(value)` (one argument) lowers to
  `c_date(value)`.
- **Metric.** `loss.formula.text-first-field: 0` (39 → 0) and
  `loss.format.patterns: 0` (28 → 0) on the real corpus; the remaining 5 `Open`
  rows at that point were PR5 (`loss.group.key` 3, `loss.style.conditional` 2),
  closed in §29. 115/119
  reports import and validate (the four legitimate failures are unchanged).
  The pinned corpus still emits zero `Open` rows. No catalog row was deleted.
  Neutral fixtures: `crates/rpt-core/src/format.rs`,
  `crates/rpt-expr/src/lib.rs`, `crates/rpt-import-core/tests/expr.rs`
  (`to_text_with_a_pattern_lowers_to_format_value`,
  `to_text_numeric_decimals_and_lone_hash_forms_lower`,
  `date_one_argument_conversion_lowers`),
  `crates/rpt-import-core/tests/crystal.rs`
  (`numeric_presentation_flags_and_bracketed_negative_lower`,
  `weekday_date_format_lowers_to_tokens`),
  `crates/rpt-runtime-core/tests/render.rs`
  (`number_format_negative_section_and_flags_render`,
  `date_format_weekday_token_renders`) and
  `extension/scripts/test-formatMirror.cjs`.

## 29. PR5 status — group periods and conditional styles (D018)

The real Crystal corpus still exposed 3 `loss.group.key` and 2
`loss.style.conditional` rows after PR4. PR5 closes both families by adding two
closed IR constructs and executing them end to end:

- **`GroupDef.period` — closed.** The closed set `day | week | month | quarter |
  year` (the Crystal `DateCondition` vocabulary subset) buckets the group key to
  its period start before sorting/breaking: week starts **Sunday** (Crystal's
  default first day of week), quarter starts Jan/Apr/Jul/Oct 1, and dates are
  **timezone-free** ISO (`YYYY-MM-DD`, optionally followed by a time; only the
  date component is read). The positioned paginator buckets in `positioned.rs`;
  the exporter group resolution carries the period and emits
  `data-group-period`; the designer's data view mirrors the bucket function in
  `renderIr.ts`. A period group on a non-date source field fails the import with
  `import.group-period` (never a guessed bucket); a non-date runtime value keeps
  the raw key and warns `group.period`.
- **Group-only repeat — structural case closed.** A report with group bands but
  no detail band now lowers to a repeat with an **empty child list** whose
  groups/bands still execute (the paginator, exporters and designer all run that
  shape: the row stride is 0 and the headers/footers print at every key change).
  The former `group lowered but the report has no detail repeat; dropped` row is
  gone; nothing is dropped silently.
- **`styleWhen` — closed.** The node model gains the ordered
  `{condition, style}` list (same Rhai condition grammar as `hideWhen`). The
  first truthy rule overlays its style on `styleHints` in runtime HTML and PDF,
  the designer data view and the exporters (the engine call is appended to the
  `style` attribute: `rs-style-when`, `Model.StyleWhen`, `styleWhen`). A failed
  rule warns `styleWhen.failed` and the next rule is tried; a source formula
  that does not lower keeps its row and the base style applies. Crystal
  `Display_String` lowers to the field value expression; `Back_Color`,
  `Section_Back_Color`, `Background_Color`, `Font_Color` and `Fore_Color` lower
  when their formula is the closed literal-color shape (`crNoColor`, a `cr*`
  constant, `Color(r,g,b)`, or an `IF … THEN … ELSE` over two of those);
  `Fore_Color` only paints existing borders. `Graphic_Location` on a picture
  (and the decoded `location_formula`) is the documented **data-less placement**
  (docs/LOSS-MAP.md §19): the placement stays, static bytes are ignored, the
  runtime renders the empty box + warning, and no `loss.kind.image` row is
  emitted.
- **Metric.** `loss.group.key: 0` (3 → 0), `loss.style.conditional: 0`
  (2 → 0) and **`open=0`** on the real corpus; 115/119 reports import and
  validate (the four legitimate failures are unchanged). The three
  `loss.kind.image` rows that PR5's first pass surfaced for
  `Graphic_Location` pictures are closed by the documented data-less placement
  rule (the picture keeps its placement with no static asset; the runtime warns
  and draws the empty box). The pinned corpus still emits zero `Open` rows and
  the exact gate metric is unchanged (68 catalog rows / 3 `OutOfScope` /
  65 closed). No catalog row was deleted.
- **Fixtures and tests.** Pinned neutral fixture
  `samples/periods/report.rpts` (+ `sample-data.json`): month/quarter grouping
  and a first-match conditional color rule.
  `crates/rpt-runtime-core/tests/periods_styles.rs` pins the bucket order, the
  first-match style in HTML and PDF, the failed-rule fallback and the non-date
  warning; `crates/rpt-import-core/tests/crystal.rs` pins the period lowering,
  the group-only repeat, the non-date import error, the color rule, the
  `Display_String` value expression, the unmapped-formula row and the
  graphic-location data-less placement (no `loss.kind.image` row);
  `crates/rpt-core/src/v2/types.rs` pins the bucket arithmetic and the style
  overlay. Designer mirror: `extension/scripts/test-periodsStyles.cjs`.
