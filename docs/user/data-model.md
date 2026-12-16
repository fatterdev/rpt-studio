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
  fallback);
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
| A field cannot be bound | Select a Repeat over its collection first |
| The sample is not the one you expected | **Edit Sample Data** or regenerate it from the model |

See [Troubleshooting](troubleshooting.md) and [Known limitations](../KNOWN-LIMITATIONS.md).
