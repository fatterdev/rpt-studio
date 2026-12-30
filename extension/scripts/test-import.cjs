// Smoke tests for the vendored importers.
// - Crystal: samples/crystal/report.rpt (local-only; skips when absent).
// - RDL: samples/rdl/order-summary.rdl (committed neutral fixture).
// - JRXML: samples/jrxml/order-summary.jrxml (committed neutral fixture).
// - BIRT: samples/birt/order-summary.rptdesign (committed neutral fixture).
// - FRX: samples/frx/order-summary.frx (committed neutral fixture).
// - MRT: samples/mrt/order-summary.mrt (committed neutral fixture, XML form).
// - REPX: samples/repx/employee-list.repx (committed neutral fixture).
const fs = require("fs");
const path = require("path");

const wasm = require(path.join(__dirname, "..", "vendor", "rpt-import", "rpt-import.js"));

let failures = 0;
const check = (ok, label) => {
  console.log(`  ${ok ? "ok" : "FAIL"}  ${label}`);
  if (!ok) failures += 1;
};

const roleSection = (ir, role) => {
  const found = [];
  const walk = (node) => {
    if (node.role === role) found.push(node);
    (node.children || []).forEach(walk);
  };
  walk(ir.document);
  return found[0];
};
// WP9: image placements without bytes lower to nodes without an asset —
// no loss.kind.image row exists for the placement itself.
const hasImageNode = (ir) => {
  const found = [];
  const walk = (node) => {
    if (node.kind === "image") found.push(node);
    (node.children || []).forEach(walk);
  };
  walk(ir.document);
  return found;
};
// WP18: v2 producers inline the registries on the nodes. These helpers walk
// the document tree instead of reading the retired v1 side tables.
const walkNodes = (ir, visit) => {
  (function walk(node) {
    visit(node);
    (node.children || []).forEach(walk);
  })(ir.document);
};
const repeatNodes = (ir) => {
  const found = [];
  walkNodes(ir, (node) => {
    if (node.kind === "repeat" && node.repeat) found.push(node);
  });
  return found;
};
const dataPaths = (ir) => {
  const found = [];
  walkNodes(ir, (node) => {
    if (node.data && typeof node.data.fieldPath === "string") found.push(node.data.fieldPath);
  });
  return found;
};
const assertInvariants = (out, label) => {
  const ir = out.ir;
  // WP18: every importer is a v2 producer — schemaVersion "2" with an explicit
  // layout (docs/formats/rpts-v2.md §3). The v1 registries never appear.
  const positioned = ir.layout === "positioned";
  check(ir.schemaVersion === "2", `${label}: schemaVersion "2" (v2 producer)`);
  check(
    !("bindings" in ir) &&
      !("repeats" in ir) &&
      !("conditions" in ir) &&
      !("visibilities" in ir) &&
      !("assets" in ir),
    `${label}: no v1 registry keys in the serialized IR`
  );
  if (positioned) {
    let framesMissing = false;
    (function walk(node) {
      framesMissing = framesMissing || !node.frame;
      (node.children || []).forEach(walk);
    })(ir.document);
    check(!framesMissing, `${label}: positioned document carries frames`);
  }
  check(typeof ir.meta.name === "string" && ir.meta.name.length > 0, `${label}: meta.name non-empty`);
  check(ir.document && ir.document.kind === "section", `${label}: document is a section root`);
  check(Array.isArray(ir.fields), `${label}: fields array`);
  check(Array.isArray(ir.dataSources), `${label}: dataSources array`);
  check(
    ir.fields.every((f) => typeof f.path === "string" && f.path.length > 0),
    `${label}: every field has a non-empty path`
  );
  const ids = [];
  (function walk(node) {
    ids.push(node.id);
    (node.children || []).forEach(walk);
  })(ir.document);
  check(
    [...ids].every((id) => /^[A-Za-z0-9_-]+$/.test(id)),
    `${label}: node ids match the IR pattern`
  );
  check(
    new Set(ids).size === ids.length,
    `${label}: node ids are unique`
  );
  check(
    repeatNodes(ir).every((n) => n.repeat.collectionPath && n.repeat.alias),
    `${label}: repeat nodes carry inline collectionPath/alias`
  );
  let dataWellFormed = true;
  walkNodes(ir, (node) => {
    if (node.data) {
      const hasPath =
        typeof node.data.fieldPath === "string" && node.data.fieldPath.length > 0;
      const hasExpr = !!(node.data.expr && typeof node.data.expr.source === "string");
      if (hasPath === hasExpr) dataWellFormed = false;
    }
    if (node.totalId !== undefined && node.kind !== "field") dataWellFormed = false;
  });
  check(dataWellFormed, `${label}: inline data is fieldPath xor expr; totalId is field-only`);
  check(
    ir.pageSetup &&
      (typeof ir.pageSetup.size === "string" ||
        (typeof ir.pageSetup.size === "object" &&
          Number.isFinite(ir.pageSetup.size.width) &&
          Number.isFinite(ir.pageSetup.size.height))),
    `${label}: pageSetup.size is a preset or {width,height} in mm`
  );
  // WP2: the loss ledger is the single source of loss information.
  check(
    Array.isArray(ir.losses) &&
      ir.losses.every(
        (l) =>
          typeof l.catalogId === "string" &&
          typeof l.occurrenceId === "string" &&
          typeof l.sourceRef === "string" &&
          l.sourceRef.length > 0 &&
          (l.status === "open" || l.status === "outOfScope")
      ),
    `${label}: loss ledger entries well-formed`
  );
};

