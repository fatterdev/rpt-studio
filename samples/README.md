# Samples

Neutral fixtures only (upstream/public `.rpt`, minimal IR projects).

Do not commit proprietary customer reports.

## crystal/

Local-only real-report smoke folder: `report.rpt` is gitignored (`*.rpt`). Drop a real
report here to exercise `extension/scripts/test-import.cjs` locally; CI skips the check
when the file is absent. Never commit the binary.

## rdl/

Committed neutral fixture: `order-summary.rdl` (hand-written, generic field names).
Exercises the SSRS import smoke path end to end - probe, tablix  repeat, typed
dataset fields, parameter binding, page header/footer, dropped-object notes. No
customer data, no vendor-internal names.

## jrxml/

Committed neutral fixture: `order-summary.jrxml` (hand-written, generic field
names, JasperReports ≤6.x shape). Exercises the Jasper import smoke path end to
end - probe, detail band  repeat (collection inferred from the queryString FROM
clause), typed fields, parameter in the running header, `$V{PAGE_NUMBER}`, named
styles, dropped-object notes (image, compound expression). No customer data, no
vendor-internal names.

## birt/

Committed neutral fixture: `order-summary.rptdesign` (hand-written, generic
field names, ROM shape). Exercises the BIRT import smoke path end to end -
probe, table detail rows  repeat (columnBindings resolved, `Total.sum`
aggregate approximated to its field), typed data set columns, scalar parameter,
text-only page header with `auto-text` page number, named style, dropped-object
notes (chart, group). No customer data, no vendor-internal names.

## frx/

Committed neutral fixture: `order-summary.frx` (hand-written, generic field
names, FastReport .NET band XML). Exercises the FRX import smoke path end to
end - probe (distinct from RDL despite the shared `Report` root), DataBand 
repeat with alias-prefixed bindings, `[PageN]` page numbers, `Total` aggregate
approximated to its field, parameter binding, named style, dropped-object notes
(picture). No customer data, no vendor-internal names.

## mrt/

Committed neutral fixtures: `order-summary.mrt` (XML `StiSerializer` form) and
`order-summary-json.mrt` (JSON form, converted into the XML model on import).
Exercises the MRT import smoke path end to end - probe, ReportUnit-driven page
setup, DataBand  repeat with alias-prefixed bindings, `{PageNumber}` page
numbers, variable usages resolved individually, group bands mapped with the
grouping reported, dropped-object notes. No customer data, no vendor-internal
names.

## repx/

Committed neutral fixture: `employee-list.repx` (hand-written, generic field
names, XtraReports layout serializer shape). Exercises the DevExpress import
smoke path end to end - probe, DetailBand  repeat with alias-prefixed
`ExpressionBindings`/`DataBindings`, hundredths-of-inch page setup, `XRPageInfo`
page numbers, group fields reported, style resolution (ARGB colors, fonts),
dropped-object notes. No customer data, no vendor-internal names.

## periods/

Committed neutral fixture for PR5 (`report.rpts` + `sample-data.json`,
hand-written, generic field names): a positioned report whose repeat carries
month and quarter period groups and a field with first-match conditional style
rules. It drives `crates/rpt-runtime-core/tests/periods_styles.rs` (HTML and PDF
parity) and the designer mirror `extension/scripts/test-periodsStyles.cjs`. No
customer data, no vendor-internal names.

## demo/

Committed neutral fixture for the product screenshots and the site example
(`invoice.rpts` + `sample-data.json`, hand-written, generic names): a flow v2
invoice with a header table, line items, totals, notes and a running footer.
The line items are static text; the header, customer and totals use the sample
data. No customer data, no vendor-internal names.

## models/

Committed neutral fixtures for the neutral data model (D019,
`docs/formats/data-model.md`): `orders.schema.json` (JSON Schema subset with
`$ref`/`allOf`/date/nullable), `orders.sample.json` (inference, merged rows,
empty array), `order.xsd` (typed XSD: sequence, attributes, occurrence,
simpleType), `order.xml` (attributes, text, repeated siblings), `orders.csv`
(RFC 4180 quoting, inferred columns) and `orders.dataset.json` (the neutral
dataset descriptor). They drive `cargo test -p rpt-model-core` and
`extension/scripts/test-modelImport.cjs`.
