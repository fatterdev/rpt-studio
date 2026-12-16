// canvasOps unit tests (v2, D015 / WP20): inline data/repeat/condition, the
// unbound states, duplicate id minting (children, table cells, group bands),
// grid authoring at the exact micrometre quantum, history and purity.
const fs = require("fs");
const path = require("path");
const os = require("os");

const extRoot = path.resolve(__dirname, "..");
const esbuild = require(path.join(extRoot, "node_modules", "esbuild"));
const out = path.join(os.tmpdir(), "rpt-canvasops-test.js");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "canvasOps.ts")],
  bundle: true,
  format: "cjs",
  outfile: out,
  logLevel: "silent",
});

const { applyOp, resolveTarget, nextNodeId, findNode, History, locateNode, insertFrameFor } =
  require(out);

let failed = 0;
const check = (name, cond) => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}`);
  if (!cond) failed++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// blankIr comes from src/ir.ts — bundle it the same way.
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "ir.ts")],
  bundle: true,
  format: "cjs",
  outfile: out.replace(".js", "-ir.js"),
  logLevel: "silent",
});
const irMod = require(out.replace(".js", "-ir.js"));

// --- fixtures ------------------------------------------------------------
const frame = (x = 0, y = 0, width = 40, height = 10) => ({ x, y, width, height });
const base = () => {
  const ir = irMod.blankIr();
  // A4 210mm − 15+15 margins = 180mm content; root and section share the box.
  ir.pageSetup.margins = { top: 20, right: 15, bottom: 20, left: 15 };
  ir.document.frame = { x: 0, y: 0, width: 180, height: 257 };
  ir.document.children = [
    {
      id: "section-1",
      kind: "section",
      frame: { x: 0, y: 0, width: 180, height: 257 },
      children: [
        { id: "text-1", kind: "text", text: "Hello", frame: frame() },
        { id: "field-1", kind: "field", frame: frame(0, 10), data: { fieldPath: "order.total" } },
      ],
    },
  ];
  ir.fields = [{ path: "order.total", type: "number" }];
  return ir;
};

// --- insert --------------------------------------------------------------
{
  const ir = base();
  const r = applyOp(ir, { op: "insert", block: "Text", parentId: null, index: null });
  check("insert: ok", r.ok);
  check("insert: deterministic id n1", r.createdId === "n1");
  check("insert: appended at root end", eq(r.ir.document.children.map((n) => n.id), ["section-1", "n1"]));

  const section = applyOp(r.ir, { op: "insert", block: "Section", parentId: null, index: null });
  const field = applyOp(section.ir, { op: "insert", block: "Field", parentId: section.createdId, index: null });
  const fieldNode = findNode(field.ir, field.createdId);
  check("insert Field: unbound state has no data", fieldNode?.data === undefined);

  const repeat = applyOp(field.ir, { op: "insert", block: "Repeat", parentId: section.createdId, index: 0 });
  const repeatNode = findNode(repeat.ir, repeat.createdId);
  check("insert Repeat: no repeat until both paths exist", repeatNode?.kind === "repeat" && repeatNode?.repeat === undefined && eq(repeatNode?.children, []));

  const conditional = applyOp(repeat.ir, { op: "insert", block: "Conditional", parentId: "section-1", index: null });
  const conditionalNode = findNode(conditional.ir, conditional.createdId);
  check("insert Conditional: no condition until fieldPath exists", conditionalNode?.condition === undefined && eq(conditionalNode?.children, []));

  const image = applyOp(conditional.ir, { op: "insert", block: "Image", parentId: null, index: null });
  check("insert Image: no image data (empty placement)", findNode(image.ir, image.createdId)?.image === undefined);

  const barcode = applyOp(image.ir, { op: "insert", block: "Barcode", parentId: null, index: null });
  const barcodeNode = findNode(barcode.ir, barcode.createdId);
  check("insert Barcode: symbology def, no data", barcodeNode?.barcode?.symbology === "code128" && barcodeNode?.data === undefined);

  const checkbox = applyOp(barcode.ir, { op: "insert", block: "Checkbox", parentId: null, index: null });
  const checkboxNode = findNode(checkbox.ir, checkbox.createdId);
  check("insert Checkbox: empty def, no data", eq(checkboxNode?.checkbox, {}) && checkboxNode?.data === undefined);

  const crosstab = applyOp(checkbox.ir, { op: "insert", block: "Crosstab", parentId: null, index: null });
  check("insert Crosstab: draft def", findNode(crosstab.ir, crosstab.createdId)?.crosstab?.agg === "sum");
  const chart = applyOp(crosstab.ir, { op: "insert", block: "Chart", parentId: null, index: null });
  check("insert Chart: draft def", findNode(chart.ir, chart.createdId)?.chart?.kind === "bar");
  const table = applyOp(chart.ir, { op: "insert", block: "Table", parentId: null, index: null });
  const tableNode = findNode(table.ir, table.createdId);
  check(
    "insert Table: cell subtrees carry positioned frames",
    !!tableNode?.table &&
      tableNode.table.rows.every((row) =>
        row.cells.every((cell) => cell.children.every((child) => child.frame !== undefined))
      )
  );

  const badParent = applyOp(chart.ir, { op: "insert", block: "Text", parentId: "nope", index: null });
  check("insert into unknown parent fails", !badParent.ok && badParent.ir === chart.ir);
  const notContainer = applyOp(chart.ir, { op: "insert", block: "Text", parentId: "text-1", index: null });
  check("insert under non-container fails", !notContainer.ok && notContainer.ir === chart.ir);
  check("nextNodeId advances deterministically", nextNodeId(chart.ir) === "n11");
}

// --- insert placement + field binding (WP25) -----------------------------
{
  const ir = base();
  const r = applyOp(ir, {
    op: "insert",
    block: "Field",
    parentId: "section-1",
    index: 1,
    frame: { x: 12.5, y: 20, width: 60, height: 8 },
    fieldPath: "customer.name",
  });
  const node = findNode(r.ir, r.createdId);
  check(
    "insert: explicit frame copied onto the positioned node",
    eq(node?.frame, { x: 12.5, y: 20, width: 60, height: 8 })
  );
  check("insert: fieldPath binds in the same op", node?.data?.fieldPath === "customer.name");
  check("insert: one op mints one created id", r.ok && r.createdId === "n1");
  check("insert: the source IR is untouched (one op, one snapshot)", ir.document.children[0].children.length === 2);

  const flow = irMod.blankIr();
  flow.layout = "flow";
  delete flow.document.frame;
  delete flow.document.children[0].frame;
  const flowInsert = applyOp(flow, {
    op: "insert",
    block: "Text",
    parentId: null,
    index: null,
    frame: { x: 5, y: 5, width: 5, height: 5 },
  });
  check("insert: flow documents ignore the frame", findNode(flowInsert.ir, flowInsert.createdId)?.frame === undefined);

  const blankPath = applyOp(ir, { op: "insert", block: "Field", parentId: null, index: null, fieldPath: "   " });
  check("insert: blank fieldPath leaves the field unbound", findNode(blankPath.ir, blankPath.createdId)?.data === undefined);

  const textPath = applyOp(ir, { op: "insert", block: "Text", parentId: null, index: null, fieldPath: "customer.name" });
  check("insert: fieldPath only binds field nodes", findNode(textPath.ir, textPath.createdId)?.data === undefined);
}

// --- DM3: insert a Repeat with its collection in one op -------------------
{
  const ir = base();
  const r = applyOp(ir, {
    op: "insert",
    block: "Repeat",
    parentId: null,
    index: null,
    collectionPath: "data.lines",
    alias: "line",
  });
  const node = findNode(r.ir, r.createdId);
  check(
    "insert Repeat: collection + alias land in one op",
    r.ok && node?.repeat?.collectionPath === "data.lines" && node?.repeat?.alias === "line"
  );
  const half = applyOp(ir, {
    op: "insert",
    block: "Repeat",
    parentId: null,
    index: null,
    collectionPath: "data.lines",
  });
  check("insert Repeat: a collection without an alias is refused", !half.ok && half.ir === ir);
  const aliasOnly = applyOp(ir, {
    op: "insert",
    block: "Repeat",
    parentId: null,
    index: null,
    alias: "line",
  });
  check("insert Repeat: an alias without a collection is refused", !aliasOnly.ok);
  const textCollection = applyOp(ir, {
    op: "insert",
    block: "Text",
    parentId: null,
    index: null,
    collectionPath: "data.lines",
    alias: "line",
  });
  check(
    "insert Text: collection props are ignored",
    textCollection.ok &&
      findNode(textCollection.ir, textCollection.createdId)?.repeat === undefined
  );
  const framed = applyOp(ir, {
    op: "insert",
    block: "Repeat",
    parentId: null,
    index: null,
    frame: { x: 5, y: 6, width: 70, height: 20 },
    collectionPath: "data.lines",
    alias: "line",
  });
  check(
    "insert Repeat: the positioned frame rides the same op",
    eq(findNode(framed.ir, framed.createdId)?.frame, { x: 5, y: 6, width: 70, height: 20 })
  );
  check(
    "insert Repeat: the source IR is untouched",
    ir.document.children.length === 1 && ir.document.children[0].children.length === 2
  );
}

// --- DM3: setDataSource upsert --------------------------------------------
{
  const ir = base();
  const model = {
    version: 1,
    root: { name: "data", kind: "object", children: [{ name: "id", kind: "number" }] },
  };
  const added = applyOp(ir, { op: "setDataSource", id: "orders", kind: "json", model });
  check(
    "setDataSource: adds a source",
    added.ok &&
      added.ir.dataSources.length === 1 &&
      added.ir.dataSources[0].model?.root.name === "data"
  );
  const updated = applyOp(added.ir, {
    op: "setDataSource",
    id: "orders",
    kind: "csv",
    description: "Rows",
  });
  check(
    "setDataSource: updates kind/description and keeps the model",
    updated.ok &&
      updated.ir.dataSources[0].kind === "csv" &&
      updated.ir.dataSources[0].description === "Rows" &&
      !!updated.ir.dataSources[0].model
  );
  const cleared = applyOp(updated.ir, { op: "setDataSource", id: "orders", model: null });
  check(
    "setDataSource: null removes the model",
    cleared.ok && cleared.ir.dataSources[0].model === undefined
  );
  const blankId = applyOp(ir, { op: "setDataSource", id: "   " });
  check("setDataSource: an empty id is refused", !blankId.ok && blankId.ir === ir);
  check("setDataSource: the source IR is untouched", ir.dataSources.length === 0);
}

// --- locateNode ----------------------------------------------------------
{
  const ir = base();
  check("locateNode: root child", eq(locateNode(ir, "section-1"), { parentId: null, index: 0 }));
  check("locateNode: nested child", eq(locateNode(ir, "field-1"), { parentId: "section-1", index: 1 }));
  check("locateNode: unknown id", locateNode(ir, "nope") === undefined);
}

// --- insertFrameFor (deterministic gap placement, WP25) ------------------
{
  const ir = base(); // root content box 180 × 257
  ir.document.children = [
    { id: "a", kind: "text", text: "a", frame: { x: 5, y: 5, width: 40, height: 10 } },
    { id: "b", kind: "text", text: "b", frame: { x: 5, y: 20, width: 40, height: 10 } },
  ];
  check(
    "insertFrameFor: root append lands below the last child",
    eq(insertFrameFor(ir, null, null), { x: 5, y: 32, width: 40, height: 10 })
  );
  check(
    "insertFrameFor: index 0 copies the first sibling's origin",
    eq(insertFrameFor(ir, null, 0), { x: 5, y: 5, width: 40, height: 10 })
  );
  check(
    "insertFrameFor: index > 0 lands below the previous sibling",
    eq(insertFrameFor(ir, null, 2), { x: 5, y: 32, width: 40, height: 10 })
  );
  check(
    "insertFrameFor: anchor lands 2 mm below the anchor",
    eq(insertFrameFor(ir, null, 1, "a"), { x: 5, y: 17, width: 40, height: 10 })
  );
  check("insertFrameFor: flow documents have no frame", insertFrameFor({ ...ir, layout: "flow" }, null, 0) === undefined);

  const empty = { ...ir, document: { ...ir.document, children: [] } };
  check(
    "insertFrameFor: empty parent starts at 0,0",
    eq(insertFrameFor(empty, null, null), { x: 0, y: 0, width: 40, height: 10 })
  );

  const clampIr = base();
  clampIr.document.children = [{ id: "c", kind: "text", text: "c", frame: { x: 150, y: 250, width: 60, height: 20 } }];
  check(
    "insertFrameFor: clamped inside the parent box",
    eq(insertFrameFor(clampIr, null, null), { x: 140, y: 247, width: 40, height: 10 })
  );

  const container = base(); // section-1 box 180 × 257 with text-1 (0,0) + field-1 (0,10)
  check(
    "insertFrameFor: container box + previous sibling",
    eq(insertFrameFor(container, "section-1", 2), { x: 0, y: 22, width: 40, height: 10 })
  );

  const narrow = base();
  narrow.document.children = [
    { id: "narrow", kind: "section", frame: { x: 10, y: 12, width: 30, height: 20 }, children: [] },
  ];
  check(
    "insertFrameFor: child coordinates are parent-relative (no parent offset)",
    eq(insertFrameFor(narrow, "narrow", null), { x: 0, y: 0, width: 30, height: 10 })
  );

  const frameless = base();
  frameless.document.children = [{ id: "noFrame", kind: "section", children: [] }];
  check(
    "insertFrameFor: missing parent frame falls back to DEFAULT_FRAME",
    eq(insertFrameFor(frameless, "noFrame", null), { x: 0, y: 0, width: 40, height: 10 })
  );

  const rounding = base();
  rounding.document.children = [
    { id: "r", kind: "text", text: "r", frame: { x: 1.23456, y: 10.11111, width: 10, height: 2.22222 } },
  ];
  check(
    "insertFrameFor: 3-decimal mm contract",
    eq(insertFrameFor(rounding, null, 1), { x: 1.235, y: 14.333, width: 40, height: 10 })
  );
}

// --- resolveTarget -------------------------------------------------------
{
  const ir = base();
  const inside = resolveTarget(ir, "section-1");
  check("target: container selection → inside its end", eq(inside, { parentId: "section-1", index: null }));
  const after = resolveTarget(ir, "text-1");
  check("target: leaf selection → sibling right after", eq(after, { parentId: "section-1", index: 1 }));
  const root = resolveTarget(ir, null);
  check("target: no selection → end of document", eq(root, { parentId: null, index: null }));
}

// --- wrap (WP30 Outline action) ------------------------------------------
{
  const ir = base();
  const r = applyOp(ir, {
    op: "wrap",
    id: "field-1",
    block: "Repeat",
    repeat: { collectionPath: "orders", alias: "order" },
  });
  check("wrap: ok and one new wrapper id", r.ok && r.createdId === "n1");
  const section = r.ir.document.children[0];
  check(
    "wrap: the wrapper replaces the node in the same slot",
    eq(section.children?.map((n) => n.id), ["text-1", "n1"])
  );
  const wrapper = findNode(r.ir, "n1");
  check(
    "wrap: the repeat spec rides the same op",
    wrapper?.kind === "repeat" &&
      wrapper?.repeat?.collectionPath === "orders" &&
      wrapper?.repeat?.alias === "order"
  );
  check(
    "wrap: the original becomes the only child",
    eq(wrapper?.children?.map((n) => n.id), ["field-1"])
  );
  check(
    "wrap: the wrapper takes the old frame",
    eq(wrapper?.frame, { x: 0, y: 10, width: 40, height: 10 })
  );
  check(
    "wrap: the child is re-origined at the parent content box",
    eq(wrapper?.children?.[0]?.frame, { x: 0, y: 0, width: 40, height: 10 })
  );
  check(
    "wrap: the source IR is untouched (one op, one snapshot)",
    ir.document.children[0].children.length === 2 &&
      findNode(ir, "n1") === undefined &&
      ir.document.children[0].children[1].id === "field-1"
  );

  const nested = applyOp(ir, {
    op: "wrap",
    id: "section-1",
    block: "Conditional",
    condition: { fieldPath: "order.total", operator: "truthy" },
  });
  const conditional = findNode(nested.ir, nested.createdId);
  check(
    "wrap: a container keeps its whole subtree",
    conditional?.condition?.fieldPath === "order.total" &&
      conditional?.children?.[0]?.id === "section-1" &&
      conditional?.children?.[0]?.children?.length === 2
  );

  const bad = applyOp(ir, { op: "wrap", id: "nope", block: "Repeat" });
  check("wrap: unknown node fails without a snapshot", !bad.ok && bad.ir === ir);

  const flow = irMod.blankIr();
  flow.layout = "flow";
  delete flow.document.frame;
  delete flow.document.children[0].frame;
  const flowWrap = applyOp(flow, {
    op: "wrap",
    id: "section-1",
    block: "Repeat",
    repeat: { collectionPath: "items", alias: "item" },
  });
  const flowWrapper = findNode(flowWrap.ir, flowWrap.createdId);
  check(
    "wrap: flow documents carry no frames",
    flowWrap.ok && flowWrapper?.frame === undefined && flowWrapper?.children?.[0]?.frame === undefined
  );
}

// --- move ----------------------------------------------------------------
{
  const ir = base();
  ir.document.children[0].children.push({ id: "text-2", kind: "text", text: "World", frame: frame() });
  const r = applyOp(ir, { op: "move", id: "text-1", parentId: "section-1", index: 2 });
  check("move: forward reorder", eq(r.ir.document.children[0].children?.map((n) => n.id), ["field-1", "text-1", "text-2"]));
  const r1b = applyOp(ir, { op: "move", id: "field-1", parentId: "section-1", index: 0 });
  check("move: backward reorder to gap 0", eq(r1b.ir.document.children[0].children?.map((n) => n.id), ["field-1", "text-1", "text-2"]));
  const r2 = applyOp(r.ir, { op: "move", id: "text-2", parentId: null, index: 0 });
  check("move: transfer to root at gap 0", r2.ok && r2.ir.document.children[0].id === "text-2");
  const r3 = applyOp(r2.ir, { op: "move", id: "section-1", parentId: "field-1", index: null });
  check("move: cycle guard refuses self/descendant parent", !r3.ok);
  const r4 = applyOp(r2.ir, { op: "move", id: "nope", parentId: null, index: null });
  check("move: unknown node fails", !r4.ok);
}

// --- remove (no registry purge; ledger/totals untouched) ------------------
{
  const ir = base();
  ir.document.children[0].children.push({
    id: "rep-1",
    kind: "repeat",
    frame: frame(),
    repeat: { collectionPath: "orders", alias: "order" },
    children: [{ id: "field-2", kind: "field", frame: frame(), data: { fieldPath: "order.id" } }],
  });
  ir.losses = [
    { catalogId: "loss.geometry.positions", status: "open", sourceRef: "rep-1", occurrenceId: "658feffb8915f4a4", payload: "{x:10,y:20}", nodeIds: ["rep-1"] },
    { catalogId: "loss.data.connections", status: "outOfScope", sourceRef: "sql-1", occurrenceId: "20ee59616c198a2d", message: "hostData", nodeIds: [] },
  ];
  ir.decisions = [
    { occurrenceId: "658feffb8915f4a4", catalogId: "loss.geometry.positions", sourceRef: "rep-1", patch: { frame: { x: 10, y: 20 } } },
    { occurrenceId: "aaaaaaaaaaaaaaaa", catalogId: "loss.kind.chart", sourceRef: "chart-1", patch: {} },
  ];
  ir.totals = [{ id: "t1", kind: "sum", fieldPath: "order.total", scope: "report" }];

  const r = applyOp(ir, { op: "remove", id: "rep-1" });
  check("remove: node detached with its inline subtree", r.ok && !r.ir.document.children[0].children?.some((n) => n.id === "rep-1" || n.id === "field-2"));
  check("remove: losses untouched (deep equal)", eq(r.ir.losses, ir.losses));
  check("remove: orphan decision conserved", r.ir.decisions.length === 2);
  check("remove: totals untouched", eq(r.ir.totals, ir.totals));

  const r2 = applyOp(ir, { op: "remove", id: "nope" });
  check("remove: unknown node fails", !r2.ok);
}

// --- duplicate (children, table cells, group bands) -----------------------
{
  const ir = base();
  ir.document.children[0].children = [
    {
      id: "rep-1",
      kind: "repeat",
      frame: frame(),
      repeat: {
        collectionPath: "rows",
        alias: "row",
        groups: [
          {
            id: "byRegion",
            keyPath: "row.region",
            sortDir: "asc",
            header: { id: "band-h", kind: "section", frame: frame(), children: [] },
            footer: { id: "band-f", kind: "section", frame: frame(), children: [] },
          },
        ],
      },
      children: [
        { id: "field-1", kind: "field", frame: frame(), data: { fieldPath: "row.id" } },
        {
          id: "table-1",
          kind: "table",
          frame: frame(),
          table: {
            columns: [20, 20],
            rows: [{ cells: [{ children: [{ id: "cell-child", kind: "text", text: "x", frame: frame() }] }] }],
          },
        },
        { id: "total-1", kind: "field", frame: frame(), totalId: "t1" },
      ],
    },
    { id: "text-1", kind: "text", text: "Tail", frame: frame() },
  ];

  const r = applyOp(ir, { op: "duplicate", id: "rep-1" });
  check("duplicate: ok, new root id", r.ok && r.createdId === "n1");
  const clone = r.ir.document.children[0].children?.[1];
  check("duplicate: clone inserted right after original", clone && clone.id === "n1" && clone.kind === "repeat");
  check("duplicate: children get fresh ids", !["field-1", "table-1", "total-1"].includes(clone.children?.[0]?.id ?? "") && clone.children?.length === 3);
  check("duplicate: table cell subtree fresh ids", clone.children?.[1]?.table?.rows[0].cells[0].children[0].id !== "cell-child");
  check("duplicate: group id unique within the repeat", clone.repeat?.groups?.[0]?.id === "byRegion-copy");
  check("duplicate: group band ids fresh", clone.repeat?.groups?.[0]?.header?.id !== "band-h" && clone.repeat?.groups?.[0]?.footer?.id !== "band-f");
  check("duplicate: totalId keeps pointing at the report total", clone.children?.[2]?.totalId === "t1");
  const ids = [];
  irMod.walkNodes(r.ir, (node) => ids.push(node.id));
  check("duplicate: every node id unique", new Set(ids).size === ids.length);
  check("duplicate: original untouched", r.ir.document.children[0].children?.[0]?.id === "rep-1");
}

// --- setProps: inline data / metadata / behavior / role -------------------
{
  const ir = base();
  const r = applyOp(ir, { op: "setProps", id: "text-1", values: { text: "Changed", label: "Title", notes: "keep with next" } });
  const text = findNode(r.ir, "text-1");
  check("setProps: text + label + notes", text?.text === "Changed" && text?.label === "Title" && text?.notes === "keep with next");
  const cleared = applyOp(r.ir, { op: "setProps", id: "text-1", values: { label: "", notes: "  " } });
  check("setProps: empty label/notes clear", findNode(cleared.ir, "text-1")?.label === undefined && findNode(cleared.ir, "text-1")?.notes === undefined);

  const runsIr = base();
  delete runsIr.document.children[0].children[0].text;
  runsIr.document.children[0].children[0].runs = [{ text: "rich" }];
  const plain = applyOp(runsIr, { op: "setProps", id: "text-1", values: { text: "plain" } });
  check("setProps: plain text replaces runs (text xor runs)", findNode(plain.ir, "text-1")?.text === "plain" && findNode(plain.ir, "text-1")?.runs === undefined);

  const r2 = applyOp(ir, { op: "setProps", id: "field-1", values: { fieldPath: "customer.name" } });
  check("setProps: fieldPath sets node.data", findNode(r2.ir, "field-1")?.data?.fieldPath === "customer.name");
  const r3 = applyOp(r2.ir, { op: "setProps", id: "field-1", values: { fieldPath: "" } });
  check("setProps: empty fieldPath deletes node.data", findNode(r3.ir, "field-1")?.data === undefined);
  const r4 = applyOp(r3.ir, { op: "setProps", id: "field-1", values: { "data.expr": { lang: "rhai", source: 'field("a")' } } });
  check("setProps: data.expr sets the script source", findNode(r4.ir, "field-1")?.data?.expr?.source === 'field("a")' && findNode(r4.ir, "field-1")?.data?.fieldPath === undefined);

  const behavior = applyOp(ir, { op: "setProps", id: "text-1", values: { "behavior.overflow": "truncate", "behavior.anchor": "fixed" } });
  check("setProps: behavior written on positioned", findNode(behavior.ir, "text-1")?.behavior?.overflow === "truncate" && findNode(behavior.ir, "text-1")?.behavior?.anchor === "fixed");
  const behaviorCleared = applyOp(behavior.ir, { op: "setProps", id: "text-1", values: { "behavior.overflow": "default", "behavior.anchor": "" } });
  check("setProps: default/empty clears behavior", findNode(behaviorCleared.ir, "text-1")?.behavior === undefined);

  const role = applyOp(ir, { op: "setProps", id: "section-1", values: { role: "detail" } });
  check("setProps: role written on a positioned section", findNode(role.ir, "section-1")?.role === "detail");
  const roleCleared = applyOp(role.ir, { op: "setProps", id: "section-1", values: { role: "none" } });
  check("setProps: role none clears", findNode(roleCleared.ir, "section-1")?.role === undefined);

  const flow = irMod.blankIr();
  flow.layout = "flow";
  delete flow.pageSetup.grid;
  delete flow.document.frame;
  delete flow.document.children[0].frame;
  const flowRole = applyOp(flow, { op: "setProps", id: "section-1", values: { role: "detail", "behavior.overflow": "truncate", "frame.x": 5 } });
  check("setProps: flow documents clear role/behavior and ignore frames", findNode(flowRole.ir, "section-1")?.role === undefined && findNode(flowRole.ir, "section-1")?.behavior === undefined && findNode(flowRole.ir, "section-1")?.frame === undefined);

  ir.document.children[0].children.push({ id: "img-1", kind: "image", frame: frame() });
  const image = applyOp(ir, { op: "setProps", id: "img-1", values: { "image.source": "assets/logo.png", "image.fit": "cover" } });
  check("setProps: image source/fit are node-local", findNode(image.ir, "img-1")?.image?.source === "assets/logo.png" && findNode(image.ir, "img-1")?.image?.fit === "cover");
  const imageCleared = applyOp(image.ir, { op: "setProps", id: "img-1", values: { "image.source": "" } });
  check("setProps: empty image source clears", findNode(imageCleared.ir, "img-1")?.image === undefined);
}

// --- setProps: repeat and conditional -------------------------------------
{
  const ir = base();
  ir.document.children[0].children.push({ id: "rep-1", kind: "repeat", frame: frame(), children: [] });
  const onlyCollection = applyOp(ir, { op: "setProps", id: "rep-1", values: { collectionPath: "orders" } });
  check("repeat: one side only does not create", findNode(onlyCollection.ir, "rep-1")?.repeat === undefined);
  const both = applyOp(onlyCollection.ir, { op: "setProps", id: "rep-1", values: { collectionPath: "orders", alias: "order" } });
  check("repeat: both sides create node.repeat", eq(findNode(both.ir, "rep-1")?.repeat, { collectionPath: "orders", alias: "order" }));
  const keep = applyOp(both.ir, { op: "setProps", id: "rep-1", values: { collectionPath: "" } });
  check("repeat: empty side keeps the existing value", findNode(keep.ir, "rep-1")?.repeat?.collectionPath === "orders");
  const removed = applyOp(keep.ir, { op: "setProps", id: "rep-1", values: { collectionPath: "", alias: "" } });
  check("repeat: clearing both removes the spec", findNode(removed.ir, "rep-1")?.repeat === undefined);

  ir.document.children[0].children.push({ id: "cond-1", kind: "conditional", frame: frame(), children: [] });
  const conditional = applyOp(ir, { op: "setProps", id: "cond-1", values: { fieldPath: "" } });
  check("conditional: empty fieldPath creates nothing", findNode(conditional.ir, "cond-1")?.condition === undefined);
  const equals = applyOp(ir, { op: "setProps", id: "cond-1", values: { fieldPath: "order.total", operator: "equals", value: "10" } });
  check("conditional: equals coerces the declared number", findNode(equals.ir, "cond-1")?.condition?.value === 10 && findNode(equals.ir, "cond-1")?.condition?.operator === "equals");
  const truthy = applyOp(equals.ir, { op: "setProps", id: "cond-1", values: { operator: "truthy" } });
  check("conditional: truthy drops the value", findNode(truthy.ir, "cond-1")?.condition?.value === undefined && findNode(truthy.ir, "cond-1")?.condition?.operator === "truthy");
  const kept = applyOp(truthy.ir, { op: "setProps", id: "cond-1", values: { fieldPath: "" } });
  check("conditional: empty fieldPath keeps the existing guard", findNode(kept.ir, "cond-1")?.condition?.fieldPath === "order.total");

  const totalNode = { id: "total-1", kind: "field", frame: frame(), totalId: "t1" };
  ir.document.children[0].children.push(totalNode);
  ir.totals = [{ id: "t1", kind: "sum", fieldPath: "order.total", scope: "report" }];
  const totalEdit = applyOp(ir, { op: "setProps", id: "total-1", values: { fieldPath: "order.total" } });
  check("total display: data edits are refused", !totalEdit.ok && /total display/.test(totalEdit.reason));
}

// --- grid authoring (exact micrometre derivation) --------------------------
{
  const ir = base();
  const grid = (values) => applyOp(ir, { op: "setProps", id: "section-1", values });
  const col0 = grid({ "grid.col": 0, "grid.span": 1 });
  check("grid: col 0 → x 0, width 15", col0.ok && eq(findNode(col0.ir, "section-1")?.frame && { x: findNode(col0.ir, "section-1").frame.x, width: findNode(col0.ir, "section-1").frame.width }, { x: 0, width: 15 }));
  const col1 = applyOp(ir, { op: "setProps", id: "section-1", values: { "grid.col": 1, "grid.span": 1 } });
  check("grid: col 1 → x 15", findNode(col1.ir, "section-1")?.frame?.x === 15 && findNode(col1.ir, "section-1")?.gridRef?.col === 1);
  const col11 = applyOp(ir, { op: "setProps", id: "section-1", values: { "grid.col": 11, "grid.span": 1 } });
  check("grid: col 11 → x 165, width 15", findNode(col11.ir, "section-1")?.frame?.x === 165 && findNode(col11.ir, "section-1")?.frame?.width === 15);

  const thirds = irMod.blankIr();
  thirds.pageSetup.margins = { top: 20, right: 15, bottom: 20, left: 15 };
  thirds.pageSetup.grid = { columns: 3 };
  thirds.document.frame = { x: 0, y: 0, width: 100, height: 257 };
  thirds.document.children = [{
    id: "parent",
    kind: "section",
    frame: { x: 0, y: 0, width: 100, height: 257 },
    children: [{ id: "child", kind: "text", text: "x", frame: frame() }],
  }];
  const third1 = applyOp(thirds, { op: "setProps", id: "child", values: { "grid.col": 1, "grid.span": 1 } });
  check("grid: 100mm/3 col 1 → 33.333", findNode(third1.ir, "child")?.frame?.x === 33.333 && findNode(third1.ir, "child")?.frame?.width === 33.333);
  const third2 = applyOp(thirds, { op: "setProps", id: "child", values: { "grid.col": 2, "grid.span": 1 } });
  check("grid: 100mm/3 col 2 → 66.667", findNode(third2.ir, "child")?.frame?.x === 66.667);

  const tableIr = base();
  tableIr.pageSetup.grid = { columns: 3 };
  tableIr.document.children[0].children.push({
    id: "table-1",
    kind: "table",
    frame: frame(0, 20, 100, 20),
    table: {
      columns: [20, 40],
      rows: [{ cells: [{ children: [] }, { children: [{ id: "cell-child", kind: "text", text: "x", frame: frame() }] }] }],
    },
  });
  const cell = applyOp(tableIr, { op: "setProps", id: "cell-child", values: { "grid.col": 1, "grid.span": 1 } });
  check("grid: table cell content width is exact (40mm/3 → 13.333)", cell.ok && findNode(cell.ir, "cell-child")?.frame?.x === 13.333 && findNode(cell.ir, "cell-child")?.frame?.width === 13.333);

  const framed = applyOp(col1.ir, { op: "setProps", id: "section-1", values: { "frame.x": 7 } });
  check("grid: direct frame.x edit clears gridRef", findNode(framed.ir, "section-1")?.gridRef === undefined && findNode(framed.ir, "section-1")?.frame?.x === 7);

  const spanZero = grid({ "grid.span": 0 });
  check("grid: span 0 fails", !spanZero.ok);
  const outOfBounds = grid({ "grid.col": 11, "grid.span": 2 });
  check("grid: col + span > columns fails", !outOfBounds.ok);
  const negative = grid({ "grid.col": -1 });
  check("grid: negative column fails", !negative.ok);
  const noGrid = irMod.blankIr();
  delete noGrid.pageSetup.grid;
  noGrid.document.children[0].children = [{ id: "child", kind: "text", text: "x", frame: frame() }];
  const missingGrid = applyOp(noGrid, { op: "setProps", id: "child", values: { "grid.col": 0, "grid.span": 1 } });
  check("grid: missing pageSetup.grid fails", !missingGrid.ok && /pageSetup\.grid/.test(missingGrid.reason));

  const noParentFrame = base();
  delete noParentFrame.document.children[0].frame;
  const unavailable = applyOp(noParentFrame, { op: "setProps", id: "text-1", values: { "grid.col": 0, "grid.span": 1 } });
  check("grid: unavailable parent width fails", !unavailable.ok && /parent content width/.test(unavailable.reason));

  const negativeParent = base();
  negativeParent.document.children[0].styleHints = { padding: { left: 200, right: 0 } };
  const negativeGrid = applyOp(negativeParent, { op: "setProps", id: "text-1", values: { "grid.col": 0, "grid.span": 1 } });
  check("grid: negative parent content box fails", !negativeGrid.ok && /negative/.test(negativeGrid.reason));
}

// --- root props (Page) ---------------------------------------------------
{
  const ir = irMod.blankIr();
  const r = applyOp(ir, { op: "setProps", id: "root", values: { size: "A5", "margin.top": 25, showPageNumbers: false, runningHeader: "Acme" } });
  check("root: size + margin + header + flag", r.ok
    && r.ir.pageSetup.size === "A5"
    && r.ir.pageSetup.margins.top === 25
    && r.ir.pageSetup.showPageNumbers === false
    && r.ir.pageSetup.runningHeader === "Acme");
  // A5 148×210 − margins (25/20/20/20) = 108×165: the positioned root frame is
  // the page content box, and the blank full-page section follows it.
  check("root: page change syncs the root content-box frame",
    r.ir.document.frame?.width === 108 && r.ir.document.frame?.height === 165);
  check("root: page change syncs the blank section frame",
    r.ir.document.children?.[0]?.frame?.width === 108
    && r.ir.document.children?.[0]?.frame?.height === 165);
  const r2 = applyOp(r.ir, { op: "setProps", id: "root", values: { size: "Custom", width: 100, height: 148 } });
  check("root: custom size object", eq(r2.ir.pageSetup.size, { width: 100, height: 148 }));
  const r3 = applyOp(r2.ir, { op: "setProps", id: "root", values: { width: 120 } });
  check("root: width tweak on custom size", eq(r3.ir.pageSetup.size, { width: 120, height: 148 }));
  const r4 = applyOp(r3.ir, { op: "setProps", id: "root", values: { size: "A4", width: 999 } });
  check("root: named size ignores stray width/height", r4.ir.pageSetup.size === "A4");
  const r5 = applyOp(r4.ir, { op: "setProps", id: "root", values: { "grid.columns": 6 } });
  check("root: grid.columns written", r5.ir.pageSetup.grid?.columns === 6);
  const r6 = applyOp(r5.ir, { op: "setProps", id: "root", values: { "grid.columns": "" } });
  check("root: empty grid.columns removes the grid", r6.ir.pageSetup.grid === undefined);
}

// --- purity --------------------------------------------------------------
{
  const ir = base();
  const snapshot = JSON.stringify(ir);
  applyOp(ir, { op: "insert", block: "Text", parentId: null, index: null });
  applyOp(ir, { op: "move", id: "text-1", parentId: null, index: 0 });
  applyOp(ir, { op: "remove", id: "field-1" });
  applyOp(ir, { op: "setProps", id: "root", values: { size: "A5" } });
  check("purity: source ir never mutated", JSON.stringify(ir) === snapshot);
}

// --- history -------------------------------------------------------------
{
  const h = new History(3);
  const ir = base();
  h.push(ir);
  const one = applyOp(ir, { op: "setProps", id: "text-1", values: { text: "one" } }).ir;
  h.push(one);
  const two = applyOp(one, { op: "setProps", id: "text-1", values: { text: "two" } }).ir;
  h.push(two);
  check("history: undo returns previous", h.undo()?.document.children[0].children?.[0]?.text === "one");
  check("history: redo returns forward", h.redo()?.document.children[0].children?.[0]?.text === "two");
  check("history: redo exhausted", h.redo() === undefined);
  check("history: undo to previous", h.undo()?.document.children[0].children?.[0]?.text === "one");
  check("history: undo to initial", h.undo()?.document.children[0].children?.[0]?.text === "Hello");
  check("history: undo exhausted", h.undo() === undefined && !h.canUndo);

  const small = new History(3);
  small.push(ir);
  for (let i = 0; i < 5; i++) {
    small.push({ ...ir, meta: { name: `v${i}` } });
  }
  let cur = small.undo();
  let steps = 1;
  while (small.canUndo && steps < 10) {
    cur = small.undo();
    steps++;
  }
  check("history: cap bounds the stack", steps === 2 && cur?.meta.name === "v2");
}

// --- findNode ------------------------------------------------------------
{
  const ir = base();
  check("findNode: root", findNode(ir, "root")?.kind === "section");
  check("findNode: nested", findNode(ir, "text-1")?.kind === "text");
  check("findNode: missing", findNode(ir, "nope") === undefined);
}

console.log(failed === 0 ? "\nAll canvasOps checks passed." : `\n${failed} canvasOps check(s) FAILED.`);
process.exit(failed === 0 ? 0 : 1);
