# Expression engine — alias tables (D014 / WP5)

> **Status:** WP5 deliverable of `EXECUTIVE-PLAN.md` §3.2 (three rings; internal).
> The evaluator is Rhai 1.27 (crate `rhai`, feature `decimal`): Rust puro, WASM
> documentato, statement, cicli, `switch`, array, range, stringhe, math, decimal,
> funzioni native. Factory in `crates/rpt-expr`. No VM, no grammar cut to fit a
> template engine (§4 sink ban).
>
> **PR6 size profile.** The build enables the documented subset only: `decimal`,
> `no_closure`, `no_custom_syntax`, `no_module`, `no_position`, `no_time`,
> `only_i64`. Modules/imports, custom syntax, closures, integer widths other
> than i64 and Rhai's `timestamp()` were never part of the expression language;
> `no_position` keeps the error message and the typed diagnostic code but drops
> the line/column suffix from Rhai's own error text.
>
> Three rings:
> 1. **Ring 1** — already in Rhai 1.27 language + stdlib: the lowerers translate
>    source syntax onto it, nothing is registered.
> 2. **Ring 2** — native functions we register on the same engine (calendar, print
>    state, aggregates-as-calls, conversion/financial/pattern aliases, data refs).
> 3. **Ring 3** — outside Rhai, coincides with the closed `OutOfScope` reasons.
>
> A ring-2 function **without an alias yet is `Open`** (the formula keeps its
> source payload in the ledger): it is a table hole, never an `OutOfScope` — that
> mislabel is a §4 sink (`OutOfScope-misuse`). Sandbox: no file `import`, no
> string `eval`, no `unchecked`, `set_max_operations(10_000)`, depth 64; looping
> stays enabled (`set_allow_looping(false)` is never used). Value growth is not
> charged against the operation budget, so the sandbox also caps value sizes:
> strings ≤ 1M chars, arrays ≤ 100k elements, maps ≤ 10k entries — a script
> that hits a ceiling gets an engine error, never a host crash. Native
> ring-2 functions respect the same spirit (`space(n)` clamps at the string
> ceiling, `network_days` is arithmetic, `like_match` is iterative).

## 1. Ring 1 — already in Rhai 1.27 (no registration)

The lowerers translate the seven source syntaxes onto Rhai itself:

