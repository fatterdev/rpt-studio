// DM2 — neutral data-model import and sample generation through the
// rpt-import wasm facade (docs/formats/data-model.md).
// Fixtures: samples/models/{orders.schema.json, orders.sample.json, order.xsd,
// order.xml, orders.csv, orders.dataset.json}.
const fs = require("fs");
const path = require("path");

const extRoot = path.resolve(__dirname, "..");
const wasm = require(path.join(extRoot, "vendor", "rpt-import", "rpt-import.js"));
const modelsDir = path.resolve(extRoot, "..", "samples", "models");

let failures = 0;
const check = (ok, label) => {
  console.log(`  ${ok ? "ok" : "FAIL"}  ${label}`);
  if (!ok) failures += 1;
};

const read = (name) => fs.readFileSync(path.join(modelsDir, name));
const importModel = (format, name) => JSON.parse(wasm.import_data_model(format, read(name)));
const child = (node, name) => (node.children || []).find((entry) => entry.name === name);

const irWith = (model, id = "orders", kind = "json") =>
  JSON.stringify({
    $schema:
      "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json",
    schemaVersion: "2",
    layout: "flow",
    meta: { name: "Model" },
    pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
    dataSources: [{ id, kind, model }],
    fields: [],
    document: { id: "root", kind: "section" },
    totals: [],
    losses: [],
    decisions: [],
  });

const sampleFor = (model, id = "orders", kind = "json") =>
  JSON.parse(wasm.model_sample_data(irWith(model, id, kind)));

const expectError = (label, fn, code) => {
  try {
    fn();
    check(false, `${label}: rejected (expected ${code})`);
  } catch (error) {
    const message = String(error);
    check(message.includes(code), `${label}: ${code} (${message.split("\n")[0]})`);
  }
};

// --- JSON Schema -----------------------------------------------------------
const schema = importModel("json-schema", "orders.schema.json");
check(schema.version === 1, "json-schema: contract version 1");
check(
  schema.root.name === "data" && schema.root.kind === "object",
  "json-schema: object root named data"
);
const schemaLines = child(schema.root, "lines");
check(
  schemaLines.kind === "array" && schemaLines.item.kind === "object",
  "json-schema: lines is an array of objects"
);
check(child(schemaLines.item, "sku").kind === "string", "json-schema: line.sku is a string");
check(child(schema.root, "created").kind === "date", "json-schema: format date becomes date");
check(child(schema.root, "paid").nullable === true, "json-schema: type null makes it nullable");
check(
  child(child(schema.root, "customer"), "name").label === "Customer name",
  "json-schema: title becomes the label"
);
check(
  child(schema.root, "id").sourcePath === "/properties/id",
  "json-schema: sourcePath carries the JSON Pointer"
);

// --- JSON sample -----------------------------------------------------------
const jsonSample = importModel("json-sample", "orders.sample.json");
check(jsonSample.root.kind === "array", "json-sample: root array");
const jsonRow = jsonSample.root.item;
check(
  child(jsonRow, "created").kind === "date" && child(jsonRow, "created").nullable === true,
  "json-sample: date inferred, missing row makes it nullable"
);
check(
  child(jsonRow, "lines").item.kind === "object",
  "json-sample: an empty array row keeps the item shape"
);
check(child(jsonRow, "paid").nullable === true, "json-sample: key missing from row 1 is nullable");

// --- XSD -------------------------------------------------------------------
const xsd = importModel("xsd", "order.xsd");
check(xsd.root.name === "order", "xsd: root takes the element name");
check(
  child(xsd.root, "@currency").kind === "string" && child(xsd.root, "@currency").nullable !== true,
  "xsd: a required attribute is not nullable"
);
check(child(xsd.root, "line").kind === "array", "xsd: maxOccurs unbounded becomes an array");
check(
  child(child(xsd.root, "line").item, "qty").kind === "number",
  "xsd: simpleType restriction maps to number"
);

