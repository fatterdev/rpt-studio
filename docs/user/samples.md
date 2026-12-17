# Sample gallery

The repository ships **neutral fixtures only** — generic names, no customer
data, no proprietary reports. They are the same fixtures the tests use, so each
one demonstrates a documented behavior.

## Ready-to-open reportsets

| Fixture | What it exercises |
|---|---|
| [`samples/blank/report.rpts`](../../samples/blank/report.rpts) | A blank A4 reportset: page setup, one title text, the designer's starting point |
| [`samples/periods/report.rpts`](../../samples/periods/report.rpts) + [`sample-data.json`](../../samples/periods/sample-data.json) | A positioned report with month and quarter period groups and first-match conditional styles (PR5) |
| [`samples/demo/invoice.rpts`](../../samples/demo/invoice.rpts) + [`sample-data.json`](../../samples/demo/sample-data.json) | A flow invoice with a header table, line items, totals, notes and a running footer — the fixture behind the product screenshots |

To open one, copy the folder into a workspace and open the `.rpts` file (the
custom editor is the default), or open the folder with VS Code and click the
reportset in the **Reportsets** view.

## Data-model fixtures

| Fixture | What it exercises |
|---|---|
| [`samples/models/orders.schema.json`](../../samples/models/orders.schema.json) | JSON Schema subset with `$ref`, `allOf`, date and nullable |
| [`samples/models/orders.sample.json`](../../samples/models/orders.sample.json) | JSON sample inference: merged rows, empty array |
| [`samples/models/order.xsd`](../../samples/models/order.xsd) | Typed XSD: sequence, attributes, occurrence, simple type |
| [`samples/models/order.xml`](../../samples/models/order.xml) | XML sample: attributes, text, repeated siblings |
| [`samples/models/orders.csv`](../../samples/models/orders.csv) | RFC 4180 quoting, inferred columns |
| [`samples/models/orders.dataset.json`](../../samples/models/orders.dataset.json) | The neutral dataset descriptor |
| [`samples/models/report.dataset.xsd`](../../samples/models/report.dataset.xsd) | Typed DataSet XSD: repeated `xs:choice`, `xs:unique`/`xs:key`/`xs:keyref` |

Import one with **rpt-studio: Import Data Model…** while a reportset is open.
The neutral data-model contract is
[docs/formats/data-model.md](../formats/data-model.md).

## Legacy import fixtures

Each fixture is hand-written, uses generic field names and exercises one
importer end to end: probe, bands → repeats, typed fields, page numbers,
parameters and the dropped-object notes.

| Fixture | Import command |
|---|---|
| [`samples/rdl/order-summary.rdl`](../../samples/rdl/order-summary.rdl) | **Import SSRS Report** |
| [`samples/jrxml/order-summary.jrxml`](../../samples/jrxml/order-summary.jrxml) | **Import JasperReports Report** |
| [`samples/birt/order-summary.rptdesign`](../../samples/birt/order-summary.rptdesign) | **Import BIRT Report Design** |
| [`samples/frx/order-summary.frx`](../../samples/frx/order-summary.frx) | **Import FastReport Report** |
| [`samples/mrt/order-summary.mrt`](../../samples/mrt/order-summary.mrt) | **Import Stimulsoft Report** |
| [`samples/mrt/order-summary-json.mrt`](../../samples/mrt/order-summary-json.mrt) | **Import Stimulsoft Report** (JSON form) |
| [`samples/repx/employee-list.repx`](../../samples/repx/employee-list.repx) | **Import DevExpress Report** |

The Crystal folder is local-only: `samples/crystal/report.rpt` is gitignored so
you can drop a real report there for the local smoke test without committing it.
Never commit a proprietary report.

## What the samples are not

- They are not a complete application or a deployment template. For a
  deployable client, use **Bundle Runtime** (see [Export](export.md)).
- They are not a fidelity benchmark against a vendor product. They pin the
  documented behavior of this IR and its importers.
- They do not carry secrets, connection strings or customer data.

The full fixture inventory and the tests they drive are in
[`samples/README.md`](../../samples/README.md).

## Starter templates

The **From starter template** wizard ships invoice/statement/list fixtures in
`extension/templates/starters/` rather than under `samples/`: the installed
VSIX must carry them, while `samples/` is a repo-only reference gallery. They
are the same neutral, validated v2 documents the wizard writes.