| Source construct | Rhai target |
|---|---|
| `If c Then … Else …` (Crystal), `If … Then … Else … End If` (Basic), `if/else` (Java/JS), `?:` ternary | `if c { … } else { … }` |
| `IIf(c, a, b)` / `Switch(c1, v1, …, true, default)` / `Choose(i, …)` | native (ring 2) or `if` chain |
| `Select Case v … End Select`, `switch` (JS) | Rhai `switch` / `if` chain |
| `While c … Wend`, `Do While c … Loop`, `Do … Loop While c`, `Do Until c … Loop` | `while c { … }` / `do … while c` / `while !c { … }` |
| `For i = a To b [Step s] … Next`, Crystal `For i := a To b … Next` | `for i in range(a, b+1) { … }` (negative step: explicit while) |
| `NumberVar x` / `StringVar x` / `Dim x As …` / `let` | `let x = …` (Local), `global_var("x", …)` (Global/Shared — three runtime maps, one mechanism) |
| `+ - * /` comparisons `= <> < > <= >=` | same operators (`<>` → `!=`, `=` → `==`) |
| `Mod a b` / `a Mod b` / `a % b` | `%` |
| `^` (Crystal/VB power), `**` (JS) | `**` |
| `And`/`Or`/`Not` (Crystal), `AndAlso`/`OrElse`/`Not` (VB), `&&`/`||`/`!` | `&&` / `||` / `!` |
| `&` (VB/Basic concat) | `+` (string concat) |
| `??` (JS/C#-ish null-coalescing) | `??` |
| Crystal array literals `[a, b]` / JS array literals | Rhai array literal |
| `Length(s)` / `Len(s)` / `s.length()` | `len(s)` |
| `Trim(s)` / `s.trim()` | `trim(s)` |
| `UpperCase(s)` / `UCase(s)` / `s.toUpperCase()` | `to_upper(s)` |
| `LowerCase(s)` / `LCase(s)` / `s.toLowerCase()` | `to_lower(s)` |
| `Mid(s, start[, len])` / `s.substring(a, b)` | `sub_string(s, start-1, n)` |
| `Left(s, n)` | `sub_string(s, 0, n)` |
| `Right(s, n)` | `sub_string(s, len(s)-n, n)` |
| `InStr([start,] s, t)` | native `instr` (1-based Crystal/VB semantics) |
| `Replace(s, a, b)` / `s.replace(a, b)` | `replace(s, a, b)` |
| `Split(s, sep)` / `s.split(sep)` | `split(s, sep)` |
| `StartsWith` / `EndsWith` / `Contains` | `starts_with` / `ends_with` / `contains` |
| `Abs` / `Int` (truncate) / `Fix` / `Round(x[, d])` / `Sqrt` / `Exp` / `Log` / `Ln` / `Sin` / `Cos` / `Tan` / `Min` / `Max` / `Sign` | `abs` / `floor` / `floor` / `round` / `sqrt` / `exp` / `log` / `ln` / `sin` / `cos` / `tan` / `min` / `max` / `sign` |
| `Ceiling` / `Math.ceil` | `ceiling` |
| `ParseInt` / `Integer.parseInt` / `parseInt` | `parse_int` |
| `ParseNumber` / `CDbl` / `Double.parseDouble` / `parseFloat` | `parse_decimal` |
| numeric literals | Rhai `Int` / `Decimal` (feature `decimal`; **f64 is never used on money**, §4) |

## 2. Ring 2 — native functions registered by `rpt-expr`

Outcome column: `stdlib` (translated by the lowerer onto Rhai stdlib), `alias`
(native function registered by `rpt-expr`), `Open` (no alias yet — formula stays
`Open` with its source payload; **never** `OutOfScope`), `OutOfScope` (ring 3,
closed reason).

### 2.1 Calendar (source families: Crystal "Date and Time" / "Date Ranges", VB `DateAdd`/`DateDiff`/`CDate`, Jasper date functions, FRX/MRT/REPX .NET date functions)

| Name (per family) | Outcome | Registered as |
|---|---|---|
| `Date(y, m, d)` / `DateSerial(y, m, d)` / `new Date(y, m, d)` (alias) | alias | `date_serial(y, m, d)` |
| `DateTime(y, m, d, h, mi, s)` / `DateTimeSerial` | alias | `datetime_serial(y, m, d, h, mi, s)` |
| `DateAdd(interval, n, date)` (VB/Crystal `DateAdd`, .NET `DateAdd`) | alias | `date_add(interval, n, date)` |
| `DateDiff(interval, a, b)` | alias | `date_diff(interval, a, b)` |
| `EDate(date, months)` (Jasper) | alias | `e_date(date, months)` |
| `NetworkDays(a, b)` (Jasper) | alias | `network_days(a, b)` (Sat/Sun excluded) |
| `Year` / `Month` / `Day` | alias | `year` / `month` / `day` |
| `Hour` / `Minute` / `Second` | alias | `hour` / `minute` / `second` |
| `Weekday(date)` (Crystal, 1 = Sunday) / `DAYOFWEEK` (Jasper) | alias | `weekday(date)` |
| `CDate(s)` / `DateValue(s)` / `ToDate(s)` / `ParseDate` | alias | `c_date(s)` |
| `TimeValue(s)` / `ToTime(s)` | alias | `c_time(s)` |
| `Now()` / `NOW` / `Now` | alias | `now()` (host clock, UTC; no value if unreadable — never an invented epoch; breaks byte-determinism by construction, docs/RUNTIME.md) |
| `Today` / `TODAY` / `Date` (no args, .NET) / `Date(value)` (one arg) | alias | `today()` / `c_date(value)` |
| `CurrentDateTime` / `Timestamp` (Jasper) | alias | `now()` |
| `Date in a to b` (Crystal date-range operator) | alias | lowered to `date_in_range(v, a, b)` |
| date comparison (`>`/`<`/`=` on dates) | alias | registered comparison ops on the date type |
| `WeekdayName` / `MonthName` | **Open** | dedicated name functions stay Open; date formatting goes through the `ToText`/`CStr` pattern lowering below |
| `ToText(date, pattern)` / `CStr(x, pattern)` / `Format(date, …)` | alias | `format_value(x, pattern)` — the pattern validates against the closed grammar at import time (`docs/FORMAT.md` §Formatting); an invalid literal keeps the `Open` row |

### 2.2 Print state & passes (Crystal "Print State" / "Evaluation Time" / "Document Properties" / "Programming Shortcuts", RDL `Globals!`, Jasper built-in counters, FRX/MRT/REPX tokens)

| Name (per family) | Outcome | Registered as |
|---|---|---|
| `PageNumber` / `Globals!PageNumber` / `{PageNumber}` / `[PageN]` | alias | `page_number()` |
| `TotalPageCount` / `Globals!TotalPages` / `[TotalPages]` / `TotalPages` (BIRT auto-text) | alias | `total_pages()` (when the host provides the count; else unit) |
| `RecordNumber` / `{Record Number}` | alias | `record_number()` |
| `GroupNumber` / `{Group Number}` | alias | `group_number()` (no value until the repeat groups exist — WP8) |
| `GroupFieldName` / `{Group Name}` | **Open** | group metadata (WP8) |
| `Previous(field)` / `Previous ({X})` / SSRS `Previous(Fields!X.Value)` | alias | `previous("X")` (previous row of the row source when the cursor has one; else unit) |
| `Next(field)` | alias | `next("X")` |
| `OnFirstRecord` / `OnLastRecord` | alias | `on_first_record()` / `on_last_record()` |
| `WhilePrintingRecords` / `WhileReadingRecords` / `BeforeReadingRecords` / `EvaluateAfter(…)` | alias (no-op call) | evaluation-**pass attribute** of the binding; the runtime schedules the script accordingly (docs/RUNTIME.md) |
| `PrintDate` / `PrintTime` / `{Print Date}` / `{Print Time}` | alias | `print_date()` / `print_time()` |
| `ModificationDate` / `ModificationTime` / `DataDate` / `DataTime` | alias | `modification_date()` / `modification_time()` / `data_date()` / `data_time()` |
| `ReportTitle` / `Globals!ReportName` / `ReportComments` | alias | `report_title()` / `report_comments()` |
| `FileAuthor` / `FilePath` / `FileCreationDate` | alias | `file_author()` / `file_path()` / `file_creation_date()` |
| `RecordSelectionFormula` / `GroupSelectionFormula` | alias | `record_selection_formula()` / `group_selection_formula()` |
| `Globals!ExecutionTime` / `Globals!UserID` / Jasper `COLUMN_NUMBER`/`COLUMN_COUNT` / `[PageNofM]` (template WP6) | **Open** | page-N-of-M collapses to the WP6 `{page}/{pages}` template; execution-time/user id have no cursor yet |
| `PageCount` (BIRT) / `REPORT_COUNT` / `PAGE_COUNT` | alias | totals (`count`, report/page scope) — WP4 registry, not a script loop |
| `PageNumber` in page bands | template | WP6 `{page}`/`{pages}` templates (not a script) |

### 2.3 Aggregates (Crystal "Summary", SSRS Aggregate, Jasper variables, BIRT `Total.*`, token `Sum`)

Aggregates are **`totals[]` records plus a call** — never rewritten as script
loops (§4 sink). Inside a formula the lowerer registers the `TotalDef` and emits
`total("id")`; the whole-formula case keeps the WP4 shape (display node, no
binding).

| Name (per family) | Outcome | Lowers to |
|---|---|---|
| `Sum(x)` / `=Sum(Fields!X.Value)` / `Total.sum(…)` / `{Sum(…)}` / `[Sum([X])]` | alias | `totals[]` (`sum`) + `total("id")` |
| `Avg(x)` / `Average` | alias | `totals[]` (`avg`) + `total("id")` |
| `CountDistinct` / `DistinctCount` / `Total.countDistinct` | alias | `totals[]` (`countDistinct`) + `total("id")` |
| `Min` / `Max` / `Lowest` / `Highest` / `Total.min` / `Total.max` | alias | `totals[]` (`min`/`max`) + `total("id")` |
| `StDev` / `StDevP` / `Var` / `VarP` / `SampleStandardDeviation` / `PopStandardDeviation` / `SampleVariance` / `PopVariance` | alias | `totals[]` (same kinds) + `total("id")` |
| `RunningValue(x, …)` / `Total.runningSum` / running totals (`Sum`, never reset) | alias | `totals[]` (`runningValue`) + `total("id")` |
| `RowNumber()` / `RunningValue`-style row counters | alias | `totals[]` (`rowNumber`) + `total("id")` |
| `Count(x)` / `Total.count` | **Open** | Crystal/SSRS/BIRT `Count` counts **non-null values**; the IR `count` counts rows — a silently dropped value filter would be a fake match (WP4 decision, unchanged) |
| aggregates with an explicit scope/group argument | **Open** | group buckets need WP8 repeat groups |
| `GetTickCount`-style wall-clock aggregates, running counters with conditions/reset other than the WP4 shapes | **Open** | stays in the ledger with the source payload |

### 2.4 Conversion, pattern, financial, conditional formatting, alerts (Crystal "Type Conversion" / "Financial" / "Conditional Formatting" / "Alerts" / operator "Pattern", SSRS Text / Math / Inspection / Program Flow / Financial / Conversion)

| Name (per family) | Outcome | Registered as |
|---|---|---|
| `CStr(x[, pattern])` / `ToText(x[, pattern])` / `ToString` / `Str(x)` | alias | `c_str(x)`; with a pattern `format_value(x, pattern)` (PR4: literal patterns validate at import, the value dispatches by type). The numeric `ToText(x, decimals[, thousandsSeparator])` form composes the equivalent closed pattern |
| `CNum` / `CInt` / `CDbl` / `CCur` / `ToNumber` | alias | `parse_decimal` |
| `CBool` / `ToBoolean` | alias | `c_bool(x)` |
| `Val(s)` / `NumericText(s)` | alias | `parse_decimal(s)` / `numeric_text(s)` |
| `Chr(n)` / `Asc(s)` | alias | `chr(n)` / `asc(s)` |
| `StrReverse` (SSRS Text) | alias | `str_reverse(s)` |
| `InStrRev` (SSRS Text) | alias | `instr_rev(needle, hay)` |
| `Join(arr, sep)` / `Space(n)` | alias | `join_arr(arr, sep)` / `space(n)` |
| `StrComp(a, b[, mode])` | alias | `str_comp(a, b)` (binary compare: -1/0/1) |
| `IsNothing(x)` / `IsNull(x)` (SSRS Inspection) | alias | `is_nil(x)` |
| `IsArray` (Crystal/SSRS) | alias | `is_array(x)` |
| `Choose(i, a, b, …)` (SSRS Program Flow) | alias | `choose(i, …)` |
| `Like` operator (Crystal Pattern) / `Like` (criteria) | alias | `like_match(s, pattern)` (`*?[]` wildcard translation) |
| `Picture(s, mask)` (Crystal Pattern) | **Open** | picture/format masks are the WP6 format golden |
| `FV(rate, nper, pmt[, pv][, due])` / `PV` / `Pmt` / `NPer` / `NPV` / `SLN` / `SYD` / `DDB` (Crystal Financial, SSRS Financial) | alias | `fv` / `pv` / `pmt` / `n_per` / `npv` / `sln` / `syd` / `ddb` (on `Decimal`; non-integer periods → no value) |
| `Rate` / `IPmt` / `PPmt` (Crystal Financial, SSRS Financial) | **Open** | no alias yet — the formula stays Open with its source payload (never `OutOfScope`) |
| `Rnd` / `Rand` (Crystal Math) | alias | Rhai stdlib `rand` — documented: breaks PDF byte-determinism when used |
| Crystal conditional-formatting toolbar functions (font/color attributes) | **styleWhen** (PR5): `Display_String` lowers to the field value expression and the closed literal-color shapes lower to first-match `styleWhen` rules; other formula shapes keep the `loss.style.conditional` row |
| Crystal alerts (`EnableAlerts`, alert objects) | **Open** | alerts are report metadata without a kind yet; the alert condition formula lowers |
| `Format(x, pattern)` / `FormatNumber` / `FormatCurrency` / `FormatDateTime` / `FormatPercent` (VB/SSRS) | **Open** | pattern tokens are the WP6 format golden; formula stays Open with payload |

### 2.5 Data references (all seven languages)

The seven source syntaxes all lower to `field` / `param` on the cursor:

| Source syntax | Lowers to |
|---|---|
| `{Table.Field}` (Crystal), `{?Param}`, `{@Formula}`, `{#RunningTotal}`, `{%SQL}`, `{Special Field}` | `field("Table.Field")` / `param("Param")` / formula body inlined (compiled, never re-parsed at runtime) / `field("#Name")` / `field("%Name")` / print-state alias |
| `Fields!X.Value` / `Parameters!X.Value` / `Globals!…` (SSRS VB) | `field("X")` / `param("X")` / print-state alias |
| `$F{X}` / `$P{X}` / `$V{X}` (JRXML) | `field("X")` / `param("X")` / variable usage (inlined expression or `total("id")`) |
| `row["X"]` / `dataSetRow["X"]` / `params["X"].value` (BIRT JS) | `field("X")` / `param("X")` |
| `[Source.Column]` (FRX/REPX), `{Source.Column}` (MRT) | `field("Column")` (row-relative inside the repeat, group header/footer bands included — WP23; head de-qualification keeps its decode row) |
| `[Field]` / `[Sum([Field])]` (REPX criteria) | `field("Field")` / `totals[]` + `total("id")` |
| `{?X}`-style parameter prompts (MRT `{X}` when `?X` is catalogued) | `param("X")` |

## 3. Ring 3 — outside Rhai (`OutOfScope`, closed reasons only)

| Construct | Reason |
|---|---|
| Crystal UFL ("Additional Functions" from a DLL) | `nativeLibrary` |
| Crystal SQL Expression Field (`{%…}` definitions — the data belongs to the host query) | `hostData` (usages of a decoded SQL expression field keep their field binding; the definition itself stays with the host) |
| RDL custom code (`Code.` members), custom assemblies, any CLR type beyond the aliases | `foreignRuntime` |
| RDL `Union` on `SqlGeometry`/`SqlGeography` | `foreignRuntime` |
| JRXML: Java/Groovy class calls beyond the aliases (`new X(...)`, `com.foo.Bar()`, `SomeObject.customMethod()`), `$P!{…}` string-injection | `foreignRuntime` / `hostData` |
| BIRT: JavaScript exiting to `Packages.*` / Java live objects | `foreignRuntime` |
| MRT/FRX: arbitrary .NET method calls beyond the aliases (BCL `Math` is ring 2) | `foreignRuntime` |
| REPX: criteria naming a custom type | `foreignRuntime` |

## 4. Compile gate

The import lowers, then **compiles on the engine without evaluating** (data is
absent at import time). Compile failure keeps the whole formula `Open` with the
source payload - an `Open` row, never silent. An unknown token keeps the whole formula
`Open`. First-commit gate (EXECUTIVE-PLAN §5 WP5): the wasm links `decimal`, and
a Crystal formula containing `While` and `Trim` compiles.