// Ledger helper: entries of one catalogId whose message contains `needle`.
const hasLoss = (out, catalogId, needle) =>
  (out.ir.losses || []).some(
    (l) => l.catalogId === catalogId && (l.message ?? "").includes(needle)
  );

// --- Crystal (local-only sample, gitignored) --------------------------------

const crystalSample = path.join(__dirname, "..", "..", "samples", "crystal", "report.rpt");

if (!fs.existsSync(crystalSample)) {
  console.log("skip: samples/crystal/report.rpt not present (drop a sanitized sample in to enable this smoke test)");
} else {
  console.log("crystal:");
  const bytes = new Uint8Array(fs.readFileSync(crystalSample));

  const probe = JSON.parse(wasm.probe(bytes));
  check(probe.isReport === true, "probe: recognized as a Crystal report");

  const out = JSON.parse(wasm.import_report(bytes, "report.rpt"));
  assertInvariants(out, "ir");
  // D019 / DM4: the decoded table schema projects into the source models
  // (array roots with typed columns) and the bindable fields carry modelPath.
  const modeled = (out.ir.dataSources || []).filter((source) => source.model);
  check(
    modeled.length >= 1 &&
      modeled.every((source) => source.model.root.kind === "array") &&
      modeled.some((source) =>
        (out.ir.fields || []).some(
          (field) =>
            field.sourceId === source.id &&
            typeof field.modelPath === "string" &&
            field.modelPath.startsWith(`${source.model.root.name}.`)
        )
      ),
    "ir: decoded table schema projects into the source model"
  );
  // Crystal resolves table/field references case-insensitively, but the IR is
  // case-sensitive: every table-headed binding must name a declared model root
  // or an enclosing repeat alias with the declared case (no lowercase aliases
  // at report scope).
  const modelRoots = new Set(modeled.map((source) => source.model.root.name));
  const repeatAliases = new Set(repeatNodes(out.ir).map((node) => node.repeat.alias));
  const tableHeads = (out.ir.fields || [])
    .filter((field) => field.sourceId && field.modelPath)
    .map((field) => field.modelPath.split(".")[0]);
  const badBindings = dataPaths(out.ir).filter((binding) => {
    const head = binding.split(".")[0];
    return (
      tableHeads.some((root) => root.toLowerCase() === head.toLowerCase()) &&
      !modelRoots.has(head) &&
      !repeatAliases.has(head)
    );
  });
  check(
    badBindings.length === 0,
    `ir: table bindings use declared model case or a repeat alias (${badBindings.slice(0, 3).join(", ")})`
  );
}

// --- RDL (committed neutral sample) -----------------------------------------

const rdlSample = path.join(__dirname, "..", "..", "samples", "rdl", "order-summary.rdl");

