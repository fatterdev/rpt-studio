// WP5 smoke: the vendored wasm evaluates a lowered script end to end.
const rt = require("../../extension/vendor/rpt-runtime/rpt-runtime.js");

const ir = {
  schemaVersion: "0",
  meta: { name: "smoke" },
  pageSetup: {
    size: "A4",
    margins: { top: 10, right: 10, bottom: 10, left: 10 },
  },
  fields: [{ path: "name", type: "string" }],
  document: { id: "root", kind: "section", children: [{ id: "fx", kind: "field" }] },
  bindings: [
    {
      nodeId: "fx",
      fieldPath: "",
      expr: { lang: "rhai", source: 'to_upper(field("name"))' },
    },
  ],
  repeats: [],
};
const data = { name: "ada" };
const value = JSON.parse(
  rt.eval_expr(JSON.stringify(ir), JSON.stringify(data), 'to_upper(field("name"))', "[]", "")
);
console.log(value === "ADA" ? "SMOKE OK" : `SMOKE FAIL: ${JSON.stringify(value)}`);
// Decimal gate (first-commit gate, EXECUTIVE-PLAN §5 WP5): the wasm links
// `decimal` — money arithmetic never rides binary64.
const money = JSON.parse(
  rt.eval_expr(
    JSON.stringify(ir),
    "{}",
    'parse_decimal("0.1") + parse_decimal("0.2")',
    "[]",
    ""
  )
);
console.log(String(money) === "0.3" ? "DECIMAL OK" : `DECIMAL FAIL: ${JSON.stringify(money)}`);
const totals = JSON.parse(rt.compute_totals(JSON.stringify(ir), JSON.stringify(data)));
console.log(`totals values: ${JSON.stringify(totals.values)}`);