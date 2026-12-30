// WP12/WP20 loss ledger tests: v2 inline patches (binding/filter/visibility/
// group key + the visual kinds), the deterministic `loss-ledger.md` projection
// (image sources as sha256/media/length, never base64), the re-import decision
// replay, the panel filters and the secret guard.
const fs = require("fs");
const path = require("path");
const os = require("os");
const crypto = require("crypto");

const extRoot = path.resolve(__dirname, "..");
const esbuild = require(path.join(extRoot, "node_modules", "esbuild"));

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const ledger = bundle("lossLedger.ts", "rpt-lossledger-test.js");
const ops = bundle("canvasOps.ts", "rpt-lossledger-ops.js");
const irMod = bundle("ir.ts", "rpt-lossledger-ir.js");

let failed = 0;
const check = (name, cond) => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}`);
  if (!cond) failed++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const sha256Base64 = (base64) =>
  crypto.createHash("sha256").update(Buffer.from(base64, "base64")).digest("hex");

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG_SHA = sha256Base64(PNG_BASE64);
const PNG_BYTES = Buffer.from(PNG_BASE64, "base64").length;

let seq = 0;
const loss = (catalogId, nodeId, sourceRef, status = "open", payload) => {
  seq += 1;
  const occurrenceId = String(seq).padStart(16, "0");
  return {
    catalogId,
    status,
    sourceRef,
    occurrenceId,
    message: `${catalogId} at ${sourceRef}`,
    ...(payload !== undefined ? { payload } : {}),
    nodeIds: [nodeId],
  };
};

const frame = (x = 0, y = 0, width = 40, height = 10) => ({ x, y, width, height });

function fixture() {
  seq = 0;
  const ir = irMod.blankIr();
  ir.meta = { name: "order-summary.rdl", importer: "rdl" };
  ir.pageSetup = { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 }, grid: { columns: 12 } };
  ir.document = {
    id: "root",
    kind: "section",
    frame: frame(0, 0, 190, 277),
    children: [
      { id: "chart1", kind: "chart", frame: frame(), chart: { kind: "bar", categoryPath: "", series: [{ path: "", agg: "sum" }] } },
      { id: "field1", kind: "field", frame: frame(0, 20) },
      {
        id: "repeat1",
        kind: "repeat",
        frame: frame(0, 40, 190, 10),
        repeat: {
          collectionPath: "Rows",
          alias: "rows",
          groups: [
            {
              id: "g1",
              keyPath: "Rows.Region",
              sortDir: "asc",
              header: { id: "band1", kind: "section", frame: frame(0, 0, 190, 10), children: [] },
            },
          ],
        },
        children: [],
      },
      { id: "pivot1", kind: "crosstab", frame: frame(0, 60), crosstab: { rowKeyPath: "", colKeyPath: "", measurePath: "", agg: "sum" } },
      { id: "code1", kind: "barcode", frame: frame(0, 80), barcode: { symbology: "code128" } },
      { id: "logo", kind: "image", frame: frame(0, 100), image: { source: `data:image/png;base64,${PNG_BASE64}` } },
      { id: "photo", kind: "image", frame: frame(0, 120), image: { source: "assets/photo.png" } },
    ],
  };
  ir.fields.push(
    { path: "Rows.Amount", type: "number" },
    { path: "Rows.Region", type: "string" },
    { path: "P1", type: "string", prompt: "P1" }
  );
  ir.losses = [
    loss("loss.kind.chart", "chart1", "Chart1"),
    loss("loss.filter.expression", "repeat1", "record selection"),
    loss("loss.formula.compound", "field1", "Formula1"),
    loss("loss.data.connections", "sql", "connection", "outOfScope"),
  ];
  ir.decisions = [];
  ir.totals = [];
  return ir;
}

// --- importer + filters -----------------------------------------------------
{
  const ir = fixture();
  check("lossImporter: declared meta.importer", ledger.lossImporter(ir) === "rdl");
  const derived = { ...ir, meta: { name: "sample.frx" } };
  check("lossImporter: derived from the source extension", ledger.lossImporter(derived) === "frx");
  check("lossImporter: hand-written is unknown", ledger.lossImporter({ ...ir, meta: { name: "x" } }) === undefined);

  const all = ledger.filterLossEntries(ir.losses, { status: "all", catalogId: "all", importer: "all" }, "rdl");
  check("filter: all", all.length === 4);
  const open = ledger.filterLossEntries(ir.losses, { status: "open", catalogId: "all", importer: "all" }, "rdl");
  check("filter: status open", open.length === 3 && open.every((e) => e.status === "open"));
  const catalog = ledger.filterLossEntries(ir.losses, { status: "all", catalogId: "loss.kind.chart", importer: "all" }, "rdl");
  check("filter: catalogId", catalog.length === 1 && catalog[0].catalogId === "loss.kind.chart");
  const importer = ledger.filterLossEntries(ir.losses, { status: "all", catalogId: "all", importer: "rdl" }, "rdl");
  check("filter: importer match", importer.length === 4);
  const other = ledger.filterLossEntries(ir.losses, { status: "all", catalogId: "all", importer: "crystal" }, "rdl");
  check("filter: importer mismatch", other.length === 0);
  check("catalog options sorted", eq(ledger.catalogOptions(ir.losses), [
    "loss.data.connections",
    "loss.filter.expression",
    "loss.formula.compound",
    "loss.kind.chart",
  ]));
  check("jump hint reaches a group band node", ledger.findNodeAnywhere(ir, "band1")?.id === "band1");
  check("dangling hint is not an error", ledger.findNodeAnywhere(ir, "missing") === undefined);
}

// --- default patches --------------------------------------------------------
{
  const ir = fixture();
  const byCatalog = (catalogId) => ir.losses.find((entry) => entry.catalogId === catalogId);
  const cases = [
    ["loss.kind.chart", "chart", "chart1"],
    ["loss.filter.expression", "filter", "repeat1"],
    ["loss.formula.compound", "binding", "field1"],
  ];
  for (const [catalog, kind, nodeId] of cases) {
    const patch = ledger.defaultLossPatch(ir, byCatalog(catalog));
    check(`default patch: ${catalog} -> ${kind}`, patch?.kind === kind && patch.nodeId === nodeId);
  }
  const chart = { ...byCatalog("loss.kind.chart"), nodeIds: ["missing"] };
  check("default patch: dangling hint falls back", ledger.defaultLossPatch(ir, chart)?.nodeId === "chart1");
  check("default patch: decode row has none", ledger.defaultLossPatch(ir, byCatalog("loss.data.connections")) === undefined);
  const barcode = { ...byCatalog("loss.kind.chart"), catalogId: "loss.kind.barcode", nodeIds: ["code1"] };
  check("default patch: barcode", ledger.defaultLossPatch(ir, barcode)?.kind === "barcode");
  const pivot = { ...byCatalog("loss.kind.chart"), catalogId: "loss.kind.crosstab", nodeIds: ["pivot1"] };
  check("default patch: crosstab", ledger.defaultLossPatch(ir, pivot)?.kind === "crosstab");
  const format = { ...byCatalog("loss.formula.compound"), catalogId: "loss.format.patterns" };
  check("default patch: format", ledger.defaultLossPatch(ir, format)?.kind === "format");
  const style = { ...byCatalog("loss.formula.compound"), catalogId: "loss.style.map" };
  check("default patch: style", ledger.defaultLossPatch(ir, style)?.kind === "style");
  const param = { ...byCatalog("loss.formula.compound"), catalogId: "loss.param.defaults", sourceRef: "P1" };
  check("default patch: param", ledger.defaultLossPatch(ir, param)?.fieldPath === "P1");
  check("default patch: param types has no capability patch", ledger.defaultLossPatch(ir, { ...param, catalogId: "loss.param.types" }) === undefined);
  const group = { ...byCatalog("loss.filter.expression"), catalogId: "loss.group.key" };
  check("default patch: group key", ledger.defaultLossPatch(ir, group)?.kind === "groupKey");
  const flow = { ...ir, layout: "flow" };
  check("default patch: group key is positioned-only", ledger.defaultLossPatch(flow, group) === undefined);
}

// --- resolve op: chart + inline binding/visibility/filter/groupKey ----------
{
  const ir = fixture();
  const chartLoss = ir.losses.find((entry) => entry.catalogId === "loss.kind.chart");
  const patch = {
    kind: "chart",
    nodeId: "chart1",
    chart: { kind: "bar", categoryPath: "Rows.Region", series: [{ path: "Rows.Amount", agg: "sum" }] },
  };
  const result = ops.applyOp(ir, { op: "resolveLoss", occurrenceId: chartLoss.occurrenceId, patch });
  check("resolve: applied", result.ok);
  check("resolve: row left losses", !result.ir.losses.some((e) => e.occurrenceId === chartLoss.occurrenceId));
  check("resolve: decision recorded", result.ir.decisions.length === 1);
  const decision = result.ir.decisions[0];
  check("resolve: decision carries occurrence/catalog/source/patch", decision.occurrenceId === chartLoss.occurrenceId && decision.catalogId === "loss.kind.chart" && decision.sourceRef === "Chart1" && eq(decision.patch, patch));
  check("resolve: capability applied on the node", result.ir.document.children[0].chart.categoryPath === "Rows.Region");
  check("resolve: source IR untouched", ir.losses.length === 4 && ir.document.children[0].chart.categoryPath === "");
  check("resolve: decision state applied", ledger.decisionState(result.ir, decision) === "applied");

  const wrong = ops.applyOp(ir, { op: "resolveLoss", occurrenceId: chartLoss.occurrenceId, patch: { kind: "filter", nodeId: "repeat1", filter: { lang: "rhai", source: "true" } } });
  check("resolve: wrong patch kind rejected", !wrong.ok && /resolves with a chart patch/.test(wrong.reason));
  const unknown = ops.applyOp(ir, { op: "resolveLoss", occurrenceId: "ffffffffffffffff", patch });
  check("resolve: unknown occurrence rejected", !unknown.ok);

  const bindingLoss = ir.losses.find((entry) => entry.catalogId === "loss.formula.compound");
  const binding = ops.applyOp(ir, {
    op: "resolveLoss",
    occurrenceId: bindingLoss.occurrenceId,
    patch: { kind: "binding", nodeId: "field1", expr: { lang: "rhai", source: 'field("Rows.Amount") * 2' } },
  });
  check("resolve: binding writes node.data.expr", binding.ok && binding.ir.document.children[1].data?.expr?.source === 'field("Rows.Amount") * 2' && binding.ir.document.children[1].data?.fieldPath === undefined);
  check("resolve: binding decision applies", ledger.decisionState(binding.ir, binding.ir.decisions[0]) === "applied");

  const visibilityLoss = { ...bindingLoss, catalogId: "loss.cond.suppress", occurrenceId: "00000000000000aa" };
  const visibility = ops.applyOp({ ...ir, losses: [...ir.losses, visibilityLoss] }, {
    op: "resolveLoss",
    occurrenceId: visibilityLoss.occurrenceId,
    patch: { kind: "visibility", nodeId: "field1", expr: { lang: "rhai", source: 'field("Rows.Amount") > 10' } },
  });
  check("resolve: visibility writes node.hideWhen", visibility.ok && visibility.ir.document.children[1].hideWhen?.source === 'field("Rows.Amount") > 10');

  const filterLoss = ir.losses.find((entry) => entry.catalogId === "loss.filter.expression");
  const filter = ops.applyOp(ir, {
    op: "resolveLoss",
    occurrenceId: filterLoss.occurrenceId,
    patch: { kind: "filter", nodeId: "repeat1", filter: { lang: "rhai", source: 'field("Rows.Amount") > 0' } },
  });
  check("resolve: filter writes node.repeat.filter", filter.ok && filter.ir.document.children[2].repeat.filter?.source === 'field("Rows.Amount") > 0');

  const groupLoss = { ...filterLoss, catalogId: "loss.group.key", occurrenceId: "00000000000000bb" };
  const grouped = ops.applyOp({ ...ir, losses: [...ir.losses, groupLoss] }, {
    op: "resolveLoss",
    occurrenceId: groupLoss.occurrenceId,
    patch: { kind: "groupKey", nodeId: "repeat1", groupId: "byRegion", keyPath: "Rows.Region", sortDir: "desc" },
  });
  check("resolve: groupKey writes node.repeat.groups", grouped.ok && grouped.ir.document.children[2].repeat.groups.some((g) => g.id === "byRegion" && g.sortDir === "desc"));

  const emptyScript = ops.applyOp(ir, {
    op: "resolveLoss",
    occurrenceId: filterLoss.occurrenceId,
    patch: { kind: "filter", nodeId: "repeat1", filter: { lang: "rhai", source: "   " } },
  });
  check("resolve: empty script rejected", !emptyScript.ok);

  const styleLoss = { ...chartLoss, catalogId: "loss.style.map", occurrenceId: "00000000000000cc", nodeIds: ["field1"] };
  const withStyle = { ...ir, losses: [...ir.losses, styleLoss] };
  const styled = ops.applyOp(withStyle, { op: "resolveLoss", occurrenceId: styleLoss.occurrenceId, patch: { kind: "style", nodeId: "field1", styleHints: { bold: true } } });
  check("resolve: style patch merges onto the node", styled.ok && styled.ir.document.children[1].styleHints?.bold === true && styled.ir.losses.length === withStyle.losses.length - 1);
  const emptyStyle = ops.applyOp(withStyle, { op: "resolveLoss", occurrenceId: styleLoss.occurrenceId, patch: { kind: "style", nodeId: "field1", styleHints: {} } });
  check("resolve: empty style patch rejected", !emptyStyle.ok);
  const retiredStyle = ops.applyOp(withStyle, { op: "resolveLoss", occurrenceId: styleLoss.occurrenceId, patch: { kind: "style", nodeId: "field1", styleHints: { marginLeft: 4 } } });
  check("resolve: retired style key rejected", !retiredStyle.ok);
}

// --- decision replay --------------------------------------------------------
{
  const chartPatch = {
    kind: "chart",
    nodeId: "chart1",
    chart: { kind: "line", categoryPath: "Rows.Region", series: [{ path: "Rows.Amount", agg: "avg" }] },
  };
  const chartLoss = fixture().losses.find((entry) => entry.catalogId === "loss.kind.chart");
  const decision = { occurrenceId: chartLoss.occurrenceId, catalogId: "loss.kind.chart", sourceRef: "Chart1", patch: chartPatch };
  const next = ledger.reapplyLossDecisions(fixture(), [decision]);
  check("reapply: returning occurrence applied and row removed", !next.losses.some((e) => e.occurrenceId === chartLoss.occurrenceId) && next.decisions.length === 1 && next.document.children[0].chart.kind === "line");

  const orphan = ledger.reapplyLossDecisions(fixture(), [{ ...decision, occurrenceId: "ffffffffffffffff" }]);
  check("reapply: orphan decision conserved", orphan.decisions.length === 1 && orphan.losses.length === 4);

  const pending = ledger.reapplyLossDecisions(fixture(), [{ ...decision, patch: { ...chartPatch, nodeId: "missing" } }]);
  check("reapply: missing target keeps the Open row (pending)", pending.losses.length === 4 && pending.decisions.length === 1 && ledger.decisionState(pending, pending.decisions[0]) === "pending");

  const deduped = ledger.reapplyLossDecisions(fixture(), [decision, { ...decision, patch: { ...chartPatch, chart: { ...chartPatch.chart, kind: "pie" } } }]);
  check("reapply: duplicate decisions last-wins and stay sorted", deduped.decisions.length === 1 && deduped.decisions[0].patch.chart.kind === "pie");
}

// --- deterministic ledger ---------------------------------------------------
{
  const ir = fixture();
  const a = ledger.renderLossLedger(ir, sha256Base64);
  const b = ledger.renderLossLedger(ir, sha256Base64);
  check("ledger: same IR -> same bytes", a === b);
  const shuffled = { ...ir, losses: [...ir.losses].reverse(), decisions: [] };
  check("ledger: array order does not change the bytes", ledger.renderLossLedger(shuffled, sha256Base64) === a);
  check("ledger: embedded image sha256 present", a.includes(PNG_SHA));
  check("ledger: embedded image media type present", a.includes("image/png"));
  check("ledger: embedded image byte length present", a.includes(String(PNG_BYTES)));
  check("ledger: base64 never present", !a.includes(PNG_BASE64));
  check("ledger: external image path listed", a.includes("assets/photo.png") && a.includes("external"));
  check("ledger: open/outOfScope summary", a.includes("- Open: 3") && a.includes("- OutOfScope: 1"));
  check("ledger: sorted loss sections", a.indexOf("loss.kind.chart") < a.indexOf("loss.data.connections"));

  const secret = fixture();
  secret.losses[0] = { ...secret.losses[0], sourceRef: "Pwd=secret-ref", payload: "Connection: Password=hunter2;User=sa" };
  const secretMd = ledger.renderLossLedger(secret, sha256Base64);
  check("ledger: password value redacted", !secretMd.includes("hunter2"));
  check("ledger: Password= fragment redacted", !secretMd.includes("Password="));
  check("ledger: Pwd= fragment redacted", !secretMd.includes("Pwd="));
}

// --- format grammar mirror --------------------------------------------------
{
  check("format: #,##0.00", ledger.checkFormatPattern("number", "#,##0.00"));
  check("format: 0.00%", ledger.checkFormatPattern("number", "0.00%"));
  check("format: '$'#,##0.00", ledger.checkFormatPattern("number", "'$'#,##0.00"));
  check("format: invalid token", !ledger.checkFormatPattern("number", "abc"));
  check("format: locale separators", ledger.checkFormatPattern("number", "#.##0,00"));
  check(
    "format: negative section",
    ledger.checkFormatPattern("number", "#,##0.00;(#,##0.00)"),
  );
  check(
    "format: bracketed currency",
    ledger.checkFormatPattern("number", "'$'#,##0.00;('$'#,##0.00)"),
  );
  check("format: empty negative section", !ledger.checkFormatPattern("number", "0;"));
  check("format: date", ledger.checkFormatPattern("date", "yyyy-MM-dd HH:mm"));
  check("format: weekday tokens", ledger.checkFormatPattern("date", "dddd dd/MM/yyyy"));
  check("format: date invalid", !ledger.checkFormatPattern("date", "yyyy-QQ"));
  check("format: boolean", ledger.checkFormatPattern("boolean", "yesNo"));
}

// --- edit patch (AI-assisted loss resolution) -------------------------------
{
  const editIr = fixture();
  editIr.losses.push({
    catalogId: "loss.kind.image",
    status: "open",
    sourceRef: "Picture4",
    occurrenceId: "edit-occurrence-1",
    message: "picture payload is not embeddable",
    nodeIds: [],
  });
  const patch = {
    kind: "edit",
    summary: "Annotate the unsupported picture placement",
    ops: [
      { op: "set", path: "/document/children/1/notes", value: "AI: payload not embeddable" },
      { op: "set", path: "/meta/description", value: "annotated" },
    ],
  };
  const resolved = ledger.resolveLossEntry(editIr, "edit-occurrence-1", patch);
  check("edit patch: resolveLossEntry accepts an edit patch", resolved.ok === true);
  check(
    "edit patch: the loss leaves losses[]",
    !editIr.losses.some((entry) => entry.occurrenceId === "edit-occurrence-1")
  );
  check(
    "edit patch: the decision is recorded with the edit patch",
    editIr.decisions.length === 1 && editIr.decisions[0].patch.kind === "edit"
  );
  check(
    "edit patch: the edits landed in the document",
    editIr.document.children[1].notes === "AI: payload not embeddable" &&
      editIr.meta.description === "annotated"
  );
  check(
    "edit patch: decisionApplies is true and the state is applied",
    ledger.decisionApplies(editIr, editIr.decisions[0]) === true &&
      ledger.decisionState(editIr, editIr.decisions[0]) === "applied"
  );
  const replayed = ledger.reapplyLossDecisions(fixture(), editIr.decisions);
  check(
    "edit patch: re-import replay keeps the decision",
    replayed.decisions.length === 1 && replayed.decisions[0].patch.kind === "edit"
  );
  const bad = fixture();
  bad.losses.push({
    catalogId: "loss.kind.image",
    status: "open",
    sourceRef: "Picture5",
    occurrenceId: "edit-occurrence-2",
    nodeIds: [],
  });
  const rejected = ledger.resolveLossEntry(bad, "edit-occurrence-2", {
    kind: "edit",
    summary: "bad pointer",
    ops: [{ op: "set", path: "document/children/0/notes", value: "x" }],
  });
  check("edit patch: a malformed pointer is rejected", rejected.ok === false);
  check(
    "edit patch: rejected edit leaves the loss in place",
    bad.losses.some((entry) => entry.occurrenceId === "edit-occurrence-2")
  );
}

// --- compile gate (the resolve script patches) ------------------------------
{
  const importWasm = require(path.join(extRoot, "vendor", "rpt-import", "rpt-import.js"));
  let valid = false;
  try {
    importWasm.compile_expr('field("Rows.Amount") > 0');
    valid = true;
  } catch {
    valid = false;
  }
  let invalid = false;
  try {
    importWasm.compile_expr('field("Rows.Amount"');
  } catch {
    invalid = true;
  }
  check("compile_expr accepts a valid script", valid);
  check("compile_expr rejects an invalid script", invalid);
}

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nloss ledger tests passed");