if (!fs.existsSync(rdlSample)) {
  console.log("skip: samples/rdl/order-summary.rdl not present");
} else {
  console.log("rdl:");
  const bytes = new Uint8Array(fs.readFileSync(rdlSample));

  const probe = JSON.parse(wasm.probe_rdl(bytes));
  check(probe.isReport === true, "probe: recognized as an SSRS report");

  const wrong = JSON.parse(wasm.probe_rdl(new Uint8Array(Buffer.from("<html><body/></html>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_rdl(bytes, "order-summary.rdl"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "Lines" && n.repeat.alias === "lines"),
    "ir: tablix mapped to a repeat bound to the Lines dataset"
  );
  check(
    out.ir.fields.some((f) => f.path === "lines.Qty" && f.type === "number") &&
      out.ir.fields.some((f) => f.path === "lines.OrderedOn" && f.type === "date") &&
      out.ir.fields.some((f) => f.path === "lines.Flag" && f.type === "boolean") &&
      out.ir.fields.some((f) => f.path === "?Title" && f.type === "string"),
    "ir: field types mapped from TypeName + parameters"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: Globals!PageNumber → showPageNumbers");
  check(
    (() => {
      const header = roleSection(out.ir, "pageHeader");
      return (
        !!header &&
        (header.children || []).some(
          (k) =>
            k.kind === "field" &&
            k.data && k.data.fieldPath === "reportName"
        )
      );
    })(),
    "ir: page header → role section with the reportName convention"
  );
  check(
    dataPaths(out.ir).includes("?Title"),
    "ir: parameter expression bound"
  );
  check(
    (() => {
      // D018 / CE6: the empty <Chart Name="QtyChart"/> shell lowers to the
      // explicit empty chart (no coverage row); a typed diagnostic names the
      // source gap.
      let emptyChart = false;
      walkNodes(out.ir, (node) => {
        if (node.kind === "chart" && node.chart && node.chart.empty === true) emptyChart = true;
      });
      return (
        emptyChart &&
        !out.ir.losses.some((l) => l.catalogId === "loss.kind.chart") &&
        (out.diagnostics || []).some((d) => d.code === "decode.chart-empty")
      );
    })(),
    "report: empty chart shell lowered as an explicit empty chart"
  );
}

// --- JRXML (committed neutral sample) ---------------------------------------

const jrxmlSample = path.join(__dirname, "..", "..", "samples", "jrxml", "order-summary.jrxml");

if (!fs.existsSync(jrxmlSample)) {
  console.log("skip: samples/jrxml/order-summary.jrxml not present");
} else {
  console.log("jrxml:");
  const bytes = new Uint8Array(fs.readFileSync(jrxmlSample));

  const probe = JSON.parse(wasm.probe_jrxml(bytes));
  check(probe.isReport === true, "probe: recognized as a JasperReports report");

  const wrong = JSON.parse(wasm.probe_jrxml(new Uint8Array(Buffer.from("<html><body/></html>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_jrxml(bytes, "order-summary.jrxml"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "OrderLines" && n.repeat.alias === "orderlines"),
    "ir: detail band mapped to a repeat bound to the queryString FROM table"
  );
  check(
    out.ir.fields.some((f) => f.path === "orderlines.Qty" && f.type === "number") &&
      out.ir.fields.some((f) => f.path === "orderlines.OrderedOn" && f.type === "date") &&
      out.ir.fields.some((f) => f.path === "orderlines.Flag" && f.type === "boolean") &&
      out.ir.fields.some((f) => f.path === "?Title" && f.type === "string"),
    "ir: field types mapped from the class attribute + parameters"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: $V{PAGE_NUMBER} → showPageNumbers");
  check(
    (() => {
      const header = roleSection(out.ir, "pageHeader");
      return (
        !!header &&
        (header.children || []).some(
          (k) =>
            k.kind === "field" &&
            k.data && k.data.fieldPath === "?Title"
        )
      );
    })(),
    "ir: page header → role section with the parameter placeholder"
  );
  check(
    dataPaths(out.ir).includes("orderlines.Qty") &&
      dataPaths(out.ir).includes("orderlines.Name"),
    "ir: field expressions bound under the loop alias"
  );
  check(
    hasImageNode(out.ir).length >= 1 &&
      hasImageNode(out.ir).every((n) => n.image === undefined || typeof n.image.source === "string") &&
      !(out.ir.losses || []).some((l) => l.catalogId === "loss.kind.image"),
    "report: image node lowers (WP9 placement without data, no row)"
  );
  check(
    out.ir.fields.some(
      (f) =>
        f.path === "orderlines.Qty" &&
        f.type === "number" &&
        f.sourceId === "OrderLines" &&
        f.modelPath === "OrderLines.Qty"
    ) &&
      out.ir.dataSources.some(
        (s) => s.id === "OrderLines" && s.model && s.model.root.kind === "array"
      ),
    "ir: dataset fields carry sourceId/modelPath and the source carries its model"
  );
  check(
    !hasLoss(out, "loss.data.inference", "") &&
      !hasLoss(out, "loss.param.inference", ""),
    "report: the repeat binds the declared dataset (no inference rows)"
  );
}

// --- BIRT (committed neutral sample) ----------------------------------------

const birtSample = path.join(__dirname, "..", "..", "samples", "birt", "order-summary.rptdesign");

if (!fs.existsSync(birtSample)) {
  console.log("skip: samples/birt/order-summary.rptdesign not present");
} else {
  console.log("birt:");
  const bytes = new Uint8Array(fs.readFileSync(birtSample));

  const probe = JSON.parse(wasm.probe_birt(bytes));
  check(probe.isReport === true, "probe: recognized as a BIRT report design");

  const wrong = JSON.parse(wasm.probe_birt(new Uint8Array(Buffer.from("<html><body/></html>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_birt(bytes, "order-summary.rptdesign"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "Lines" && n.repeat.alias === "lines"),
    "ir: table detail rows mapped to a repeat bound to the Lines data set"
  );
  check(
    out.ir.fields.some((f) => f.path === "lines.Qty" && f.type === "number") &&
      out.ir.fields.some((f) => f.path === "lines.OrderedOn" && f.type === "date") &&
      out.ir.fields.some((f) => f.path === "?Title" && f.type === "string"),
    "ir: field types mapped from dataType + parameters"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: auto-text page-number → showPageNumbers");
  check(
    (() => {
      const header = roleSection(out.ir, "pageHeader");
      return (
        !!header && (header.children || []).some((k) => k.kind === "text" && k.text === "Monthly report")
      );
    })(),
    "ir: page header → role section stamp"
  );
  check(
    dataPaths(out.ir).includes("lines.Qty") && dataPaths(out.ir).includes("lines.Name"),
    "ir: column bindings resolved under the loop alias"
  );
  check(
    (() => {
      // D018 / CE6: the chart item with no xmlRepresentation lowers to the
      // explicit empty chart (no coverage row) + the typed diagnostic.
      let emptyChart = false;
      walkNodes(out.ir, (node) => {
        if (node.kind === "chart" && node.chart && node.chart.empty === true) emptyChart = true;
      });
      return (
        emptyChart &&
        !out.ir.losses.some((l) => l.catalogId === "loss.kind.chart") &&
        (out.diagnostics || []).some((d) => d.code === "decode.chart-empty")
      );
    })(),
    "report: empty chart shell lowered as an explicit empty chart"
  );
  check(
    (() => {
      // WP8 (docs/FORMAT.md §Groups): the table group lowers into the
      // repeat's groups[] — the row["Category"] keyExpr is the row-relative
      // key; no ledger row remains.
      const repeat = repeatNodes(out.ir).find((n) => (n.repeat.groups || []).length > 0);
      return (
        !!repeat &&
        repeat.repeat.groups[0].keyPath === "Category" &&
        !out.ir.losses.some((l) => l.catalogId === "loss.group.key")
      );
    })(),
    "report: group lowered into the repeat"
  );
}

// --- FastReport .frx (committed neutral sample) -----------------------------

const frxSample = path.join(__dirname, "..", "..", "samples", "frx", "order-summary.frx");

if (!fs.existsSync(frxSample)) {
  console.log("skip: samples/frx/order-summary.frx not present");
} else {
  console.log("frx:");
  const bytes = new Uint8Array(fs.readFileSync(frxSample));

  const probe = JSON.parse(wasm.probe_frx(bytes));
  check(probe.isReport === true, "probe: recognized as a FastReport template");

  const wrong = JSON.parse(wasm.probe_frx(new Uint8Array(Buffer.from("<Report><Body/></Report>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_frx(bytes, "order-summary.frx"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "OrderLines" && n.repeat.alias === "orderlines"),
    "ir: DataBand mapped to a repeat bound to its DataSource"
  );
  check(
    out.ir.fields.some((f) => f.path === "orderlines.Qty" && f.type === "number") &&
      out.ir.fields.some((f) => f.path === "orderlines.OrderedOn" && f.type === "date") &&
      out.ir.fields.some((f) => f.path === "?Title" && f.type === "string"),
    "ir: field types mapped from DataType + parameters"
  );
  check(
    dataPaths(out.ir).includes("orderlines.Qty"),
    "ir: fields inside the repeat carry the loop alias prefix"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: [PageN] → showPageNumbers");
  check(
    (() => {
      const header = roleSection(out.ir, "pageHeader");
      return (
        !!header && (header.children || []).some((k) => k.kind === "text" && k.text === "Monthly report")
      );
    })(),
    "ir: page header → role section stamp"
  );
  check(
    hasImageNode(out.ir).length >= 1 &&
      hasImageNode(out.ir).every((n) => n.image === undefined || typeof n.image.source === "string") &&
      !(out.ir.losses || []).some((l) => l.catalogId === "loss.kind.image"),
    "report: picture node lowers (WP9 placement without data, no row)"
  );
}

// --- Stimulsoft .mrt XML (committed neutral sample) --------------------------

const mrtSample = path.join(__dirname, "..", "..", "samples", "mrt", "order-summary.mrt");
const mrtJsonSample = path.join(__dirname, "..", "..", "samples", "mrt", "order-summary-json.mrt");

if (!fs.existsSync(mrtSample)) {
  console.log("skip: samples/mrt/order-summary.mrt not present");
} else {
  console.log("mrt:");
  const bytes = new Uint8Array(fs.readFileSync(mrtSample));

  const probe = JSON.parse(wasm.probe_mrt(bytes));
  check(probe.isReport === true, "probe: recognized as a Stimulsoft template (XML)");

  const wrong = JSON.parse(wasm.probe_mrt(new Uint8Array(Buffer.from("<html><body/></html>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_mrt(bytes, "order-summary.mrt"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "OrderLines" && n.repeat.alias === "orderlines"),
    "ir: DataBand mapped to a repeat bound to DataSourceName"
  );
  check(
    out.ir.fields.some((f) => f.path === "orderlines.Qty" && f.type === "number") &&
      out.ir.fields.some((f) => f.path === "orderlines.OrderedOn" && f.type === "date"),
    "ir: field types mapped from the column type strings"
  );
  check(
    dataPaths(out.ir).includes("orderlines.Qty"),
    "ir: fields inside the repeat carry the loop alias prefix"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: {PageNumber} → showPageNumbers");
  check(
    (() => {
      const header = roleSection(out.ir, "pageHeader");
      return (
        !!header && (header.children || []).some((k) => k.kind === "text" && k.text === "Name")
      );
    })(),
    "ir: page header → role section stamp"
  );
  check(
    (() => {
      // WP8: the Stimulsoft group header band lowers into the repeat's
      // groups[] (Condition {OrderLines.Name} → the row-relative key; the
      // band content becomes the header).
      const repeat = repeatNodes(out.ir).find((n) => (n.repeat.groups || []).length > 0);
      return (
        !!repeat &&
        repeat.repeat.groups[0].keyPath === "OrderLines.Name" &&
        !!repeat.repeat.groups[0].header &&
        !out.ir.losses.some((l) => l.catalogId.startsWith("loss.group"))
      );
    })(),
    "report: group lowered with its band"
  );
  // D018 / CE3: the sample's `Title` variable is a first-class executable
  // definition (used or not); no Open row survives.
  check(
    Array.isArray(out.ir.variables) &&
      out.ir.variables.some((variable) => variable.name === "Title" && variable.expr && variable.expr.source),
    "report: unused variable definition preserved"
  );
  check(
    !hasLoss(out, "loss.formula.variables", ""),
    "report: no variable Open row"
  );

  // JSON serialization variant (converted to the XML model).
  if (fs.existsSync(mrtJsonSample)) {
    const jsonBytes = new Uint8Array(fs.readFileSync(mrtJsonSample));
    const jsonProbe = JSON.parse(wasm.probe_mrt(jsonBytes));
    check(jsonProbe.isReport === true, "probe: JSON serialization recognized");

    const jsonOut = JSON.parse(wasm.import_mrt(jsonBytes, "order-summary-json.mrt"));
    assertInvariants(jsonOut, "ir");
    check(
      repeatNodes(jsonOut.ir).some((n) => n.repeat.collectionPath === "OrderLines" && n.repeat.alias === "orderlines"),
      "ir (json): DataBand mapped to a repeat"
    );
    check(
      dataPaths(jsonOut.ir).includes("orderlines.Qty"),
      "ir (json): alias-prefixed bindings"
    );
    check(
      !(jsonOut.ir.losses ?? []).some((loss) => String(loss.catalogId ?? "").startsWith("loss.decode")),
      "report (json): no decode coverage row"
    );
    check(
      !(jsonOut.diagnostics ?? []).some((d) => d.code === "decode.stage"),
      "report (json): the JSON stage is implemented, not a diagnostic"
    );
  }
}

// --- DevExpress .repx (committed neutral sample) ----------------------------

const repxSample = path.join(__dirname, "..", "..", "samples", "repx", "employee-list.repx");

if (!fs.existsSync(repxSample)) {
  console.log("skip: samples/repx/employee-list.repx not present");
} else {
  console.log("repx:");
  const bytes = new Uint8Array(fs.readFileSync(repxSample));

  const probe = JSON.parse(wasm.probe_repx(bytes));
  check(probe.isReport === true, "probe: recognized as a DevExpress report layout");

  const wrong = JSON.parse(wasm.probe_repx(new Uint8Array(Buffer.from("<html><body/></html>", "utf8"))));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe: non-report rejected with reason");

  const out = JSON.parse(wasm.import_repx(bytes, "employee-list.repx"));
  assertInvariants(out, "ir");
  check(
    repeatNodes(out.ir).some((n) => n.repeat.collectionPath === "Employees" && n.repeat.alias === "employees"),
    "ir: DetailBand mapped to a repeat bound to its DataMember"
  );
  check(
    dataPaths(out.ir).includes("employees.Floor"),
    "ir: ExpressionBindings resolved with the loop alias prefix"
  );
  check(
    (() => {
      // CE2: the relation path stays whole and the model sample (the designer
      // Data view source) carries the nested object, so the binding executes.
      const office = out.ir.fields.find(
        (f) => f.path === "employees.Person.Office"
      );
      const sample = JSON.parse(wasm.model_sample_data(JSON.stringify(out.ir)));
      return (
        !!office &&
        office.sourceId === "Employees" &&
        office.modelPath === "Employees.Person.Office" &&
        Array.isArray(sample.Employees) &&
        typeof sample.Employees[0].Person.Office === "string" &&
        !out.ir.losses.some((l) => l.catalogId === "loss.data.relations") &&
        !out.ir.losses.some((l) => l.catalogId === "loss.param.inference")
      );
    })(),
    "ir: relation path bound with sourceId/modelPath and a nested model sample"
  );
  check(out.ir.pageSetup.showPageNumbers === undefined, "ir: XRPageInfo → showPageNumbers");
  check(
    (() => {
      // WP8: the DevExpress GroupFields lower into the repeat's groups[]
      // (Floor → the row-relative key; GroupUnion=WithFirstDetail → no
      // header reprint).
      const repeat = repeatNodes(out.ir).find((n) => (n.repeat.groups || []).length > 0);
      return (
        !!repeat &&
        repeat.repeat.groups[0].keyPath === "Floor" &&
        repeat.repeat.groups[0].repeatHeader === false &&
        !!repeat.repeat.groups[0].header &&
        !out.ir.losses.some((l) => l.catalogId.startsWith("loss.group"))
      );
    })(),
    "report: group lowered with its band"
  );
  check(
    hasLoss(out, "loss.data.connections", "report data source execution stays with the host"),
    "report: data source definitions reported"
  );
}

if (failures > 0) {
  console.error(`${failures} check(s) failed`);
  process.exit(1);
}
console.log("All import checks passed.");