// --- XML sample ------------------------------------------------------------
const xml = importModel("xml", "order.xml");
check(xml.root.name === "order", "xml: root element name");
check(child(xml.root, "@currency").kind === "string", "xml: attributes become @name");
check(
  child(child(xml.root, "lines"), "line").kind === "array",
  "xml: repeated siblings become an array"
);
check(child(xml.root, "id").kind === "number", "xml: text is inferred");

// --- CSV -------------------------------------------------------------------
const csv = importModel("csv", "orders.csv");
check(
  csv.root.name === "data" && csv.root.kind === "array",
  "csv: root array named data"
);
check(csv.root.item.name === "row", "csv: item object named row");
check(child(csv.root.item, "note").nullable === true, "csv: an empty cell makes the column nullable");
check(child(csv.root.item, "amount").kind === "number", "csv: numeric column");
check(child(csv.root.item, "created").kind === "date", "csv: ISO date column");

// --- TSV -------------------------------------------------------------------
const tsv = JSON.parse(wasm.import_data_model("tsv", Buffer.from("a\tb\n1\t2\n")));
check(child(tsv.root.item, "a").kind === "number", "tsv: tab delimiter is explicit");

// --- Dataset descriptor ----------------------------------------------------
const dataset = importModel("dataset", "orders.dataset.json");
check(
  dataset.root.name === "data" && dataset.root.label === "Orders",
  "dataset: root name and label"
);
check(child(dataset.root, "orders").kind === "array", "dataset: one array per table");
check(
  child(child(dataset.root, "orders").item, "created").nullable === true,
  "dataset: nullable column"
);

// --- deterministic sample --------------------------------------------------
const fixtures = [
  [schema, "data"],
  [jsonSample, "data"],
  [xsd, "order"],
  [xml, "order"],
  [csv, "data"],
  [dataset, "data"],
];
for (const [model, rootName] of fixtures) {
  const value = sampleFor(model);
  check(value[rootName] !== undefined, `sample: root key ${rootName}`);
  const lengths = [];
  const walk = (entry) => {
    if (Array.isArray(entry)) {
      lengths.push(entry.length);
      entry.forEach(walk);
    } else if (entry && typeof entry === "object") {
      Object.values(entry).forEach(walk);
    }
  };
  walk(value);
  check(
    lengths.length > 0 && lengths.every((length) => length === 2),
    `sample: every array carries two rows (${rootName})`
  );
  const again = sampleFor(model);
  check(
    JSON.stringify(value) === JSON.stringify(again),
    `sample: byte-stable for ${rootName}`
  );
}

const sample = sampleFor(schema);
check(sample.data.id === 1 && sample.data.lines[1].qty === 2, "sample: values follow the row rules");
check(sample.data.created === "2026-01-31", "sample: date value");

// --- errors ----------------------------------------------------------------
expectError(
  "unknown format",
  () => wasm.import_data_model("yaml", Buffer.from("x")),
  "model.format"
);
expectError(
  "unsupported keyword",
  () =>
    wasm.import_data_model(
      "json-schema",
      Buffer.from('{"type":"object","properties":{"x":{"patternProperties":{}}}}')
    ),
  "jsonSchema.unsupportedKeyword at /properties/x/patternProperties"
);
expectError(
  "row width",
  () => wasm.import_data_model("csv", Buffer.from("a,b\n1,2,3\n")),
  "csv.rowWidth at /line/2"
);
expectError(
  "mixed content",
  () => wasm.import_data_model("xml", Buffer.from("<order>text<id>1</id></order>")),
  "xml.mixedContent at /order"
);
expectError(
  "invalid IR",
  () => wasm.model_sample_data(JSON.stringify({ schemaVersion: "2", dataSources: [] })),
  "ir.read"
);
expectError(
  "no model",
  () => wasm.model_sample_data(irWith(null)),
  "model.sample-no-model"
);

if (failures > 0) {
  console.error(`${failures} model-import check(s) failed`);
  process.exit(1);
}
console.log("model import: all checks passed");
