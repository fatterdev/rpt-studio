# Neutral data model — inputs, conventions and sample rules (D019)

A **data model** is the declared shape of a data source: the inert tree carried
in `dataSources[].model` of an `.rpts` document. The model contract (node
shape, closed kinds, name grammar, depth, `fields[].modelPath` projection) is
normative in [`rpts-v2.md`](rpts-v2.md) §9.1; this document defines the
**programmatic inputs** that produce one and the deterministic **sample data**
derived from one.

The implementation is the pure-Rust crate `crates/rpt-model-core`, exposed to
the extension by the `rpt-import-wasm` facade (`import_data_model`,
`model_sample_data`). The model is inert: it opens no connection, executes no
query and holds no values (D006/D010 unchanged), and it is optional — a
document without a model reads, validates, writes and renders exactly as
before.

## 1. Inputs

| Id | Source | Root name | Parser |
|---|---|---|---|
| `json-schema` | JSON Schema draft 2020-12, documented subset | `data` | `json_schema.rs` |
| `json-sample` | a representative JSON payload | `data` | `json_sample.rs` |
| `xsd` | XML Schema (typed DataSet) | the global element name; `dataset` when several | `xsd.rs` |
| `xml` | a representative XML document | the root element name | `xml_sample.rs` |
| `csv` | RFC 4180 comma-separated table | `data` (root array) | `csv.rs` |
| `tsv` | RFC 4180 tab-separated table | `data` (root array) | `csv.rs` |
| `dataset` | the neutral dataset descriptor (§8) | `name` (default `data`) | `dataset.rs` |

Alias accepted by `ModelFormat::from_id` and the wasm facade: `jsonschema`,
`json_schema`, `jsonsample`, `json_sample`, `xml-schema`, `xml-sample`,
`xmlsample`, `tab`, `tab-separated`, `data-set`. A format id outside the table
is `model.format` — never a guess.

All inputs are **UTF-8**. A leading BOM is stripped; empty or whitespace-only
input is `input.empty`; invalid UTF-8 is `input.encoding`.

## 2. The model contract in one screen

Every node is `{name, kind, label?, description?, nullable?, sourcePath?,
children?, item?}`:

- `kind` is the closed set `object | array | string | number | date | boolean |
  mixed`; an unknown value is a hard read error.
- `name` matches `^[A-Za-z_@][A-Za-z0-9_@-]*$` or is the reserved XML text
  segment `#text`; it never contains `.`; siblings are unique.
- `object` carries non-empty `children`; `array` carries `item`; leaves carry
  neither. `nullable` is a leaf flag. The depth is at most 32 (root = 1).
- A root array is a root node `kind: "array"` with an explicit name, so the
  sample stays a JSON object and the runtime semantics do not change.

The parsers never rename a source key silently: a property/element/header name
outside the grammar is an error with its source path. Renaming the source (or
using a dataset descriptor) is the supported way to bind a name the grammar
cannot carry.

`sourcePath` records the provenance of each node: a JSON Pointer for JSON
inputs, a local-name XPath for XSD/XML, `column N` for CSV. It is informative,
never interpreted.

## 3. JSON Schema (draft 2020-12 subset)

### Supported keywords

| Keyword | Mapping |
|---|---|
| `type` (string or array) | `object`/`array`/`string`/`number` (with `integer`)/`boolean`; `null` in the array makes the leaf nullable; several non-null kinds become the explicit `mixed` |
| `properties` | object children, in source order |
| `required` | a listed property is not nullable; a `required` name without a declared property admits any value and becomes `mixed` |
| `items` (schema) | the array item, named `item`; an array without `items` has a `mixed` item |
| `$defs` / `$ref` | local JSON Pointer refs (`#/$defs/name`); the target is compiled in place |
| `allOf` | shape merge: object properties unite, `required` is the union, array items merge, leaves keep the common kind (`date` folds into `string`); incompatible kinds are `jsonSchema.allOfConflict` |
| `oneOf` / `anyOf` | shape union: homogeneous branches merge (objects unite with keys absent from a branch nullable; `required` is the intersection), heterogeneous branches become the explicit `mixed` |
| `title` / `description` | node `label` / `description` |
| `nullable: true` | leaf nullable (OpenAPI 3.0 convention) |
| `format: "date" / "date-time" / "full-date"` | a string leaf becomes `date`; other formats are annotations |

