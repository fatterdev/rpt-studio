# LOSS-MAP — closed construct catalog (D014, WP0)

> **Status:** WP0 deliverable (D014).
> The lossy-but-honest contract is withdrawn. This table maps every import-side
> construct to the capability that closes it, the sink it falsely looks closed by
> today, or one of the four closed `OutOfScope` reasons.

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
  occurrences on the pinned corpus (see `tests/fidelity.rs` baseline).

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
| `decode` | — | honest decode fallback/diagnostic: entry carries `message`, no payload; per §3.3 the occurrence stays in the denominator whenever a corpus fixture triggers it |
| `OutOfScope` | — | one of the four closed reasons, cited inline |
| `open` | — | no planned capability yet; must remain visible in ledger and metric until a WP claims it |

## 3. Construct families

| catalogId | category | closure |
|---|---|---|
| `loss.decode.stage` | decode | decode |
| `loss.decode.validation` | decode | decode |
| `loss.decode.fallback` | decode | decode |
| `loss.decode.no-body` | decode | decode (hard failure candidate; see row notes) |
| `loss.decode.provenance` | decode | decode (re-emit as `LossEntry` with prefixed `sourceRef`) |
| `loss.meta.empty-body` | meta | decode |
| `loss.meta.designer-panel` | meta | WP1 (losses live in the `.rpts`; the designer reads them) |
| `loss.meta.exotic-kind` | meta | open (must stay visible; no OutOfScope reason applies) |
| `loss.geometry.positions` | geometry | frame (WP3) |
| `loss.geometry.page-snap` | geometry | frame (WP3: preset only within 0.5 mm, else exact mm) |
| `loss.geometry.multi-column` | geometry | frame (WP3: paginator interprets `pageSetup.columns`) |
| `loss.geometry.shapes` | geometry | frame (WP3: line/rect/ellipse as bordered frames; WP12 lowers the crystal line/box corpus fixture — the other importers' shape constructs stay `Open` until mapped) |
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
| `loss.group.key` | group | groups (WP8: plain field-value keys lower; period/hierarchical grouping and expression keys stay `Open` with the payload) |
| `loss.group.sort` | group | groups (WP8: `sortDir` asc/desc/none maps; Top-N and unmapped directions stay `Open` with the payload) |
| `loss.group.options` | group | open (pagination options outside the lowered shape — keep-together, visible-groups-per-page, GroupUnion variants, start-new-page flags — stay visible, never silent) |
| `loss.filter.expression` | formula | rhai (WP11: the record selection/band filter lowers into `repeat.filter` - truthy keeps the row; a formula that does not lower keeps its `Open` row with the payload and the repeat renders the full collection) |
| `loss.formula.compound` | formula | rhai (WP5: lowered to `node.data.expr`, closed) |
| `loss.formula.fieldless` | formula | rhai (WP5: lowered to `node.data.expr`, closed) |
| `loss.formula.variables` | formula | rhai (WP5: usages inline/lower; aggregate `calculation` splits to `total`, WP4) |
| `loss.formula.print-state` | formula | rhai (WP5 print-state/print-time cursor aliases, closed) |
| `loss.formula.text-first-field` | formula | rhai (WP5: sink `first-field` dead — the whole formula lowers) |
| `loss.total.summary` | formula | total (WP4) |
| `loss.total.definitions` | formula | total (WP4) |
| `loss.total.fieldless` | formula | total (WP4: row-count totals) |
| `loss.style.conditional` | style | style (WP6) + rhai for the rule expressions (WP5/WP7) |
| `loss.cond.suppress` | conditional | rhai (WP7 visibility/suppression — closed on the corpus) |
| `loss.cond.other-operator` | conditional | rhai (WP7: `ConditionOperator::Other` is not an import destination - importers emit `hideWhen` guards, never `condition` operators) |
| `loss.style.map` | style | style (WP6 struct; unknown keys become `Open`) |
| `loss.style.refs` | style | decode (dedupe is final; dangling refs stay honest fallbacks) |
| `loss.style.templates` | style | style (WP6 style-template merge) |
| `loss.font.pdf` | style | OutOfScope `fontLicense` (D011) |
| `loss.format.patterns` | formatting | format (WP6 golden token test) |
| `loss.format.field-types` | formatting | format (WP6 typed fields) |
| `loss.format.dup-fields` | meta | decode (dedupe is final) |
| `loss.format.page-numbers` | page-number | template (WP6 `{page}`/`{pages}`; body tokens render via runtime cursor) |
| `loss.format.page-numbers-bool` | page-number | template (WP6; sink `bool-page-numbers` dies) |
| `loss.param.defaults` | parameter | param (WP6) |
| `loss.param.types` | parameter | param (WP6) |
| `loss.param.builtin` | parameter | decode (framework-injected; faithful skip) |
| `loss.param.cascading` | parameter | param (WP6 `multi`; cascading prompts stay `Open`) |
| `loss.param.inference` | parameter | decode (usage-derived catalog entry is the closure) |
| `loss.data.connections` | data-source | OutOfScope `hostData` (D010): execution stays with the host; the declared query/command text rides inert in `dataSources[]` (rpts-v2 §9) |
| `loss.data.inference` | data-source | decode (collection inference documented; stays honest) |
| `loss.data.relations` | data-source | decode (IR field paths are flat) |
| `loss.data.resources` | image | kind (WP9/WP18: image resources become self-contained `image.source` data URIs; non-image resources stay `Open`) |
| `loss.kind.image` | image | kind (WP9/WP18 `NodeKind::Image` + `image.source`: payloads carrying bytes lower into self-contained `data:` URIs, placements without bytes render the honest empty box, non-image payloads keep their `Open` row) |
| `loss.kind.chart` | chart | kind (WP10: the closed bar/line/pie shape lowers to `NodeKind::Chart` - one plain category path and one plain value series per series, the aggregate from the series `Summary` or sum; empty shells, stacked/3-D/dual-axis/radar variants, multi-series pies and non-field axes keep the honest `Open` row with the source as payload) |
| `loss.kind.crosstab` | crosstab | kind (WP10: the closed 1×1×1 discrete shape lowers to `NodeKind::Crosstab` — grand-total levels drive the optional totals flags, the grand-total suppress flags honored; `showGrid` + empty-row/column suppression close into the def; the un-executed grid options keep ONE consolidated honest row naming every option; multi-level/period/formula dimensions, ambiguous measures and `Count` keep the `Open` row with the source refs as payload; OLAP grids stay `Open`) |
| `loss.kind.table` | table | kind (WP9) |
| `loss.kind.table-cell` | table | kind (WP9 cell content/corner cells) |
| `loss.kind.rich-text` | rich-text | kind (WP9 `runs[]`: literal run trees lower; runs outside the closed grammar — strikethrough, character spacing, indents, line spacing, HTML text — stay `Open`) |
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
| 45 | `loss.decode.stage` | decoder-stage notes forwarded verbatim | str-lists | decode |
| 95 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 112 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 192 | `loss.group.bands` | `groupHeader`/`groupFooter` bands dropped | str-lists | groups (WP8) |
| 199 | `loss.band.unmapped` | any other area kind dropped (`AreaSectionKind::Other`) | str-lists | frame |
| 205 | `loss.group.key` | group condition field dropped | str-lists | groups (WP8: plain keys lower; period/hierarchical stay Open) |
| 252 | `loss.cond.suppress` | conditional suppression formula ignored | str-lists | rhai |
| 289 | `loss.geometry.shapes` | box / line objects dropped | str-lists | frame (WP12: the crystal line/box lowers to a bordered text frame — horizontal line = top border, vertical = left border, box = four sides; the corpus fixture carries no row. Other importers keep their rows until mapped) |
| 289 | `loss.kind.image` | picture object dropped | str-lists | kind (WP9: the OLE payload joins `assets[]` hash-keyed, `to_bmp` reconstructs bare DIBs; empty payload = placement without data; crop and graphic-location formulas keep their rows) |
| 749 | `loss.kind.chart` | chart object outside the closed shape dropped (graph shape outside bar/line/pie/doughnut, multi-field or formula category/value, ambiguous measure, `Count` operation) | str-lists | kind (WP10: the closed shape lowers at the dispatch (`crystal.rs:749` → `chart_node` 1005) - one plain category field, one plain value field and the summary definition attributed like a cross-tab measure; the source shape never widens silently) |
| 741 | `loss.kind.crosstab` | cross-tab outside the closed shape dropped (multi-level/period/formula dimensions, ambiguous measures, `Count`; OLAP grids); the un-executed grid options keep ONE consolidated row per cross-tab (cell margins, keep-columns, repeat labels, suppressed labels, region formats) | str-lists | kind (WP10: the closed 1×1×1 discrete shape lowers at the dispatch (crystal.rs:741 → `crosstab_node` 810) — grand-total levels → totals flags with the suppress flags honored, `showGrid` + empty-row/column suppression close into the def, un-executed grid options consolidate into one row; everything else keeps the honest `Open` row with the source refs as payload) |
| 289 | `loss.meta.exotic-kind` | map / flash / blob field dropped | str-lists | open |
| 309 | `loss.decode.fallback` | field object with empty data source | str-lists | decode |
| 320 | `loss.total.summary` | summary mapped to a plain field | str-lists | total |
| 347 | `loss.formula.print-state` | special field (Print Date, Report Title, …) dropped in body | str-lists | rhai |
| 368 | `loss.kind.rich-text` | rich text flattened to text/field nodes | str-lists | kind (WP9: literal run trees lower to `runs[]`; field-ref objects and runs outside the closed grammar keep their rows) |
| 444 | `loss.formula.print-state` | special-field run inside a text object dropped | str-lists | rhai |
| 2285 | `loss.kind.subreport` | subreport nesting limit → placeholder | str-lists | kind |
| 2301 | `loss.kind.subreport` | subreport definition not found → placeholder | str-lists | kind |
| 2323 | `loss.kind.subreport` | subreport without body → not inlined | str-lists | kind |
| 2410 | `loss.decode.provenance` | nested ledger entries adopted with provenance (keep their `catalogId`, prefixed `sourceRef`, fresh `occurrenceId`) | str-lists | decode |
| 539 | `loss.decode.fallback` | nested running header/footer not inlined | str-lists | decode |
| 543 | `loss.kind.subreport` | subreport inlined as section — the mapping is final (FORMAT.md subreport convention), the informational note is retired | str-lists | flow |
| 587 | `loss.band.page-mixed` | page header/footer band mapped to body section | str-lists | frame |
| 617 | `loss.formula.print-state` | special field dropped from page band | str-lists | rhai |
| 627 | `loss.decode.fallback` | field object with empty data source in page band | str-lists | decode |
| 644 | `loss.band.page-joined` | multiple page-band objects joined into one template | str-lists | frame |
| 673 | `loss.formula.print-state` | special-field run in page band dropped | str-lists | rhai |
| 720 | `loss.data.inference` | no data table → placeholder collection `data` | str-lists | decode |
| 726 | `loss.data.inference` | collection inferred from first table (no detail refs) | str-lists | decode |
| 1172 | `loss.kind.subreport` | `Subreport.links` parameter linking: unwirnable links (no resolvable parameter name — permanent: the model exposes no parameter index to fall back on; running-total / SQL main side; a `{@formula}` main side whose body does not lower) | str-lists | kind (WP10: resolvable links lower — the nested `{?param}` references read the parent field (or the parent formula's inlined script, C-corrective) at every lowering site (field objects, text runs, formula bodies), the linked parameter's prompt definition never reaches the merged catalog; duplicate links on one parameter resolve first-wins, the second stays ignored (permanent convention); the subreport-side join column rides the record selection, which stays with the host data) |
| 872 | `loss.format.field-types` | database field type unmapped → string | str-lists | format |
| 953 | `loss.format.field-types` | unknown-kind field type unmapped → string | str-lists | format |
| 996 | `loss.format.field-types` | usage-referenced field type unmapped → string | str-lists | format |
| 998 | `loss.param.inference` | field added from usage | str-lists | decode |
| 1822 | `loss.filter.expression` | record selection formula does not lower to Rhai (ring-3 constructs go `loss.kind.foreign`) | str-lists | rhai (WP11: `DataDefinition.record_selection` lowers into the detail repeat's `filter` — `crystal.rs:495`; the no-detail case keeps an honest row; the password/connection test pins that `Password=`/`Pwd=` never reach the `.rpts` or the ledger) |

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
| 358–422 | `loss.kind.rich-text` | run colors and per-paragraph layout dropped | kind | WP9: run colors lower through the closed `RunStyle` (`color`/`size`); strikethrough, character spacing, paragraph indent and line spacing keep honest `Open` rows |
| 848–989 | `loss.data.connections` | SQL command text, connections, joins never read | OutOfScope `hostData` |

## 5. RDL / SSRS (`rdl.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 115 | `loss.decode.no-body` | no `<Body>` element | str-lists | decode |
| 152 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 168 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 184 | `loss.data.connections` | `DataSources/DataSource` connections dropped | str-lists | OutOfScope `hostData` |
| 192 | `loss.kind.image` | embedded images dropped | str-lists | kind (WP9: `EmbeddedImages` payloads join `assets[]`; non-image/undecodable payloads keep their `Open` row) |
| 196 | `loss.kind.foreign` | `<Code>` custom code dropped | str-lists | OutOfScope `foreignRuntime` |
| 199 | `loss.kind.foreign` | `<CodeModules>` assembly references dropped | str-lists | OutOfScope `foreignRuntime` |
| 202 | `loss.kind.foreign` | `<Classes>` custom class instances dropped | str-lists | OutOfScope `foreignRuntime` |
| 205 | `loss.formula.variables` | `<Variables>` report variables dropped | str-lists | rhai |
| 223 | `loss.geometry.extra-pages` | extra `ReportSections/ReportSection` dropped | str-lists | frame |
| 234 | `loss.decode.fallback` | no `<Page>` element; A4 default | str-lists | decode |
| 245 | `loss.decode.fallback` | `PageWidth` unparseable; 210 mm | str-lists | decode |
| 251 | `loss.decode.fallback` | `PageHeight` unparseable; 297 mm | str-lists | decode |
| 264 | `loss.decode.fallback` | `PageMargins/{Top,Right,Bottom,Left}` unparseable; 0 | str-lists | decode |
| 444 | `loss.format.field-types` | field `TypeName` unmapped → string | str-lists | format |
| 450 | `loss.format.dup-fields` | field declared in more than one dataset | str-lists | decode |
| 457 | `loss.format.field-types` | fields without `TypeName` → string | str-lists | format |
| 462 | `loss.data.connections` | dataset query commands dropped | str-lists | OutOfScope `hostData` |
| 498 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind (C-corrective: the same-file `Page` target reads before `ReportFile` — the honest name for a same-file page reference; the page→band mapping needs a real sample, external-permanent) |
| 1124 | `loss.kind.chart` | `Chart` outside the closed shape / `GaugePanel` / `Map` dropped | str-lists | kind (WP10: the closed shape lowers at the dispatch (`rdl.rs:1124` → `chart_item` 885) - `<Type>`/`<ChartType>` bar/column/line/pie/doughnut, one plain category group field and one aggregate series value per `<ChartSeries>`; an empty shell, a stacked/3-D variant or a multi-series pie keeps the honest `Open` row with the payload) |
| 1124 | `loss.kind.image` | `Image` dropped | str-lists | kind (WP9: image node; `Source=Embedded` resolves through the embedded-image registry, `External`/`Database` are placements without data) |
| 1124 | `loss.geometry.shapes` | `Line` dropped | str-lists | frame |
| 1124 | `loss.meta.exotic-kind` | `CustomReportItem` dropped | str-lists | open |
| 517 | `loss.decode.fallback` | unrecognized report item dropped | str-lists | decode |
| 537 | `loss.cond.suppress` | `Visibility/Hidden` expression ignored | str-lists | rhai |
| 552 | `loss.kind.rich-text` | rich-text textboxes flattened | str-lists | kind (WP9: literal paragraph runs lower to `runs[]` with the closed grammar and `"\n"` breaks; expression runs keep the flatten + row) |
| 601 | `loss.format.page-numbers` | `Globals!PageNumber`/`TotalPages` in body dropped | str-lists | template |
| 644 | `loss.param.inference` | undeclared parameter added from usage | str-lists | decode |
| 656 | `loss.formula.print-state` | `Globals!{other}` (ExecutionTime, UserID) dropped | str-lists | rhai |
| 665 | `loss.formula.fieldless` | expression with no field ref dropped | str-lists | rhai |
| 672 | `loss.total.summary` | single-field aggregate approximated as field | str-lists | total |
| 677 | `loss.formula.compound` | multi-field expression dropped | str-lists | rhai |
| 686 | `loss.param.inference` | field added from usage | str-lists | decode |
| 707 | `loss.kind.table-cell` | tablix corner cells dropped | str-lists | kind |
| 711 | `loss.decode.fallback` | tablix without body cells dropped | str-lists | decode |
| 744 | `loss.band.detail-static` | static-only tablix mapped to static content | str-lists | flow |
| 782 | `loss.band.detail-static` | nested data region → nested repeat (mapping note) | str-lists | flow |
| 788 | `loss.kind.table-cell` | non-text cell content dropped | str-lists | kind |
| 801 | `loss.group.key` | tablix row/column group dropped | str-lists | groups (WP8: row-hierarchy keys lower, column groups stay Open) |
| 824 | `loss.data.inference` | tablix references undeclared dataset | str-lists | decode |
| 831 | `loss.data.inference` | tablix has no `DataSetName`; first dataset used | str-lists | decode |
| 836 | `loss.data.inference` | no datasets; placeholder collection `data` | str-lists | decode |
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
| 213 | `loss.filter.expression` | `<filterExpression>` does not lower to Rhai | str-lists | rhai (WP11: the Java-dialect expression lowers into the detail repeat's `filter` — `jrxml.rs:318`; a lowered filter with no detail repeat keeps an honest row) |
| 217 | `loss.kind.table-cell` | `<dataset>` component dataset declarations dropped | str-lists | kind |
| 222 | `loss.geometry.multi-column` | `columnCount` approximated to single flow | str-lists | frame |
| 228 | `loss.geometry.page-breaks` | `isTitleNewPage`/`isSummaryNewPage` dropped | str-lists | frame |
| 254 | `loss.param.types` | parameter class unmapped → string | str-lists | param |
| 265 | `loss.param.builtin` | built-in parameters skipped | str-lists | decode |
| 270 | `loss.param.defaults` | `defaultValueExpression` dropped | str-lists | param |
| 287 | `loss.format.field-types` | field class unmapped → string | str-lists | format |
| 292 | `loss.format.dup-fields` | duplicate `<field>` declaration | str-lists | decode |
| 321 | `loss.formula.variables` | `<variable>` declarations dropped | str-lists | rhai |
| 332 | `loss.data.connections` | `<queryString>` dropped | str-lists | OutOfScope `hostData` |
| 334 | `loss.data.inference` | collection inferred from FROM clause | str-lists | decode |
| 351 | `loss.style.conditional` | `<conditionalStyle>` ignored | str-lists | style |
| 362 | `loss.style.refs` | duplicate `<style>` declaration | str-lists | decode |
| 393 | `loss.style.refs` | style parent chain cycle | str-lists | decode |
| 399 | `loss.style.refs` | dangling style parent | str-lists | decode |
| 444 | `loss.style.refs` | undeclared style reference ignored | str-lists | decode |
| 456 | `loss.kind.rich-text` | markup text treated as plain text | str-lists | kind |
| 469 | `loss.font.pdf` | PDF font attributes dropped | str-lists | OutOfScope `fontLicense` |
| 542 | `loss.format.patterns` | `pattern` / `<patternExpression>` dropped | str-lists | format |
| 555 | `loss.geometry.positions` | absolute element positions flattened | str-lists | frame |
| 565 | `loss.cond.suppress` | `printWhenExpression` ignored | str-lists | rhai |
| 592 | `loss.kind.image` | `<image>` dropped | str-lists | kind (WP9: image node; `data:image/…;base64` expressions decode into `assets[]`, classpath/URL expressions are placements without data) |
| 597 | `loss.geometry.shapes` | `<line>`/`<rectangle>`/`<ellipse>` dropped | str-lists | frame |
| 602 | `loss.geometry.page-breaks` | `<break>` dropped | str-lists | frame |
| 1025 | `loss.kind.chart` | `<chart>`/`<componentElement>` outside the closed shape dropped | str-lists | kind (WP10: `<barChart>`/`<lineChart>`/`<pieChart>` lower at the dispatch (`jrxml.rs:1025` → `chart_element` 1397) when the dataset reads one plain category and one plain value field; dynamic series keys, compounds, other chart kinds and the component wrapper keep the honest `Open` row) |
| 1026 | `loss.kind.crosstab` | `<crosstab>` dropped (the Jasper pivot tree — row/column groups with buckets, headers, measures — is outside the closed 1×1×1 shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the JRXML crosstab keeps its `Open` row, split off the chart call-site) |
| 611 | `loss.decode.fallback` | unsupported band element dropped | str-lists | decode |
| 649 | `loss.decode.fallback` | textField without expression dropped | str-lists | decode |
| 679 | `loss.format.page-numbers` | `$V{PAGE_NUMBER}` in body dropped | str-lists | template |
| 713 | `loss.kind.subreport` | external subreport → placeholder | str-lists | kind |
| 730 | `loss.decode.fallback` | empty expression dropped | str-lists | decode |
| 743 | `loss.data.connections` | `$P!{X}` string-injection parameter dropped | str-lists | OutOfScope `hostData` |
| 758 | `loss.formula.compound` | single-field compound approximated as field | str-lists | rhai |
| 776 | `loss.formula.compound` | unsupported expression body dropped | str-lists | rhai |
| 788 | `loss.formula.print-state` | built-in counters (`COLUMN_NUMBER`, `REPORT_COUNT`, …) dropped | str-lists | rhai |
| 794 | `loss.decode.fallback` | `$V{X}` not declared | str-lists | decode |
| 800 | `loss.formula.variables` | variable expression not a plain field reference | str-lists | rhai |
| 812 | `loss.total.summary` | variable with `calculation` approximated as field | str-lists | total |
| 825 | `loss.param.inference` | field added from usage | str-lists | decode |
| 836 | `loss.param.inference` | parameter added from usage | str-lists | decode |
| 849 | `loss.data.inference` | no FROM table → placeholder collection `data` | str-lists | decode |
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
| 1128 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 1144 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 1166 | `loss.group.bands` | group header/footer band mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 1184 | `loss.decode.fallback` | `pageWidth`/`pageHeight` unparseable | str-lists | decode |
| 1190 | `loss.decode.fallback` | `pageWidth`/`pageHeight` missing; A4 assumed | str-lists | decode |
| 1206 | `loss.decode.fallback` | margin attribute unparseable; 0 used | str-lists | decode |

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
| 167 | `loss.decode.fallback` | library references dropped | str-lists | decode |
| 170 | `loss.style.templates` | theme reference dropped | str-lists | style |
| 191 | `loss.style.refs` | duplicate style declaration | str-lists | decode |
| 220 | `loss.param.types` | parameter dataType unmapped → string | str-lists | param |
| 234 | `loss.param.defaults` | parameter `defaultValue` dropped | str-lists | param |
| 239 | `loss.param.cascading` | non-scalar parameter declarations dropped | str-lists | param |
| 262 | `loss.data.connections` | data set queries dropped | str-lists | OutOfScope `hostData` |
| 278 | `loss.format.dup-fields` | column declared in more than one data set | str-lists | decode |
| 285 | `loss.format.field-types` | unsupported column dataType → string | str-lists | format |
| 352 | `loss.style.refs` | undeclared `styleName` ignored | str-lists | decode |
| 361 | `loss.style.conditional` | highlight rules ignored | str-lists | style |
| 366 | `loss.format.patterns` | format strings dropped | str-lists | format |
| 407 | `loss.param.inference` | field added from usage | str-lists | decode |
| 418 | `loss.param.inference` | parameter added from usage | str-lists | decode |
| 431 | `loss.decode.fallback` | empty expression dropped | str-lists | decode |
| 450 | `loss.total.summary` | `Total.*` aggregate approximated as field | str-lists | total |
| 454 | `loss.formula.compound` | single-field compound approximated as field | str-lists | rhai |
| 461 | `loss.formula.compound` | unmappable JavaScript expression dropped | str-lists | rhai |
| 488 | `loss.kind.rich-text` | HTML text tag-stripped to plain text | str-lists | kind |
| 563 | `loss.format.page-numbers` | page-number auto-text in body dropped | str-lists | template |
| 570 | `loss.format.page-numbers` | other auto-text types dropped | str-lists | template |
| 590 | `loss.kind.image` | image dropped | str-lists | kind (WP9: image node; `imageName` resolves `embedded-images` into `assets[]`, URL/dynamic sources are placements without data) |
| 1237 | `loss.kind.chart` | extended item (charts etc.) outside the closed shape dropped (both call-sites: page bands 1237, body/cells 1927) | str-lists | kind (WP10: the `Chart` extended item lowers at the dispatch (`birt.rs:1237`/`1927` → `chart_item` 1274) when the chart model parses to `ChartWithAxes` bar/line or `ChartWithoutAxes` pie with one plain row category and aggregate value series; a missing model, another chart kind or a multi-series pie keeps the honest `Open` row) |
| 601 | `loss.decode.fallback` | unsupported report item dropped | str-lists | decode |
| 651 | `loss.formula.compound` | data item binding unmappable | str-lists | rhai |
| 674 | `loss.band.detail-static` | table without field cells → static | str-lists | flow |
| 684 | `loss.band.static` | table header rows → static content | str-lists | flow |
| 694 | `loss.band.static` | table footer rows → static content | str-lists | flow |
| 725 | `loss.band.detail-static` | list without field refs → static | str-lists | flow |
| 735 | `loss.band.static` | list header content → static | str-lists | flow |
| 742 | `loss.band.static` | list footer content → static | str-lists | flow |
| 785 | `loss.band.detail-static` | nested data regions → nested repeats (mapping note) | str-lists | flow |
| 792 | `loss.data.inference` | data region without dataSet → `data` | str-lists | decode |
| 863 | `loss.group.key` | group without `keyExpr` dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 867 | `loss.group.key` | group with `keyExpr` dropped | str-lists | groups (WP8: `row["X"]` lowers) |
| 896 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 958 | `loss.format.page-numbers` | non-page auto-text dropped from page band | str-lists | template |
| 971 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 1010 | `loss.geometry.extra-pages` | extra master pages dropped | str-lists | frame |
| 1031 | `loss.decode.no-body` | no `<body>` element | str-lists | decode |
| 1068 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 1084 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 1101 | `loss.decode.fallback` | no page setup; letter assumed | str-lists | decode |
| 1124 | `loss.decode.fallback` | master page without type or size; letter assumed | str-lists | decode |
| 1131 | `loss.decode.fallback` | unknown page type; letter assumed | str-lists | decode |
| 1145 | `loss.decode.fallback` | margins unparseable; 0 used | str-lists | decode |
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
| 198 | `loss.format.dup-fields` | column declared in more than one data source | str-lists | decode |
| 205 | `loss.format.field-types` | unsupported column `DataType` → string | str-lists | format |
| 211 | `loss.data.relations` | `<Relations>` dropped | str-lists | decode |
| 221 | `loss.param.types` | parameter `DataType` unmapped → string | str-lists | param |
| 238 | `loss.total.definitions` | `<Total>` definitions dropped | str-lists | total |
| 254 | `loss.style.refs` | duplicate style declaration | str-lists | decode |
| 307 | `loss.data.connections` | `TableDataSource`/`BusinessObjectDataSource` connections and queries | str-lists | OutOfScope `hostData` (WP11: the consolidated row was missing — IMPORT-SUPPORT declared it; now emitted) |
| 295 | `loss.style.refs` | undeclared `EvenStyle`/`Style` ignored | str-lists | decode |
| 301 | `loss.format.patterns` | `Format` attribute dropped | str-lists | format |
| 346 | `loss.param.inference` | field added from usage | str-lists | decode |
| 390 | `loss.total.summary` | total approximated as field | str-lists | total |
| 396 | `loss.total.fieldless` | total without field ref dropped | str-lists | total |
| 405 | `loss.formula.fieldless` | `[Now()]`-style token dropped | str-lists | rhai |
| 415 | `loss.formula.compound` | computed single-ref token approximated as field | str-lists | rhai |
| 421 | `loss.formula.compound` | token referencing several data sources dropped | str-lists | rhai |
| 435 | `loss.data.relations` | multi-hop qualified reference de-qualified | str-lists | decode |
| 439 | `loss.data.relations` | reference with undeclared source head | str-lists | decode |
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
| 571 | `loss.decode.fallback` | unknown band object dropped | str-lists | decode |
| 625 | `loss.band.page-drawings` | drawing object dropped from page band | str-lists | frame |
| 637 | `loss.band.page-joined` | multiple page-band objects joined | str-lists | frame |
| 653 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 687 | `loss.geometry.extra-pages` | extra report pages dropped | str-lists | frame |
| 705 | `loss.decode.no-body` | no `<ReportPage>` (body side) | str-lists | decode |
| 742 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 758 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 806 | `loss.data.inference` | data band without DataSource → `data` | str-lists | decode |
| 661 | `loss.filter.expression` | data band `Filter` does not lower to Rhai (missing `Expression` included) | str-lists | rhai (WP11: the `.NET`-dialect `Expression` lowers into the band's repeat `filter` — `frx.rs:1935`; a filter without a value source keeps the honest row and the placement renders the full collection) |
| 821 | `loss.band.detail-static` | nested data bands → nested repeats (mapping note) | str-lists | flow |
| 843 | `loss.group.key` | group by condition dropped | str-lists | groups (WP8: single-token conditions lower) |
| 848 | `loss.group.key` | group without condition dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 855 | `loss.group.bands` | group header/footer content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 866 | `loss.geometry.overlay` | overlay band dropped | str-lists | frame |
| 871 | `loss.decode.fallback` | unsupported band dropped | str-lists | decode |
| 886 | `loss.band.static` | column/data header/footer/child bands → static sections | str-lists | flow |
| 897 | `loss.decode.fallback` | no `<ReportPage>` (page-setup side); A4 used | str-lists | decode |
| 914 | `loss.decode.fallback` | `PaperWidth`/`PaperHeight` unparseable | str-lists | decode |
| 920 | `loss.decode.fallback` | `PaperWidth`/`PaperHeight` missing; A4 assumed | str-lists | decode |
| 936 | `loss.decode.fallback` | margin attribute unparseable; 0 used | str-lists | decode |
| 946 | `loss.geometry.multi-column` | `Columns` > 1 approximated | str-lists | frame |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 279–336 | `loss.style.map` | style attributes outside the emitted keys ignored | style |
| 892–962 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 9. MRT / Stimulsoft (`mrt.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 81 | `loss.decode.stage` | JSON serialization form converted to XML; geometry assumed cm | str-lists | decode |
| 322 | `loss.data.connections` | database connections dropped | str-lists | OutOfScope `hostData` |
| 325 | `loss.data.resources` | embedded resources dropped | str-lists | kind (WP9: image resources join `assets[]`; non-image resources keep their `Open` row) |
| 329 | `loss.data.relations` | dictionary relations dropped | str-lists | decode |
| 334 | `loss.style.templates` | named report styles not resolved | str-lists | style |
| 355 | `loss.data.connections` | data source queries dropped | str-lists | OutOfScope `hostData` |
| 393 | `loss.format.field-types` | unsupported column types → string | str-lists | format |
| 437 | `loss.formula.variables` | variable definitions dropped | str-lists | rhai |
| 456 | `loss.format.dup-fields` | column duplicated within one data source | str-lists | decode |
| 467 | `loss.format.dup-fields` | column duplicated across data sources | str-lists | decode |
| 481 | `loss.param.inference` | field added from usage | str-lists | decode |
| 509 | `loss.data.relations` | multi-hop dotted reference de-qualified | str-lists | decode |
| 513 | `loss.data.relations` | reference with undeclared source head | str-lists | decode |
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
| 1439 | `loss.kind.chart` | `StiChart` outside the closed shape dropped | str-lists | kind (WP10: the closed shape lowers at the dispatch (`mrt.rs:1439` → `chart_node` 1871) - one plain `ArgumentDataColumn` category, one `ValueDataColumn` per plain `ClusteredColumnSeries`/`LineSeries`/`PieSeries`, the series `Summary` aggregate (sum when absent); empty shells, stacked variants and multi-series pies keep the honest `Open` row) |
| 1439 | `loss.geometry.shapes` | `StiShape` dropped | str-lists | frame |
| 1627 | `loss.kind.checkbox` | `StiCheckBox` value not a boolean (static/mixed text) → unchecked placement | payload | kind (WP10: plain tokens/formulas lower to the boolean binding, `Checked` literals to constant scripts) |
| 1777 | `loss.kind.barcode` | `StiBarCode` — `BarCodeType` outside the closed set (postal `StiZipCode` included) / value not a single text source → unbound placement | payload | kind (WP10: plain tokens/formulas lower to the value binding, literals to constant scripts; no value source = placement without a row) |
| 1439 | `loss.kind.crosstab` | `StiCrossTab` dropped (the Stimulsoft cross-tab tree carries rendered cells, not the closed 1x1x1 bucket shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the MRT cross-tab keeps its `Open` row) |
| 1439 | `loss.kind.table` | `StiTable` dropped | str-lists | kind |
| 1439 | `loss.kind.rich-text` | `StiRichText` dropped | str-lists | kind |
| 1439 | `loss.meta.exotic-kind` | `StiGauge` / `StiMap` / `StiSparkline` dropped | str-lists | open |
| 810 | `loss.decode.fallback` | unknown component type dropped | str-lists | decode |
| 864 | `loss.data.inference` | data band without `DataSourceName` → `data` | str-lists | decode |
| 881 | `loss.group.sort` | data band sorting dropped | str-lists | groups (WP8: `sortDir` maps; unmapped sorts stay Open) |
| 867 | `loss.filter.expression` | data band `Filter` does not lower to Rhai (missing `Expression` included) | str-lists | rhai (WP11: the `.NET`-dialect `Expression` lowers into the band's repeat `filter` — `mrt.rs:2193`; a filter without a value source keeps the honest row and the placement renders the full collection) |
| 888 | `loss.band.detail-static` | nested data bands → nested repeats (mapping note) | str-lists | flow |
| 914 | `loss.group.key` | group by condition dropped | str-lists | groups (WP8: single-token conditions lower) |
| 919 | `loss.group.key` | group without condition dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 926 | `loss.group.bands` | group band content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 937 | `loss.geometry.overlay` | overlay band dropped | str-lists | frame |
| 956 | `loss.band.static` | column/header/footer/child bands → static sections | str-lists | flow |
| 1001 | `loss.band.page-joined` | multiple page-band components joined | str-lists | frame |
| 1016 | `loss.band.page-mixed` | page band mapped to body section | str-lists | frame |
| 1053 | `loss.decode.fallback` | `ReportUnit` unsupported; hundredths of inch assumed | str-lists | decode |
| 1057 | `loss.decode.fallback` | `ReportUnit` missing; hundredths of inch assumed | str-lists | decode |
| 1066 | `loss.geometry.extra-pages` | extra pages flow into the same document | str-lists | frame |
| 1075 | `loss.decode.no-body` | no `<Pages>` found | str-lists | decode |
| 1092 | `loss.band.static` | page-level components mapped to body section | str-lists | flow |
| 1133 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 1149 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 1169 | `loss.decode.fallback` | no page; A4 used | str-lists | decode |
| 1207 | `loss.decode.fallback` | page has no size; A4 assumed | str-lists | decode |
| 1246 | `loss.decode.fallback` | size/margin value unparseable; 0 used | str-lists | decode |

Silent behaviours:

| lines | catalogId | construct | closure |
|---|---|---|---|
| 683–740 | `loss.style.map` | style attributes outside the emitted keys ignored | style |
| 1191–1209 | `loss.decode.fallback` | `PaperSize` enum fallback (Letter/Legal/A4) | decode |
| 1227–1229 | `loss.geometry.page-snap` | page size snapped to preset via `snap_preset` | frame |

## 10. REPX / DevExpress XtraReports (`repx.rs`)

| line | catalogId | construct | sink | closure |
|---|---|---|---|---|
| 167 | `loss.style.refs` | duplicate `<StyleSheet>` entry | str-lists | decode |
| 212 | `loss.style.refs` | undeclared style reference ignored | str-lists | decode |
| 255 | `loss.format.patterns` | `TextFormatString` dropped | str-lists | format |
| 262 | `loss.param.inference` | field added from usage | str-lists | decode |
| 288 | `loss.data.relations` | qualified reference de-qualified to last segment | str-lists | decode |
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
| 1083 | `loss.kind.chart` | `XRChart` dropped (the DevExpress chart control serialization is a nested control tree outside the closed one-category/one-value shape; the layout samples carry an empty shell) | str-lists | kind |
| 1332 | `loss.kind.checkbox` | `XRCheckBox` value not a boolean (static text) → unchecked placement | payload | kind (WP10: `CheckState` member/static state and plain tokens lower to the boolean binding) |
| 1083 | `loss.geometry.shapes` | `XRLine` / `XRShape` dropped | str-lists | frame |
| 1083 | `loss.kind.crosstab` | `XRCrossTab` dropped (the DevExpress cross-tab tree is outside the closed 1x1x1 bucket shape) | str-lists | kind (WP10: the closed shape lowers on the crystal importer; the REPX cross-tab keeps its `Open` row) |
| 1083 | `loss.meta.exotic-kind` | `XRPivotGrid` / `XRSparkline` / `XRGauge` dropped | str-lists | open |
| 530 | `loss.decode.fallback` | unknown control type dropped | str-lists | decode |
| 574 | `loss.formula.print-state` | `XRPageInfo` DateTime/Time dropped from page band | str-lists | rhai |
| 606 | `loss.band.page-joined` | multiple page-band controls joined | str-lists | frame |
| 622 | `loss.band.page-mixed` | margin band with drawings mapped to body section | str-lists | frame |
| 652 | `loss.data.connections` | report data source definitions dropped | str-lists | OutOfScope `hostData` |
| 662 | `loss.decode.no-body` | no `<Bands>` found | str-lists | decode |
| 698 | `loss.meta.empty-body` | no body content mapped | str-lists | decode |
| 714 | `loss.decode.validation` | `ProjectIr::validate()` failure | str-lists | decode |
| 752 | `loss.group.key` | group without `GroupFields` dropped | str-lists | groups (WP8: keyless groups stay Open) |
| 755 | `loss.group.key` | `GroupFields` entries dropped | str-lists | groups (WP8: field names lower per level) |
| 765 | `loss.group.bands` | group band content mapped to body section | str-lists | groups (WP8: the band content lowers into the group) |
| 779 | `loss.data.inference` | detail band without `DataMember` → `data` | str-lists | decode |
| 793 | `loss.band.detail-static` | nested detail bands → nested repeats (mapping note) | str-lists | flow |
| 813 | `loss.decode.fallback` | unsupported band dropped | str-lists | decode |
| 828 | `loss.decode.fallback` | `static_band` note path (currently dead: both callers pass `None`) | str-lists | decode |
| 845 | `loss.decode.fallback` | `PageWidth`/`PageHeight` unparseable | str-lists | decode |
| 851 | `loss.decode.fallback` | `PageWidth`/`PageHeight` missing; letter assumed | str-lists | decode |
| 870 | `loss.decode.fallback` | `Margins` component unparseable; 0 used | str-lists | decode |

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
- Rows marked `open` (`loss.meta.exotic-kind`) stay in the denominator and the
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
  merges, per the WP2 fidelity metric — the `fidelity.rs` bridge assertion still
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
  rejects the pair). Failure keeps the honest Open row with the source payload.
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
  DateTime) keep honest Open rows — a ring-2 hole is never `OutOfScope`.
- **`loss.formula.variables` → 2 on the corpus (per-definition rows).** Usages
  resolve individually and exactly: a variable whose value is a plain single
  field reference binds that field (no note), anything else inlines its value
  expression and lowers it. The blanket definitions note retired; definitions
  with **no usage** keep one honest Open row each (the corpus has one per mrt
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
  corpus styles map entirely into the struct).
- **`loss.style.conditional` / `loss.style.templates`** keep their honest
  rows: conditional-format rule expressions have no conditional-style construct
  yet (needs the rhai rules of WP7); jrxml `<template>`/`<reportFont>` and the
  BIRT theme are external/library references that cannot be inlined (the same
  honesty as absent subreport files). Both are zero on the corpus, so the gate
  holds.
- **`loss.format.patterns` — zero on the corpus.** Recognized .NET/Java/BIRT
  tokens translate to closed `FieldFormat`s (`crates/rpt-import-core/src/
  pattern.rs`); the repx XRPageInfo `TextFormatString` lowers into the page
  template. Crystal's stored `FieldFormat` leaves are mapped too (numeric
  decimals/thousands/currency, boolean output types, stored date orders; the
  value-type default `#,##0.00` applies when no leaf exists). Unmappable
  tokens keep the honest `Open` row and the raw value renders.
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
  discrete pick lists keep honest per-parameter rows.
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
  fixtures assert their guards. A guard that does not lower keeps the honest
  `Open` row with the source payload and the `expr: null` marker — the object
  stays hidden, never the killed always-visible sink; a ring-3 guard goes
  `loss.kind.foreign` OutOfScope. The crystal fixture's baseline loses the row
  (corpus 9 → the crystal side at 5).
- **`loss.cond.other-operator` — dead as an import destination.** The
  importers emit `visibilities[]` entries, never `conditions[]` operators;
  `ConditionOperator::Other` survives only as the additive-reader tolerance
  for newer producers (honest placeholder, unchanged).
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
  key, the band anchoring on the outermost). What stays `Open` (none occur on
  the corpus): crystal period (`date_condition`), specified-order
  (`hierarchical`) and hierarchical grouping, expression/compound keys in every
  dialect, keyless groups — each keeps its row with the source payload.
- **`loss.group.sort` — mapped, corpus unaffected.** `sortDir` (`asc`/`desc`/
  `none`) maps from crystal `Sort.direction`, rdl member `SortExpressions`
  direction, birt `sort-direction`, repx `GroupField` `SortOrder`. Crystal
  Top-N/Bottom-N group sorts and unmapped direction values keep their rows
  (rows keep the data order — never a guessed order).
- **`loss.group.options` — new family, Open.** Pagination options outside the
  lowered shape stay visible: crystal keep-together / visible-groups-per-page,
  jrxml `isStartNewPage`/`isResetPageNumber`/`minHeightToStartNewPage`, repx
  `GroupUnion` variants beyond WithFirstDetail/OnEveryPage. None occur on the
  corpus (the repx fixture's `GroupUnion="WithFirstDetail"` maps to the
  no-reprint flag).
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

- **`loss.kind.rich-text` — closed on the corpus.** Crystal text objects whose
  paragraphs carry only literal runs lower to one rich text node (per-run
  styles through the closed `RunStyle`, paragraph boundaries as `"\n"` break
  runs, strikethrough/character-spacing/indent/line-spacing rows stay per
  source occurrence); rdl textboxes whose `Paragraphs` carry only literal
  `TextRun`s lower the same way (run-level `<Style>` subset; expression runs
  keep the flatten + row). What stays `Open` (none occur on the corpus):
  crystal mixed field-ref objects, rdl expression runs, jrxml `textElement`
  `markup`, birt HTML text, frx `RichObject`, mrt `StiRichText` — each keeps
  its row with the source payload.
- **`loss.kind.image` — closed on the corpus.** Crystal OLE pictures
  (`to_bmp` reconstructs bare DIBs) and every other importer's bytes-bearing
  image construct join `assets[]` keyed by sha256 (`img-<12hex>`, dedup — the
  same picture in two placements shares one asset; the ledger never carries
  the base64). jrxml data-URI `<imageExpression>`s decode into assets;
  classpath/URL expressions, empty payloads and runtime graphic-swap formulas
  are placements without data — the runtime renders the honest empty box +
  `missingAsset`, **no row** for the placement itself. Non-image payloads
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
  pinned corpus every remaining `Open` row is one of the honest decode /
  inference rows (`loss.data.inference`, `loss.data.relations`,
  `loss.decode.stage`, `loss.formula.variables` — the documented unused-
  definition note, `loss.kind.chart` — the empty-shell fixtures,
  `loss.param.inference`); no `loss.geometry.*` and no ring-1/2 formula
  **occurrence** survives (the per-definition unused-variable note stays — no
  formula is carried or executed). The crystal fixture's last geometry row
  (`Line1`) closed into a bordered frame in the same change, so that fixture
  carries no `Open` occurrence at all.

## 21. WP13 status — coverage gate and negative-closure review

The gate landed (D014 / WP13). The catalog is cross-checked against the corpus
mechanically, the metric is pinned in both directions, and every closure that
is **not** "the construct is in the IR and executed" is reviewed once, here.

### The gate

`crates/rpt-import-core/tests/fidelity.rs`:

- `catalog_tables_reference_only_section_3_rows` — catalog integrity: every
  backticked `loss.*` id in **any** table of this document is a §3 row (no
  construct in a list without a voice), §3 carries no duplicate ids, every
  closure cell classifies into the §2 legend, and every `OutOfScope` cell cites
  one of the four closed reasons. The test reads this file at test time — the
  document is the single source of truth.
- `catalog_coverage_gate_is_exact_on_the_pinned_corpus` — capability side:
  after every capability WP, `Open` of its catalogIds on the corpus = 0. Every
  capability row emits zero `Open` occurrences on the pinned corpus (the seven
  samples + the code-built crystal fixture), except the two documented notes
  below whose counts are pinned exactly. The test also computes the metric and
  pins its numbers.

The WP2 baseline (`corpus_baseline_open_counts_per_catalog`, exact counts in
both directions), the WP12 gate
(`corpus_ledger_contains_only_out_of_scope_and_uncovered_opens`) and the
password test stay green alongside it.

### The metric (README numerator)

| | rows |
|---|---|
| catalog rows (§3) | 68 |
| `OutOfScope` — excluded from the denominator | 3 |
| **denominator** | **65** |
| **closed end to end** — construct in the IR, executed by designer/exporters/runtime, zero `Open` on the corpus | **49 (75%)** |
| not closed, honest | 16 |

The 16 not-closed rows: 12 `decode` diagnostics, 2 unclaimed rows, 2
capability rows with a documented corpus note (D below). Rows whose function
the corpus does not exercise follow their closure: capability rows count
closed because the construct lowers and executes (pinned by the WPs' own
fixtures); `decode`/`open` rows are **never** counted closed by absence — they
stay in the denominator until a capability claims them ("le funzioni assenti
dal corpus restano righe `Open`").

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

**B. `decode` rows (12) — honest diagnostics, final behavior, `message` only.**

| row | what stays honest |
|---|---|
| `loss.decode.stage` | decoder-stage notes forwarded verbatim (corpus: the MRT JSON→XML conversion note) |
| `loss.decode.validation` | `validate()` failure is loud instead of writing a broken file |
| `loss.decode.fallback` | deterministic per-format fallbacks: missing elements, unparseable sizes, unknown items — each row carries its message |
| `loss.decode.no-body` | no body element (hard-failure candidate; see §5) |
| `loss.decode.provenance` | nested subreport ledger entries adopted with a prefixed `sourceRef` — the nested catalogId survives, nothing merges silently |
| `loss.meta.empty-body` | no body content mapped |
| `loss.style.refs` | duplicate/dangling/cyclic style references — dedupe is final |
| `loss.format.dup-fields` | duplicate declarations across datasets — first wins, reported |
| `loss.param.builtin` | framework-injected parameters — faithful skip |
| `loss.param.inference` | usage-derived catalog entry — the inference **is** the mapping |
| `loss.data.inference` | collection inference — documented, the placeholder `data` collection is real |
| `loss.data.relations` | multi-hop references de-qualified to the last segment — flat IR paths are final |

Corpus-triggered ones (`decode.stage` 1, `data.inference` 1,
`data.relations` 2, `param.inference` 2) are pinned by the WP2 baseline.
None is a candidate for `OutOfScope`; none is silently dropped.

**C. Unclaimed rows (2) — `open`, in the denominator, none on the corpus.**

- `loss.meta.exotic-kind` — Crystal map/flash/blob fields, RDL
  `CustomReportItem`, MRT `StiGauge`/`StiMap`/`StiSparkline`, REPX
  `XRPivotGrid`/`XRSparkline`/`XRGauge`. No `OutOfScope` reason applies; the
  row stays visible until a WP claims it.
- `loss.group.options` — group pagination options outside the lowered shape
  (keep-together, visible-groups-per-page, `GroupUnion` variants, start-new-page
  flags). Kept visible, never silent.

**D. Capability rows with a documented corpus note (2).**

- `loss.formula.variables` (2 rows — one per MRT fixture). Usages resolve
  exactly (plain single-field value → that field, anything else → inlined and
  lowered); the fixture's `Title` is defined but never displayed, so there is
  no usage to inline — carrying the definition would be a fake binding nothing
  executes. The row names the definition and stays `Open`.
- `loss.kind.chart` (2 rows — RDL + BIRT). The pinned samples carry empty
  `<Chart/>` shells (no type, no series, no model): there is nothing to lower
  without inventing a definition. The closed-shape lowering is pinned by
  inline fixtures in `tests/rdl.rs`, `tests/birt.rs`, `tests/jrxml.rs`,
  `tests/crystal.rs` and `tests/mrt.rs`; stacked/3-D/dual-axis variants keep
  their honest rows everywhere.

**E. `flow` closures (2 rows) — closed, not negative.**

`loss.band.static` and `loss.band.detail-static`: the current mapping (a
static band becomes a static section; a nested data region becomes a nested
repeat) **is** the final behavior — WP2 retired the notes, no `Open` record
exists, and the corpus exercises the mapping with zero opens.

### Anti-regressions pinned by the review (§1's forbidden statuses)

- No geometry row and no ring-1/2 formula occurrence survives on the corpus.
- No `Open` disappears without the construct in the IR (capability) or a
  `decisions[]` record (resolve) — the gate fails on any capability row that
  starts emitting `Open` beyond the documented notes.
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
- README (root) still advertised the retired lossy-but-honest contract as the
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
