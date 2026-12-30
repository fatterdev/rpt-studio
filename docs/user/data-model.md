# Data model

The data model is the neutral, inert description of the data a report binds to.
It carries shape (objects, arrays, field types, labels), not a connection and
not a query. Importing a model never opens a database and never runs SQL; the
runtime only evaluates the report against the data you provide.

The full contract is [docs/formats/data-model.md](../formats/data-model.md).

## Inputs

**rpt-studio: Import Data Model…** accepts:

| Input | What it describes |
|---|---|
| JSON Schema (draft 2020-12 subset) | Objects, arrays, required fields, `$ref`/`allOf`, date/nullable |
| JSON sample | The model is inferred from the sample (arrays merge their rows) |
| XSD | Typed elements, attributes, occurrence, simple types |
| XML sample | Elements, attributes, text and repeated siblings |
| CSV / TSV | Columns inferred from the header and the rows (RFC 4180 quoting) |
| Dataset descriptor | The neutral `*.dataset.json` form |

A typed DataSet XSD is accepted: one global element with a repeated `xs:choice`
of table elements and `xs:unique`/`xs:key`/`xs:keyref` identity constraints.
The identity constraints are shape-neutral and ignored.

Unsupported files fail with a typed message that lists the accepted inputs.
Nothing is applied when the model is invalid.

## Import a model

1. Open a reportset in the designer.
2. Run **rpt-studio: Import Data Model…** (Data model title bar, command
   palette, or the empty-state link).
3. Pick the file, then choose the data source that receives the model, or
   create a new source id.
4. The model is validated and applied to `dataSources[]` in the report. The
   **Data model** view shows the source tree.

The source is declarative and inert: a query or command text stays as
documentation, never executed. If the model is applied with validation
problems, the notification points to **Problems**.

## Map a report to a data model

**rpt-studio: Map Report to Data Model…** rebinds an imported report whose
bindings point at legacy flat tables (for example Crystal `sp_*` tables) onto a
target neutral model.

1. Open the reportset in the designer.
2. Pick the target model: an existing inline-model source of the report, or
   **Import model file…** (JSON Schema, JSON, XSD, XML, CSV/TSV) and choose or
   create the target source id.
3. The command plans an automatic mapping and shows a summary — mapped tables
   and fields, unmapped tables and fields, ambiguous candidates, type warnings
   and blocking errors:
   - tables match by normalized name; fields match within a mapped table by
     case-insensitive declared name (full column path first, then leaf name);
     more than one candidate is **ambiguous** and left unmapped — never guessed;
   - case-insensitive matching happens **at mapping time only**: the rewritten
     IR uses canonical exact-case target paths for the case-sensitive engine;
   - a type mismatch is a warning and blocks the apply until resolved; a plan
     with blocking errors is never applied.
4. Confirm **Apply mapping** (complete) or **Apply partial mapping** (unmapped
   references keep their legacy sources). The rewrite is one undoable edit
   (**Map report to data model**): bindings outside repeats become absolute
   target paths, bindings inside a repeat become alias-relative
   (`repeatAlias.Column`), expressions' `field("...")` references are rewritten
   with the same rules, and legacy sources with no remaining reference are
   removed.
5. In a project the mapping is saved as `<model_dir>/<id>.mapping.json`
   (`version: 1`, `targetSourceId`, `targetModelId`, `tableMap`, `fieldMap`,
   canonical absolute paths). In single-report mode the mapping is applied
   in-session only — there is no project to persist into.

## Project models and shared sample data

In a project (a folder with `rpt-studio.toml`), a model lives once under
`[data] model_dir` (default `models/`) as `models/<id>.model.json`, and a
report's data source can reference it by id (`dataSources[].modelRef`) instead
of embedding a copy. The workspace `.rpts` keeps `modelRef`; the designer,
validation, export and runtime materialize the model in memory, `.rptz` and the
runtime bundle embed the resolved model so they stay self-contained, and
saving restores the `modelRef`. Sample data precedence: the report's own
`sample-data.json` > project `[data] sample_data` (default `sample-data.json`)
> deterministic model-generated sample > none. See
[Project configuration](../PROJECT-CONFIG.md) and [D021](../DECISIONS.md).