### Ignored keywords (value constraints, no shape effect)

`$schema`, `$id`, `$comment`, `$anchor`, `$vocabulary`, `default`, `examples`,
`example`, `deprecated`, `readOnly`, `writeOnly`, `enum`, `const`, `pattern`,
`minLength`, `maxLength`, `minimum`, `maximum`, `exclusiveMinimum`,
`exclusiveMaximum`, `multipleOf`, `minItems`, `maxItems`, `uniqueItems`,
`minProperties`, `maxProperties`, `contentEncoding`, `contentMediaType`,
`contentSchema`.

### Rejected keywords (shape keywords outside the subset)

| Keyword | Why |
|---|---|
| `patternProperties` | dynamic keys have no model segment |
| `additionalProperties` (any value except `false`) | dynamic keys; `false` only restricts and is accepted |
| `propertyNames` | dynamic keys |
| `prefixItems` | tuple shape |
| `contains`, `minContains`, `maxContains` | dynamic item constraints |
| `unevaluatedProperties`, `unevaluatedItems` | dynamic keys |
| `if` / `then` / `else`, `not`, `dependentSchemas`, `dependentRequired`, `dependencies` | conditional shapes |
| `$dynamicRef`, `$recursiveRef`, `$dynamicAnchor`, `$recursiveAnchor`, `discriminator` | dynamic/anchor refs |
| any other key | `jsonSchema.unsupportedKeyword` |

### Refs and cycles

Only local JSON Pointer refs (`#`, `#/…`) resolve; a URL, a file ref or an
anchor is `jsonSchema.remoteRef`. A ref that repeats on the current compile
stack is `jsonSchema.refCycle` (a model is a finite tree). A ref that does not
resolve is `jsonSchema.ref`.

### Other rules

- The root name is `data`; the root `title`/`description` become its label and
  description.
- `true` is the unconstrained shape (`mixed`, nullable); `false` is
  `jsonSchema.falseSchema` (it admits no value).
- `type: "object"` without named properties is `jsonSchema.emptyObject`: the
  model cannot name dynamic keys.
- `type: ["string", "number"]` is the explicit `mixed`; `type: "null"` is
  `mixed` nullable.
- Keywords that do not apply to the resolved kind (e.g. `items` on an object)
  are ignored per JSON Schema semantics.
- `$defs` entries are compiled only when a ref reaches them; an unreferenced
  entry is not validated.

## 4. JSON sample

The payload is evidence, not a contract:

- The root must be an object or an array (`jsonSample.root`); it is named
  `data`. A root array becomes the root `array` node.
- Objects become `object` nodes; an empty object is `jsonSample.emptyObject`
  (no shape to infer). Keys must match the segment grammar (`jsonSample.name`).
- Arrays merge their rows: the item is the union of the row shapes; keys
  missing from some rows become nullable leaves; conflicting kinds become the
  explicit `mixed`.
- An empty array has no item evidence: it contributes an array node whose item
  is `mixed` nullable, and merging it with a non-empty row never erases the
  item shape the other row provides.
- A `null` value is absence, not a kind: an all-null key is `mixed` nullable.
- Scalars are inferred by §9: `true`/`false` → boolean, canonical numbers →
  number, `YYYY-MM-DD` dates → date, everything else → string.
- Duplicate keys in the JSON text are resolved by the JSON parser (the last
  occurrence wins); the model sees one key.

## 5. XSD

### Supported constructs

- Global `element`, `complexType`, `simpleType` (named or inline), resolved by
  local name; declaration order does not matter.
- `sequence` and `all` (nested sequences included); `element` (`name` or
  `ref` to a global element), `attribute`, `complexContent/extension`,
  `simpleContent/extension`, `annotation` (ignored).
- The typed-DataSet table set: a repeated `xs:choice` (`maxOccurs` > 1) whose
  branches are single elements. Every branch lowers to an array — a branch may
  occur zero or more times, and row order is not part of the model. A
  non-repeated choice, or a branch that groups several elements, keeps the
  `xsd.choice` error (a choice selects between shapes; a grouped branch loses
  the correlation between its elements).
