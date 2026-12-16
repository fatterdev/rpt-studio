// Deterministic, neutral fixtures for the PR9 performance harness.
//
// Nothing here is read from disk: the large reportset is generated from a fixed
// seed at runtime, so the repository never carries a multi-megabyte fixture and
// the proprietary corpus stays out (D018: neutral fixtures only). The canvas
// fixture is the committed `samples/blank/report.rpts` (migrated to v2 by the
// core wasm), so the first-render metric uses a real, reviewed reportset.
//
// The shape is intentionally demanding but ordinary: a long flow document of
// static paragraphs followed by a nested repeat (orders → order lines) that
// renders 10,000 rows — roughly 200 pages through the PDF writer. Generic
// names only: no customer, ERP or report inventory vocabulary.

/** A small deterministic PRNG (mulberry32). Same seed → same fixture bytes. */
export function mulberry32(seed) {
  let state = seed >>> 0;
  return function next() {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The large fixture shape. Changing a value here invalidates the baseline. */
export const LARGE_FIXTURE = Object.freeze({
  seed: 0x5eed1e,
  staticBlocks: 400,
  orders: 250,
  linesPerOrder: 40,
});

const CUSTOMERS = [
  "Northwind Trading",
  "Contoso Logistics",
  "Fabrikam Supply",
  "Tailspin Wholesale",
  "Adventure Works",
  "Wide World Importers",
];

const CITIES = ["Milan", "Turin", "Bologna", "Naples", "Genoa", "Verona"];

function pad(value, width) {
  return String(value).padStart(width, "0");
}

function round2(value) {
  return Math.round(value * 100) / 100;
}

/**
 * Builds the large neutral reportset: `{ ir, sampleData, shape }`.
 * `shape` records the generated counts (the baseline notes them).
 */
export function buildLargeFixture(options = {}) {
  const shape = { ...LARGE_FIXTURE, ...options };
  const random = mulberry32(shape.seed);

  const children = [
    { id: "docTitle", kind: "text", text: "Performance fixture" },
    {
      id: "docIntro",
      kind: "text",
      text: "Neutral generated report used by the performance harness.",
    },
  ];
  for (let i = 0; i < shape.staticBlocks; i += 1) {
    children.push({
      id: `staticBlock${pad(i, 4)}`,
      kind: "text",
      text: `Paragraph ${pad(i + 1, 4)}: the quick brown fox jumps over the lazy dog.`,
    });
  }
  children.push({
    id: "ordersBlock",
    kind: "repeat",
    repeat: { collectionPath: "orders", alias: "order" },
    children: [
      { id: "orderId", kind: "field", data: { fieldPath: "order.id" } },
      {
        id: "orderCustomer",
        kind: "field",
        data: { fieldPath: "order.customer" },
      },
      {
        id: "linesBlock",
        kind: "repeat",
        repeat: { collectionPath: "order.lines", alias: "line" },
        children: [
          { id: "lineSku", kind: "field", data: { fieldPath: "line.sku" } },
          { id: "lineQty", kind: "field", data: { fieldPath: "line.qty" } },
          { id: "linePrice", kind: "field", data: { fieldPath: "line.price" } },
        ],
      },
    ],
  });

  const ir = {
    schemaVersion: "2",
    layout: "flow",
    meta: {
      name: "Performance fixture",
      description:
        "Neutral generated reportset (PR9 benchmarks): static paragraphs plus a nested repeat.",
    },
    pageSetup: {
      size: "A4",
      margins: { top: 20, right: 20, bottom: 20, left: 20 },
      runningHeader: "Performance fixture",
      showPageNumbers: true,
    },
    fields: [],
    document: { id: "root", kind: "section", children },
    totals: [],
    losses: [],
    decisions: [],
  };

  const orders = [];
  for (let o = 0; o < shape.orders; o += 1) {
    const lines = [];
    for (let l = 0; l < shape.linesPerOrder; l += 1) {
      lines.push({
        sku: `SKU-${pad(o + 1, 4)}-${pad(l + 1, 3)}`,
        qty: 1 + Math.floor(random() * 9),
        price: round2(0.5 + random() * 120),
      });
    }
    orders.push({
      id: `ORD-${pad(o + 1, 5)}`,
      customer: CUSTOMERS[o % CUSTOMERS.length],
      city: CITIES[o % CITIES.length],
      lines,
    });
  }
  const sampleData = { reportName: "Performance fixture", orders };

  return {
    ir,
    sampleData,
    shape: {
      seed: shape.seed,
      staticBlocks: shape.staticBlocks,
      orders: shape.orders,
      linesPerOrder: shape.linesPerOrder,
      rows: shape.orders * shape.linesPerOrder,
    },
  };
}