## Bind fields

- Click a leaf in the **Data model** view to insert a bound Field block at the
  current placement.
- Right-click a leaf and choose **Bind Model Field to Selected Block** to bind
  the selected Field block.
- Click an array node and choose **Insert Model Repeat** to create a repeat over
  that collection.
- A field outside the selected block's scope is refused with an explanation:
  select a Repeat over its collection first.

The bound path is stored on the node (`data.fieldPath`), not in a side registry.

A leaf below a root array bound outside a Repeat (for example in a page
header) evaluates against the **first row** of that array (D022, Crystal
Reports semantics). Use a Repeat when you want to iterate every row; an
explicit numeric segment indexes an array element (0-based: `table.0.column`
reads the first row, `table.1.column` the second; out-of-range or empty stays
missing). Binding validation accepts this numeric-index form against the
model leaf; the stored `modelPath` stays the index-free path (`table.column`).

## Generate sample data

**rpt-studio: Generate Sample Data from Model** writes `sample-data.json` from
the model with deterministic values. If the file exists, the command asks before
replacing it. The data view and the preview use that file; editing it updates
both.

For a packed `.rptz`, the model and the sample live inside the container. Unpack
the reportset (**Unpack .rptz to .rpts**) to edit them as files.

## Validate bindings

**rpt-studio: Validate Bindings** checks every binding against the model and
the document:

- an unknown path is a `binding.pathUnknown` **error** (never a silent
  fallback); resolution is **exact and case-sensitive** (D023 — there is no
  case-insensitive fallback in the engine or designer); a 0-based numeric
  segment (`table.0.column`) is accepted as array element access while the
  model leaf stays `table.column`; case-insensitivity is handled at import
  with a per-importer rule: Crystal Reports and FastReport (`.frx`) are
  case-insensitive and canonicalize their bindings to the declared model case
  (scope-aware: loop alias inside a Repeat, model root outside); Stimulsoft
  (`.mrt`) canonicalizes only when `ScriptLanguage` is VB/Basic and is exact
  for C#/Platform/JavaScript/Blockly/missing; SSRS/RDL, JasperReports/JRXML,
  BIRT and DevExpress/REPX preserve exact matching and never silently map case
  mismatches; ambiguous source references stay unresolved / are an importer
  error, never a guess; `fields[].modelPath` is canonical and validated
  exactly (not case-folded);
- a schema-invalid value is an error;
- findings join the **Problems** view and carry the block id and the IR path.

**rpt-studio: Edit Data Model** opens `data-model.json`; saving it re-applies
the model. An invalid edit keeps the previous model and reports why.

## Scope and boundaries

- The model describes shape. It does not execute anything, does not connect,
  does not fetch and does not resolve host variables.
- The four external boundaries still apply: host-owned data (`hostData`),
  font licensing (`fontLicense`), foreign runtimes (`foreignRuntime`) and native
  libraries (`nativeLibrary`). A model import never widens them.
- A model is not a coverage closure: importing one does not turn an
  `OutOfScope` construct into a covered one.

## Troubleshooting

| Symptom | Action |
|---|---|
| “This reportset has no data model yet” | Import a model first |
| “Unsupported data model file” | Use JSON Schema, JSON, XSD, XML, CSV or TSV |
| The model applies with validation problems | Open **Problems**; fix the paths or the source |
| Mapping is blocked by type errors | Resolve the listed type mismatches (or map to a compatible model leaf) and run **Map Report to Data Model…** again |
| A binding fails with a case mismatch after upgrading | Re-import the legacy source (the engine is exact-case; case-insensitive importers canonicalize at import, D023) |
| A field cannot be bound | Select a Repeat over its collection first |
| The sample is not the one you expected | **Edit Sample Data** or regenerate it from the model |

See [Troubleshooting](troubleshooting.md) and [Known limitations](../KNOWN-LIMITATIONS.md).