- Identity constraints (`xs:unique`, `xs:key`, `xs:keyref`, on the element
  declaration or inside its type) carry no shape and are ignored, like
  `annotation`: the model has no constraint vocabulary. Their
  `selector`/`field` subtrees are not interpreted.
- `minOccurs`/`maxOccurs`: `maxOccurs` > 1 or `unbounded` wraps the element in
  an array whose item is the element shape; `maxOccurs="0"` omits the element;
  `minOccurs="0"` or `nillable="true"` makes a leaf nullable. Containers carry
  no nullable flag (their presence is the parent's rule).
- Attributes become `@name` children: `use="required"` → not nullable,
  `optional`/absent → nullable, `prohibited` → omitted. An attribute without a
  type defaults to `string`.
- `simpleContent/extension base="xs:decimal"` becomes an object with a `#text`
  leaf of the base kind plus the extension attributes.
- Namespaces are **stripped**: matching uses local names, and a type prefix is
  resolved through the in-scope namespace declarations to detect the XSD
  namespace. An unprefixed type name resolves against the schema's named types
  first, then the built-in table. Two siblings that differ only by namespace
  therefore collide (`xsd.duplicateElement`).

### Built-in simple types

| Model kind | XSD types |
|---|---|
| `string` | `string`, `normalizedString`, `token`, `language`, `Name`, `NCName`, `NMTOKEN`, `NMTOKENS`, `ID`, `IDREF`, `IDREFS`, `ENTITY`, `ENTITIES`, `anyURI`, `QName`, `NOTATION`, `duration`, `gMonth`, `gDay`, `gMonthDay`, `time`, `hexBinary`, `base64Binary` |
| `number` | `decimal`, `integer`, `nonPositiveInteger`, `negativeInteger`, `long`, `int`, `short`, `byte`, `nonNegativeInteger`, `unsignedLong`, `unsignedInt`, `unsignedShort`, `unsignedByte`, `positiveInteger`, `float`, `double` |
| `date` | `date`, `dateTime`, `gYear`, `gYearMonth` |
| `boolean` | `boolean` |
| `mixed` | `anySimpleType` |

An unknown built-in or named type is `xsd.unknownType`.

### Root selection

- One global element → the model root is that element (its name and shape).
- Several global elements → the typed-DataSet shape: the root is the object
  `dataset` and each element becomes an array (rows) of its element shape,
  item named after the element. This is the only supported multi-root form;
  it keeps a DataSet's tables iterable.

### Rejected constructs

`xs:any` (`xsd.any`), `xs:anyAttribute` (`xsd.anyAttribute`), a non-repeated
`xs:choice` or one with grouped branches (`xsd.choice`), `xs:group`
(`xsd.group`), `xs:attributeGroup` (`xsd.attributeGroup`), `xs:list`/`xs:union`
(`xsd.unsupportedSimpleType`), complex-content restriction (`xsd.restriction`),
mixed content (`xsd.mixedContent`), several content models
(`xsd.unsupportedContent`), `xs:anyType` or no type (`xsd.anyType`), an empty
complex type (`xsd.emptyComplexType`), duplicate sibling names
(`xsd.duplicateElement`), invalid occurrences (`xsd.occurs`), an unknown element
ref (`xsd.unknownElement`).

## 6. XML sample

- The root element name is the model root name.
- Attributes become `@name` children; element text becomes a `#text` leaf.
- An element with only text is a **leaf** with the inferred kind (§9); text
  plus attributes is an **object** with the `@name` children and `#text`.
- Repeated sibling elements become one `array` whose item is the merged shape
  of the siblings (missing keys become nullable).
- An empty element has no evidence: it is `mixed` nullable.
- An element with both non-whitespace text and child elements is
  `xml.mixedContent` (mixed content has no single shape).
- Children are emitted attributes first, then `#text`, then element groups in
  first-seen order. Element text is trimmed before inference.
- Namespaces are stripped (local names). Same-named siblings in different
  namespaces merge; two attributes whose local names collide are
  `xml.duplicateName`.

## 7. CSV and TSV

- The first record is the header; every later record is a row. Records end at
  CRLF, LF or CR. Quoted fields may contain the delimiter, `""` (a literal
  quote) and line breaks (RFC 4180). A quote inside an unquoted field, text
  after a closing quote, or an unterminated quote is `csv.quote`.
- Header cells are trimmed and must match the segment grammar
  (`csv.headerName`); duplicates are `csv.duplicateHeader`. A blank line is a
  record: in a multi-column file it is `csv.rowWidth` (never silently
  dropped).
- Column kinds are inferred from the non-empty cells (§9). An empty cell
  makes the column nullable; a column with no evidence is `mixed` nullable.
  Conflicting kinds are `mixed`; `date` + `string` folds to `string`.
- The root is an array named `data`; the item is the object `row` with one
  leaf per column, in header order. `sourcePath` is `/columns/N`.

## 8. Dataset descriptor

The smallest neutral contract for a host that already holds a typed
DataSet/ORM:

```json
{
  "version": 1,
  "name": "data",
  "label": "Orders",
  "description": "Optional",
  "tables": [
    {
      "name": "orders",
      "label": "Orders",
      "description": "Optional",
      "columns": [
        { "name": "id", "type": "number" },
        { "name": "created", "type": "date", "nullable": true },
        { "name": "customer", "type": "string", "label": "Customer" }
      ]
    }
  ]
}
```

Rules:

- `version` is `1` when present (a newer version is `dataset.version`).
- `name` defaults to `data` and must match the segment grammar
  (`dataset.name`); `tables` is non-empty (`dataset.tables`).
- A table needs `name` (`dataset.tableName`, unique: `dataset.duplicateTable`)
  and non-empty `columns` (`dataset.columns`).
- A column needs `name` (`dataset.columnName`, unique in its table:
  `dataset.duplicateColumn`) and a leaf `type` (`dataset.columnType`):
  `string | number | date | boolean | mixed`. `nullable` is a boolean,
  default `false` (`dataset.nullable`).
- Unknown keys at any level are `dataset.unknownKey`; a non-object table or
  column is `dataset.table` / `dataset.column`.
- The model is always the root object `name` with one **array per table**
  (item object `row`, one leaf per column), so a single table stays uniform
  with the multi-table case. Tables are flat: a column cannot be an object or
  an array.

## 9. Scalar inference (JSON sample, XML sample, CSV/TSV)

| Kind | Rule |
|---|---|
| `boolean` | `true`/`false`, case-insensitive |
| `number` | `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?` — no leading zeros, no `+`, no thousands separators, no `.5`/`1.` |
| `date` | exactly `YYYY-MM-DD`, a real calendar day (years 1–9999) |
| `string` | everything else |

A column/sibling group folds `date` into `string` when both appear; every
other conflict is the explicit `mixed`.

## 10. Sample rules

`model_sample_data(model)` returns one JSON object keyed by the model root
name, so a root array stays an object:

- every array carries **two rows**, nested arrays included;
- `string` → the node `label`, else the segment name without the XML sigils
  (`@id` → `id`, `#text` → `text`);
- `number` → the 1-based row index (1, 2);
- `date` → `2026-01-31`;
- `boolean` → `true` on row 1, `false` on row 2;
- `mixed` → the string value;
- nullable leaves still receive a value: nullability describes possibility,
  not the sample.

The output is deterministic and byte-stable (`model_sample_data_json` is
prettified with a trailing newline, the `sample-data.json` shape). The golden
test lives in `crates/rpt-model-core/tests/golden_sample.rs`.

`ir_sample_data(ir)` merges the sample of every `dataSources[].model` in
declaration order, keyed by root name. Several models are legal when their
root names differ; a collision is `model.sample-collision` (never a silent
override). A document with no model is `model.sample-no-model` — the
`sample-data.json` file remains the source in that case.

## 11. Error codes

`ModelError { code, path, message }`; `Display` is `code at path: message`
(the document root prints as `/`). Codes are stable:

| Code | Meaning |
|---|---|
| `input.empty` / `input.encoding` | no content / not UTF-8 |
| `json.syntax` | the JSON text does not parse |
| `model.depth` | the model would nest deeper than 32 |
| `model.format` / `model.serialize` | the facade was given an unknown format id / the model did not serialize |
| `model.sample-no-model` / `model.sample-collision` | IR sample preconditions |
| `jsonSchema.unsupportedKeyword` | shape keyword outside the subset |
| `jsonSchema.type` / `jsonSchema.invalid` | bad `type` token / malformed keyword value |
| `jsonSchema.name` | a property name outside the segment grammar |
| `jsonSchema.emptyObject` | an object schema without named properties |
| `jsonSchema.falseSchema` | the `false` schema |
| `jsonSchema.remoteRef` / `jsonSchema.ref` / `jsonSchema.refCycle` | ref outside the local subset / unresolvable / recursive |
| `jsonSchema.allOfConflict` | `allOf` combines incompatible kinds |
| `jsonSample.root` / `jsonSample.emptyObject` / `jsonSample.name` | sample preconditions |
| `xsd.syntax` / `xsd.root` | XML text / root is not `xs:schema` |
| `xsd.name` | element/attribute name outside the grammar |
| `xsd.invalid` | a malformed construct (e.g. both inline types) |
| `xsd.anyType` / `xsd.unknownType` / `xsd.unknownElement` | missing/unknown type or ref |
| `xsd.occurs` | malformed `minOccurs`/`maxOccurs` |
| `xsd.any` / `xsd.anyAttribute` / `xsd.choice` / `xsd.group` / `xsd.attributeGroup` | unsupported constructs |
| `xsd.restriction` / `xsd.mixedContent` / `xsd.unsupportedContent` / `xsd.unsupportedElement` | unsupported shape constructs |
| `xsd.unsupportedSimpleType` / `xsd.simpleTypeBase` | `list`/`union` / a restriction without one base |
| `xsd.emptyComplexType` / `xsd.duplicateElement` | empty complex type / duplicate sibling |
| `xml.syntax` / `xml.root` / `xml.name` / `xml.attributeName` | XML text / no root / bad names |
| `xml.depth` | the XML source nests deeper than the parser-stack cap (128); rejected before the recursive parser runs |
| `xml.mixedContent` / `xml.duplicateName` | text + elements / namespace collision |
| `csv.header` / `csv.headerName` / `csv.duplicateHeader` | header preconditions |
| `csv.rowWidth` / `csv.quote` | record width / RFC 4180 quoting |
| `dataset.root` / `dataset.version` / `dataset.tables` | descriptor preconditions |
| `dataset.name` / `dataset.tableName` / `dataset.columnName` | name grammar |
| `dataset.duplicateTable` / `dataset.duplicateColumn` | duplicate names |
| `dataset.table` / `dataset.column` / `dataset.columns` | non-object entries / empty columns |
| `dataset.columnType` / `dataset.nullable` / `dataset.unknownKey` / `dataset.invalid` | column contract |

## 12. Wasm facade

`crates/rpt-import-wasm` exposes:

```ts
import_data_model(format: string, bytes: Uint8Array): string // DataModel JSON
model_sample_data(irJson: string): string                    // sample JSON, pretty + "\n"
```

`import_data_model` resolves the format id (§1) and returns the model JSON
(`{version, root}`, `rpts-v2` §9.1). `model_sample_data` reads a v2 document and
merges every `dataSources[].model` into the sample. Both
reject with a string `code at path: message`; `model_sample_data` reports
`ir.syntax` / `ir.read` for an unreadable document. The extension test
`extension/scripts/test-modelImport.cjs` checks the round trip and the sample
through the vendored Node wasm.

The MCP server exposes the same parser as the `import_data_model` tool
([`../MCP.md`](../MCP.md) §2): it attaches the parsed model to
`dataSources[].model`, optionally projects its leaves into `fields[]`, and
returns the deterministic sample. The seven importers build their sources'
models from each source's declared data contract (CE2 / DM4) — the model always
comes from a real declaration, never from a guessed shape.

## 13. Scope

- Remote refs, anchors and dynamic refs are out of the JSON Schema subset.
- JSON Schema keywords are checked on the schemas that participate in the
  model; an unreferenced `$defs` entry is not compiled.
- XSD namespaces are stripped, not modeled; a schema that relies on two
  same-named siblings in different namespaces is rejected by the duplicate
  check.
- The CSV/TSV parsers do not support custom quote characters or delimiter
  sniffing.
- The sample is a shape witness, not a data generator: it carries no business
  values and no randomness.
