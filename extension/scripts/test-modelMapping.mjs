// W4 — pure mapping/rebind engine tests. Bundles the REAL module
// (src/modelMapping.ts) and the pure model validator (src/modelTree.ts) and
// runs them in plain node (no vscode). Covers synthetic Crystal-like flat
// sources mapped to a nested XSD-like DataSetDeckReport model, every path
// construct, canonical target case, scope-correct repeat bindings, ambiguity
// refusal, type mismatch, persistence roundtrip and (when present) a real
// converted Crystal fixture supplied via RPT_STUDIO_REAL_MAPPING_FIXTURE.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-model-mapping-"));
const mappingBundle = path.join(tmp, "modelMapping.mjs");
const treeBundle = path.join(tmp, "modelTree.mjs");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "modelMapping.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: mappingBundle,
  logLevel: "silent",
});
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "modelTree.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: treeBundle,
  logLevel: "silent",
});

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed += 1;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const clone = (value) => structuredClone(value);

const mod = await import(url.pathToFileURL(mappingBundle).href);
const tree = await import(url.pathToFileURL(treeBundle).href);
const mappingSource = fs.readFileSync(mappingBundle, "utf8");
check("mapping bundle loads in plain node without vscode", typeof mod.planMapping === "function");
check(
  "mapping bundle carries no vscode import",
  !/require\(["']vscode["']\)|from\s+["']vscode["']/.test(mappingSource)
);
check(
  "mapping exports the required API",
  typeof mod.applyMapping === "function" &&
    typeof mod.serializeMapping === "function" &&
    typeof mod.parseMapping === "function" &&
    typeof mod.applySavedMapping === "function" &&
    typeof mod.MappingError === "function"
);

// ── fixtures ────────────────────────────────────────────────────────────────
const modelOf = (name, columns) => ({
  version: 1,
  root: {
    name,
    kind: "array",
    item: {
      name: "row",
      kind: "object",
      children: columns.map(([colName, kind]) => ({ name: colName, kind })),
    },
  },
});

const aziendaModel = modelOf("sp_Azienda_Dettagli", [
  ["RagioneSociale", "string"],
  ["Citta", "string"],
  ["PartitaIva", "string"],
  ["IdAzienda", "number"],
  ["DataFondazione", "date"],
]);
const noloModel = modelOf("sp_NoloVeicolo_Dettaglio", [
  ["Targa", "string"],
  ["Marca", "string"],
  ["Km", "number"],
  ["Attivo", "boolean"],
]);
const movimentoModel = modelOf("sp_NoloVeicoloMovimento_Dettaglio", [
  ["Targa", "string"],
  ["RientroData", "date"],
  ["RientroKm", "number"],
  ["Note", "string"],
]);

const targetModel = {
  version: 1,
  root: {
    name: "DataSetDeckReport",
    kind: "object",
    children: [
      {
        name: "SP_Azienda_dettagli",
        kind: "array",
        item: {
          name: "SP_Azienda_dettagli",
          kind: "object",
          children: [
            { name: "ragioneSociale", kind: "string" },
            { name: "CITTA", kind: "string" },
            { name: "PartitaIva", kind: "string" },
            { name: "idAzienda", kind: "number" },
            { name: "DataFondazione", kind: "date" },
          ],
        },
      },
      {
        name: "sp_noloveicolo_dettaglio",
        kind: "array",
        item: {
          name: "sp_noloveicolo_dettaglio",
          kind: "object",
          children: [
            { name: "Targa", kind: "string" },
            { name: "marca", kind: "string" },
            { name: "KM", kind: "number" },
            { name: "Attivo", kind: "boolean" },
            {
              name: "SP_NoloVeicolo_Movimento_Dettaglio",
              kind: "array",
              item: {
                name: "SP_NoloVeicolo_Movimento_Dettaglio",
                kind: "object",
                children: [
                  { name: "Targa", kind: "string" },
                  { name: "rientroData", kind: "date" },
                  { name: "RientroKm", kind: "number" },
                  { name: "Note", kind: "string" },
                ],
              },
            },
          ],
        },
      },
    ],
  },
};

const fieldEntry = (pathValue, type, sourceId, modelPath, extra = {}) => ({
  path: pathValue,
  type,
  ...(sourceId ? { sourceId } : {}),
  ...(modelPath ? { modelPath } : {}),
  ...extra,
});

const ir = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "Mapping fixture" },
  pageSetup: {
    size: "A4",
    margins: { top: 10, right: 10, bottom: 10, left: 10 },
    grid: { columns: 12 },
  },
  dataSources: [
    {
      id: "sp_Azienda_Dettagli",
      kind: "sql",
      description: "Crystal command table 'sp_Azienda_Dettagli'",
      model: clone(aziendaModel),
    },
    {
      id: "sp_NoloVeicolo_Dettaglio",
      kind: "sql",
      description: "Crystal command table 'sp_NoloVeicolo_Dettaglio'",
      model: clone(noloModel),
    },
    {
      id: "sp_NoloVeicoloMovimento_Dettaglio",
      kind: "sql",
      description: "Crystal command table 'sp_NoloVeicoloMovimento_Dettaglio'",
      model: clone(movimentoModel),
    },
  ],
  fields: [
    { path: "@Titolo", type: "string", label: "Titolo" },
    fieldEntry(
      "sp_azienda_dettagli.RagioneSociale",
      "string",
      "sp_Azienda_Dettagli",
      "sp_Azienda_Dettagli.RagioneSociale",
      { label: "Ragione Sociale" }
    ),
    fieldEntry(
      "sp_azienda_dettagli.Citta",
      "string",
      "sp_Azienda_Dettagli",
      "sp_Azienda_Dettagli.Citta",
      { label: "Citta" }
    ),
    // Exact duplicate after rewrite (same legacy field, same binding style).
    fieldEntry(
      "sp_azienda_dettagli.Citta",
      "string",
      "sp_Azienda_Dettagli",
      "sp_Azienda_Dettagli.Citta",
      { label: "Citta" }
    ),
    fieldEntry(
      "sp_azienda_dettagli.PartitaIva",
      "string",
      "sp_Azienda_Dettagli",
      "sp_Azienda_Dettagli.PartitaIva",
      { label: "Partita IVA" }
    ),
    fieldEntry(
      "sp_azienda_dettagli.IdAzienda",
      "number",
      "sp_Azienda_Dettagli",
      "sp_Azienda_Dettagli.IdAzienda",
      {
        label: "Id Azienda",
        format: { kind: "number", pattern: "#,##0" },
      }
    ),
    fieldEntry(
      "sp_noloveicolo_dettaglio.Targa",
      "string",
      "sp_NoloVeicolo_Dettaglio",
      "sp_NoloVeicolo_Dettaglio.Targa"
    ),
    fieldEntry(
      "sp_noloveicolo_dettaglio.Km",
      "number",
      "sp_NoloVeicolo_Dettaglio",
      "sp_NoloVeicolo_Dettaglio.Km",
      { label: "Km" }
    ),
    fieldEntry(
      "sp_noloveicolo_dettaglio.Attivo",
      "boolean",
      "sp_NoloVeicolo_Dettaglio",
      "sp_NoloVeicolo_Dettaglio.Attivo"
    ),
    fieldEntry(
      "sp_noloveicolomovimento_dettaglio.RientroKm",
      "number",
      "sp_NoloVeicoloMovimento_Dettaglio",
      "sp_NoloVeicoloMovimento_Dettaglio.RientroKm"
    ),
    // Legacy path uses lower-case column name; canonical rewrite must use the
    // declared target case `rientroData`.
    fieldEntry(
      "sp_noloveicolomovimento_dettaglio.rientroData",
      "date",
      "sp_NoloVeicoloMovimento_Dettaglio",
      "sp_NoloVeicoloMovimento_Dettaglio.RientroData"
    ),
    fieldEntry(
      "sp_noloveicolomovimento_dettaglio.Note",
      "string",
      "sp_NoloVeicoloMovimento_Dettaglio",
      "sp_NoloVeicoloMovimento_Dettaglio.Note"
    ),
  ],
  document: {
    id: "root",
    kind: "section",
    children: [
      {
        id: "page-header",
        kind: "section",
        role: "pageHeader",
        children: [
          {
            id: "hdrRagione",
            kind: "field",
            data: { fieldPath: "sp_azienda_dettagli.RagioneSociale" },
          },
          {
            id: "hdrCond",
            kind: "field",
            data: { fieldPath: "sp_azienda_dettagli.Citta" },
            condition: {
              fieldPath: "sp_azienda_dettagli.IdAzienda",
              operator: "equals",
              value: 1,
            },
          },
          {
            id: "hdrRuns",
            kind: "text",
            runs: [
              { text: "PIVA " },
              { fieldPath: "sp_azienda_dettagli.PartitaIva" },
            ],
          },
          {
            id: "hdrExpr",
            kind: "field",
            data: {
              expr: {
                lang: "rhai",
                source:
                  'field("sp_azienda_dettagli.Citta") + " - " + field("sp_noloveicolo_dettaglio.Targa")',
              },
            },
          },
          {
            id: "hdrImage",
            kind: "image",
            image: { path: "sp_noloveicolo_dettaglio.Marca" },
          },
          {
            id: "n1",
            kind: "repeat",
            repeat: { collectionPath: "sp_Azienda_Dettagli", alias: "sp_Azienda_Dettagli" },
            children: [
              {
                id: "n1Citta",
                kind: "field",
                data: { fieldPath: "sp_Azienda_Dettagli.Citta" },
              },
            ],
          },
          {
            id: "hdrTotal",
            kind: "field",
            totalId: "tTotal",
          },
        ],
      },
      {
        id: "detail",
        kind: "repeat",
        repeat: {
          collectionPath: "sp_Azienda_Dettagli",
          alias: "sp_azienda_dettagli",
          groups: [
            {
              id: "g1",
              keyPath: "sp_azienda_dettagli.Citta",
              sortDir: "asc",
              header: {
                id: "g1h",
                kind: "field",
                data: { fieldPath: "sp_azienda_dettagli.RagioneSociale" },
              },
              footer: { id: "g1f", kind: "text", text: "end" },
            },
          ],
        },
        children: [
          {
            id: "detRag",
            kind: "field",
            data: { fieldPath: "sp_azienda_dettagli.RagioneSociale" },
          },
          {
            id: "detId",
            kind: "field",
            data: { fieldPath: "sp_Azienda_Dettagli.IdAzienda" },
          },
          {
            id: "detCond",
            kind: "conditional",
            condition: { fieldPath: "sp_azienda_dettagli.IdAzienda", operator: "truthy" },
            children: [
              {
                id: "detCondField",
                kind: "field",
                data: { fieldPath: "sp_azienda_dettagli.Citta" },
              },
            ],
          },
          {
            id: "detRuns",
            kind: "text",
            runs: [{ fieldPath: "sp_azienda_dettagli.PartitaIva" }],
          },
          {
            id: "detExpr",
            kind: "field",
            data: {
              expr: { lang: "rhai", source: 'field("sp_azienda_dettagli.Citta")' },
            },
          },
        ],
      },
      {
        id: "veicolo",
        kind: "repeat",
        repeat: { collectionPath: "sp_NoloVeicolo_Dettaglio", alias: "veicolo" },
        children: [
          {
            id: "vehTarga",
            kind: "field",
            data: { fieldPath: "sp_noloveicolo_dettaglio.Targa" },
          },
          {
            id: "vehKm",
            kind: "field",
            data: { fieldPath: "sp_NoloVeicolo_Dettaglio.Km" },
          },
        ],
      },
      {
        id: "mov",
        kind: "repeat",
        repeat: {
          collectionPath: "sp_NoloVeicoloMovimento_Dettaglio",
          alias: "mov",
        },
        children: [
          {
            id: "movKm",
            kind: "field",
            data: { fieldPath: "sp_noloveicolomovimento_dettaglio.RientroKm" },
          },
          {
            id: "movData",
            kind: "field",
            data: { fieldPath: "sp_noloveicolomovimento_dettaglio.rientroData" },
          },
          {
            id: "movNote",
            kind: "field",
            data: { fieldPath: "sp_noloveicolomovimento_dettaglio.Note" },
          },
          {
            id: "movTarga",
            kind: "field",
            data: { fieldPath: "sp_noloveicolomovimento_dettaglio.Targa" },
          },
        ],
      },
      {
        id: "xtab",
        kind: "crosstab",
        crosstab: {
          rowKeyPath: "sp_noloveicolomovimento_dettaglio.Targa",
          colKeyPath: "sp_noloveicolomovimento_dettaglio.Note",
          measurePath: "sp_noloveicolomovimento_dettaglio.RientroKm",
          agg: "sum",
          rowKeys: ["sp_noloveicolomovimento_dettaglio.Targa"],
          colKeys: ["sp_noloveicolomovimento_dettaglio.Note"],
        },
      },
      {
        id: "chart",
        kind: "chart",
        chart: {
          kind: "bar",
          categoryPath: "sp_noloveicolomovimento_dettaglio.Targa",
          series: [
            { path: "sp_noloveicolomovimento_dettaglio.RientroKm", agg: "sum" },
          ],
        },
      },
      {
        id: "gauge",
        kind: "gauge",
        gauge: { kind: "arc", valuePath: "sp_noloveicolo_dettaglio.Km", min: 0, max: 1000 },
      },
      {
        id: "spark",
        kind: "sparkline",
        sparkline: {
          kind: "line",
          categoryPath: "sp_noloveicolomovimento_dettaglio.Targa",
          valuePath: "sp_noloveicolomovimento_dettaglio.RientroKm",
          agg: "sum",
        },
      },
      {
        id: "map",
        kind: "map",
        map: {
          regionsPath: "sp_noloveicolo_dettaglio",
          namePath: "sp_noloveicolo_dettaglio.Targa",
          valuePath: "sp_noloveicolo_dettaglio.Km",
          geometryPath: "sp_noloveicolo_dettaglio.Marca",
        },
      },
      {
        id: "tbl",
        kind: "table",
        table: {
          columns: [40, 40],
          rows: [
            {
              cells: [
                {
                  children: [
                    {
                      id: "tblCellField",
                      kind: "field",
                      data: { fieldPath: "sp_azienda_dettagli.Citta" },
                    },
                  ],
                },
                {
                  children: [
                    {
                      id: "tblCellField2",
                      kind: "field",
                      data: { fieldPath: "sp_noloveicolo_dettaglio.Targa" },
                    },
                  ],
                },
              ],
            },
          ],
        },
      },
    ],
  },
  totals: [
    {
      id: "tTotal",
      kind: "sum",
      fieldPath: "sp_noloveicolo_dettaglio.Km",
      scope: "report",
    },
    {
      id: "tMov",
      kind: "sum",
      fieldPath: "sp_azienda_dettagli.IdAzienda",
      scope: "group",
      resetOn: "sp_azienda_dettagli.Citta",
    },
  ],
  variables: [
    {
      id: "v1",
      name: "vGroup",
      expr: { lang: "rhai", source: 'field("sp_azienda_dettagli.Citta")' },
      scope: "group",
      resetOn: "sp_azienda_dettagli.Citta",
    },
    {
      id: "v2",
      name: "vRow",
      expr: { lang: "rhai", source: "1" },
      scope: "row",
      resetOn: "sp_azienda_dettagli",
    },
  ],
  losses: [
    {
      catalogId: "loss.data.connections",
      status: "outOfScope",
      sourceRef: "database",
      occurrenceId: "1e77a94e69ebc01e",
      nodeIds: ["hdrRagione"],
    },
  ],
  decisions: [
    {
      occurrenceId: "1e77a94e69ebc01e",
      catalogId: "loss.data.connections",
      sourceRef: "database",
      patch: { note: "kept" },
    },
  ],
};

// ── path validation helper (independent exact model walk) ────────────────────
const walkAllNodes = (document, visit) => {
  const walk = (node, scopes) => {
    visit(node, scopes);
    let childScopes = scopes;
    if (node.repeat) {
      const repeat = node.repeat;
      let full;
      const head = repeat.collectionPath.split(".")[0];
      const parent = [...scopes].reverse().find((s) => s.alias === head);
      if (parent) {
        const rest = repeat.collectionPath.split(".").slice(1).join(".");
        full = rest ? `${parent.targetPath}.${rest}` : parent.targetPath;
      } else {
        full = repeat.collectionPath;
      }
      const resolved = mod.resolveTargetModelPath(targetModel, full);
      if (resolved && resolved.node.kind === "array") {
        childScopes = [...scopes, { alias: repeat.alias, targetPath: resolved.modelPath }];
      }
    }
    for (const child of node.children ?? []) walk(child, childScopes);
    if (node.table) {
      for (const row of node.table.rows)
        for (const cell of row.cells)
          for (const child of cell.children) walk(child, childScopes);
    }
    for (const group of node.repeat?.groups ?? []) {
      if (group.header) walk(group.header, childScopes);
      if (group.footer) walk(group.footer, childScopes);
    }
  };
  walk(document, []);
};

const resolveBinding = (rawPath, scopes, aliasMap) => {
  const head = rawPath.split(".")[0];
  const scope = [...scopes].reverse().find((s) => s.alias === head);
  if (scope) {
    const rest = rawPath.split(".").slice(1).join(".");
    return mod.resolveTargetModelPath(
      targetModel,
      rest ? `${scope.targetPath}.${rest}` : scope.targetPath
    );
  }
  const global = aliasMap.get(head);
  if (global) {
    const rest = rawPath.split(".").slice(1).join(".");
    return mod.resolveTargetModelPath(
      targetModel,
      rest ? `${global}.${rest}` : global
    );
  }
  return mod.resolveTargetModelPath(targetModel, rawPath);
};

const validateMappedPaths = (out, model) => {
  const issues = [];
  const aliasMap = new Map();
  // First pass: collect global repeat alias -> target collection path.
  const collectRepeat = (node, scopes) => {
    let childScopes = scopes;
    if (node.repeat) {
      const raw = node.repeat.collectionPath;
      const head = raw.split(".")[0];
      const scope = [...scopes].reverse().find((s) => s.alias === head);
      let full = raw;
      if (scope) {
        const rest = raw.split(".").slice(1).join(".");
        full = rest ? `${scope.targetPath}.${rest}` : scope.targetPath;
      }
      const resolved = mod.resolveTargetModelPath(model, full);
      if (resolved) {
        if (resolved.node.kind !== "array") {
          issues.push(`repeat ${node.id} collection ${raw} is not an array`);
        }
        childScopes = [...scopes, { alias: node.repeat.alias, targetPath: resolved.modelPath }];
        aliasMap.set(node.repeat.alias, resolved.modelPath);
      } else {
        issues.push(`repeat ${node.id} collection ${raw} does not resolve`);
      }
    }
    for (const child of node.children ?? []) collectRepeat(child, childScopes);
    if (node.table) {
      for (const row of node.table.rows)
        for (const cell of row.cells)
          for (const child of cell.children) collectRepeat(child, childScopes);
    }
    for (const group of node.repeat?.groups ?? []) {
      if (group.header) collectRepeat(group.header, childScopes);
      if (group.footer) collectRepeat(group.footer, childScopes);
    }
  };
  collectRepeat(out.document, []);

  const checkLeaf = (label, raw, scopes, allowArray = false) => {
    if (!raw) return;
    if (raw.startsWith("@") || raw.startsWith("?")) return;
    const resolved = resolveBinding(raw, scopes, aliasMap);
    if (!resolved) {
      issues.push(`${label} "${raw}" does not resolve exactly`);
      return;
    }
    if (allowArray) {
      if (resolved.node.kind !== "array") issues.push(`${label} "${raw}" is not an array`);
    } else if (!["string", "number", "date", "boolean", "mixed"].includes(resolved.node.kind)) {
      issues.push(`${label} "${raw}" resolves to ${resolved.node.kind}`);
    }
  };

  const checkExpr = (label, expr, scopes) => {
    if (!expr) return;
    for (const match of expr.source.matchAll(/\bfield\(\s*(?:"([^"]*)"|'([^']*)')\s*\)/g)) {
      checkLeaf(`${label} expr`, match[1] ?? match[2] ?? "", scopes);
    }
  };

  const walkNode = (node, scopes) => {
    checkLeaf(`node ${node.id} data`, node.data?.fieldPath, scopes);
    checkExpr(`node ${node.id} data`, node.data?.expr, scopes);
    if (node.condition) checkLeaf(`node ${node.id} condition`, node.condition.fieldPath, scopes);
    for (const run of node.runs ?? []) {
      checkLeaf(`node ${node.id} run`, run.fieldPath, scopes);
      checkExpr(`node ${node.id} run`, run.expr, scopes);
    }
    if (node.image?.path) checkLeaf(`node ${node.id} image`, node.image.path, scopes);
    checkExpr(`node ${node.id} hideWhen`, node.hideWhen, scopes);
    for (const rule of node.styleWhen ?? []) checkExpr(`node ${node.id} styleWhen`, rule.condition, scopes);
    if (node.crosstab) {
      const def = node.crosstab;
      for (const p of [def.rowKeyPath, def.colKeyPath, def.measurePath]) checkLeaf(`node ${node.id} crosstab`, p, []);
      for (const p of [...(def.rowKeys ?? []), ...(def.colKeys ?? [])]) checkLeaf(`node ${node.id} crosstab`, p, []);
    }
    if (node.chart && !node.chart.empty) {
      checkLeaf(`node ${node.id} chart`, node.chart.categoryPath, []);
      for (const s of node.chart.series) checkLeaf(`node ${node.id} chart series`, s.path, []);
    }
    if (node.gauge) checkLeaf(`node ${node.id} gauge`, node.gauge.valuePath, scopes);
    if (node.sparkline) {
      checkLeaf(`node ${node.id} sparkline`, node.sparkline.categoryPath, []);
      checkLeaf(`node ${node.id} sparkline`, node.sparkline.valuePath, []);
    }
    if (node.map) {
      checkLeaf(`node ${node.id} map regions`, node.map.regionsPath, scopes, true);
      checkLeaf(`node ${node.id} map name`, node.map.namePath, []);
      checkLeaf(`node ${node.id} map value`, node.map.valuePath, []);
      checkLeaf(`node ${node.id} map geometry`, node.map.geometryPath, []);
    }
    let childScopes = scopes;
    if (node.repeat) {
      const repeat = node.repeat;
      const head = repeat.collectionPath.split(".")[0];
      const scope = [...scopes].reverse().find((s) => s.alias === head);
      let full = repeat.collectionPath;
      if (scope) {
        const rest = repeat.collectionPath.split(".").slice(1).join(".");
        full = rest ? `${scope.targetPath}.${rest}` : scope.targetPath;
      }
      const resolved = mod.resolveTargetModelPath(model, full);
      if (resolved) {
        childScopes = [...scopes, { alias: repeat.alias, targetPath: resolved.modelPath }];
      }
      checkExpr(`repeat ${node.id} filter`, repeat.filter, childScopes);
      for (const group of repeat.groups ?? []) {
        checkLeaf(`repeat ${node.id} group key`, group.keyPath, childScopes);
      }
    }
    for (const child of node.children ?? []) walkNode(child, childScopes);
    if (node.table) {
      for (const row of node.table.rows)
        for (const cell of row.cells)
          for (const child of cell.children) walkNode(child, childScopes);
    }
    for (const group of node.repeat?.groups ?? []) {
      if (group.header) walkNode(group.header, childScopes);
      if (group.footer) walkNode(group.footer, childScopes);
    }
  };
  walkNode(out.document, []);
  for (const total of out.totals ?? []) {
    checkLeaf(`total ${total.id} field`, total.fieldPath, []);
    if (total.resetOn) checkLeaf(`total ${total.id} resetOn`, total.resetOn, []);
  }
  for (const variable of out.variables ?? []) {
    checkExpr(`variable ${variable.id}`, variable.expr, []);
    if (variable.resetOn && variable.scope === "group") {
      checkLeaf(`variable ${variable.id} resetOn`, variable.resetOn, []);
    }
  }
  for (const field of out.fields ?? []) {
    if (!field.sourceId && !field.modelPath) continue;
    if (field.modelPath) {
      const resolved = mod.resolveTargetModelPath(model, field.modelPath);
      if (!resolved || !["string", "number", "date", "boolean", "mixed"].includes(resolved.node.kind)) {
        issues.push(`fields[].modelPath "${field.modelPath}" does not resolve to a leaf`);
      }
    }
    if (field.path && !field.path.startsWith("@") && !field.path.startsWith("?")) {
      const resolved = resolveBinding(field.path, [], aliasMap);
      if (!resolved || !["string", "number", "date", "boolean", "mixed"].includes(resolved.node.kind)) {
        issues.push(`fields[].path "${field.path}" does not resolve to a leaf`);
      }
    }
  }
  for (const source of out.dataSources ?? []) {
    if (source.id === out.dataSources[0]?.id) continue;
  }
  return issues;
};

const nodeById = (document, id) => {
  let found;
  walkAllNodes(document, (node) => {
    if (node.id === id) found = node;
  });
  return found;
};

const originalSnapshot = JSON.stringify(ir);
const targetSnapshot = JSON.stringify(targetModel);

// ── 1. full auto-mapping ────────────────────────────────────────────────────
const plan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel,
});
check("plan is ok and complete", plan.ok && plan.complete, JSON.stringify(plan.errors));
check("no unmapped sources", plan.unmappedSources.length === 0);
check("no unmapped fields", plan.unmappedFields.length === 0, JSON.stringify(plan.unmappedFields));
check("no ambiguous mappings", plan.ambiguous.length === 0, JSON.stringify(plan.ambiguous));
check("planMapping does not mutate IR", JSON.stringify(ir) === originalSnapshot);
check("planMapping does not mutate targetModel", JSON.stringify(targetModel) === targetSnapshot);
check(
  "table auto-match canonical target case",
  plan.tableMap["sp_Azienda_Dettagli"] === "DataSetDeckReport.SP_Azienda_dettagli" &&
    plan.tableMap["sp_NoloVeicolo_Dettaglio"] === "DataSetDeckReport.sp_noloveicolo_dettaglio" &&
    plan.tableMap["sp_NoloVeicoloMovimento_Dettaglio"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio",
  JSON.stringify(plan.tableMap)
);
check(
  "field auto-match canonical target case",
  plan.fieldMap["sp_Azienda_Dettagli.RagioneSociale"] ===
    "DataSetDeckReport.SP_Azienda_dettagli.ragioneSociale" &&
    plan.fieldMap["sp_Azienda_Dettagli.Citta"] ===
      "DataSetDeckReport.SP_Azienda_dettagli.CITTA" &&
    plan.fieldMap["sp_NoloVeicolo_Dettaglio.Km"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.KM" &&
    plan.fieldMap["sp_NoloVeicoloMovimento_Dettaglio.RientroKm"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio.RientroKm",
  JSON.stringify(plan.fieldMap)
);
check(
  "plan field records carry absolute target path and metadata",
  plan.fields.every(
    (field) =>
      mod.resolveTargetModelPath(targetModel, field.targetModelPath) !== undefined &&
      field.legacyFieldKey === `${field.legacyTableKey}.${field.legacyColumnPath}`
  )
);
check(
  "duplicate target field path produces a warning",
  plan.warnings.some((warning) => warning.code === "fields.duplicateTargetPath")
);
const planSnapshot = JSON.stringify(plan);
const out = mod.applyMapping(ir, plan);
check("applyMapping returns a new IR", out !== ir);
check("applyMapping does not mutate the source IR", JSON.stringify(ir) === originalSnapshot);
check("applyMapping does not mutate the plan", JSON.stringify(plan) === planSnapshot);
check(
  "dataSources replaced by the target source",
  out.dataSources.length === 1 &&
    out.dataSources[0].id === "DataSetDeckReport" &&
    out.dataSources[0].kind === "dataset" &&
    eq(out.dataSources[0].model, targetModel),
  JSON.stringify(out.dataSources.map((source) => source.id))
);
check(
  "loss ledger and decisions untouched",
  eq(out.losses, ir.losses) && eq(out.decisions, ir.decisions)
);

const expectPath = (id, pathValue) => {
  const node = nodeById(out.document, id);
  const actual = node?.data?.fieldPath;
  check(`node ${id} path = ${pathValue}`, actual === pathValue, String(actual));
};
expectPath("hdrRagione", "DataSetDeckReport.SP_Azienda_dettagli.ragioneSociale");
expectPath("hdrCond", "DataSetDeckReport.SP_Azienda_dettagli.CITTA");
expectPath("n1Citta", "sp_Azienda_Dettagli.CITTA");
expectPath("detRag", "sp_azienda_dettagli.ragioneSociale");
expectPath("detId", "sp_azienda_dettagli.idAzienda");
expectPath("detCondField", "sp_azienda_dettagli.CITTA");
expectPath("vehTarga", "veicolo.Targa");
expectPath("vehKm", "veicolo.KM");
expectPath("movKm", "mov.RientroKm");
expectPath("movData", "mov.rientroData");
expectPath("movNote", "mov.Note");
expectPath("movTarga", "mov.Targa");
expectPath("tblCellField", "DataSetDeckReport.SP_Azienda_dettagli.CITTA");
expectPath("tblCellField2", "DataSetDeckReport.sp_noloveicolo_dettaglio.Targa");

const hdrCond = nodeById(out.document, "hdrCond");
check(
  "condition fieldPath canonical",
  hdrCond.condition.fieldPath === "DataSetDeckReport.SP_Azienda_dettagli.idAzienda",
  hdrCond.condition.fieldPath
);
const hdrRuns = nodeById(out.document, "hdrRuns");
check(
  "dynamic run fieldPath canonical",
  hdrRuns.runs[1].fieldPath === "DataSetDeckReport.SP_Azienda_dettagli.PartitaIva",
  hdrRuns.runs[1].fieldPath
);
const detRuns = nodeById(out.document, "detRuns");
check(
  "dynamic run fieldPath inside repeat uses alias",
  detRuns.runs[0].fieldPath === "sp_azienda_dettagli.PartitaIva",
  detRuns.runs[0].fieldPath
);
const detCond = nodeById(out.document, "detCond");
check(
  "condition inside repeat uses alias",
  detCond.condition.fieldPath === "sp_azienda_dettagli.idAzienda",
  detCond.condition.fieldPath
);
const hdrExpr = nodeById(out.document, "hdrExpr");
check(
  "expression field() paths rewritten canonical",
  hdrExpr.data.expr.source ===
    'field("DataSetDeckReport.SP_Azienda_dettagli.CITTA") + " - " + field("DataSetDeckReport.sp_noloveicolo_dettaglio.Targa")',
  hdrExpr.data.expr.source
);
const detExpr = nodeById(out.document, "detExpr");
check(
  "expression inside repeat uses alias and target case",
  detExpr.data.expr.source === 'field("sp_azienda_dettagli.CITTA")',
  detExpr.data.expr.source
);
const hdrImage = nodeById(out.document, "hdrImage");
check(
  "image data path canonical",
  hdrImage.image.path === "DataSetDeckReport.sp_noloveicolo_dettaglio.marca",
  hdrImage.image.path
);
const detail = nodeById(out.document, "detail");
check(
  "repeat collectionPath canonical",
  detail.repeat.collectionPath === "DataSetDeckReport.SP_Azienda_dettagli",
  detail.repeat.collectionPath
);
check(
  "group keyPath canonical (alias-relative)",
  detail.repeat.groups[0].keyPath === "sp_azienda_dettagli.CITTA",
  detail.repeat.groups[0].keyPath
);
check(
  "group band field rewritten",
  detail.repeat.groups[0].header.data.fieldPath ===
    "sp_azienda_dettagli.ragioneSociale"
);
const mov = nodeById(out.document, "mov");
check(
  "nested target table collectionPath canonical",
  mov.repeat.collectionPath ===
    "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio",
  mov.repeat.collectionPath
);
const xtab = nodeById(out.document, "xtab");
check(
  "crosstab paths rewritten",
  xtab.crosstab.rowKeyPath === "mov.Targa" &&
    xtab.crosstab.colKeyPath === "mov.Note" &&
    xtab.crosstab.measurePath === "mov.RientroKm" &&
    eq(xtab.crosstab.rowKeys, ["mov.Targa"]) &&
    eq(xtab.crosstab.colKeys, ["mov.Note"]),
  JSON.stringify(xtab.crosstab)
);
const chart = nodeById(out.document, "chart");
check(
  "chart paths rewritten",
  chart.chart.categoryPath === "mov.Targa" &&
    chart.chart.series[0].path === "mov.RientroKm"
);
const gauge = nodeById(out.document, "gauge");
check(
  "gauge path rewritten absolute at root",
  gauge.gauge.valuePath === "DataSetDeckReport.sp_noloveicolo_dettaglio.KM",
  gauge.gauge.valuePath
);
const spark = nodeById(out.document, "spark");
check(
  "sparkline paths rewritten",
  spark.sparkline.categoryPath === "mov.Targa" &&
    spark.sparkline.valuePath === "mov.RientroKm"
);
const map = nodeById(out.document, "map");
check(
  "map paths rewritten",
  map.map.regionsPath === "veicolo" &&
    map.map.namePath === "veicolo.Targa" &&
    map.map.valuePath === "veicolo.KM" &&
    map.map.geometryPath === "veicolo.marca",
  JSON.stringify(map.map)
);
check(
  "totals rewritten",
  out.totals[0].fieldPath === "veicolo.KM" &&
    out.totals[1].fieldPath === "sp_azienda_dettagli.idAzienda" &&
    out.totals[1].resetOn === "sp_azienda_dettagli.CITTA",
  JSON.stringify(out.totals)
);
check(
  "group variable resetOn matches rewritten group key",
  out.variables[0].resetOn === "sp_azienda_dettagli.CITTA" &&
    out.variables[0].expr.source ===
      'field("DataSetDeckReport.SP_Azienda_dettagli.CITTA")',
  JSON.stringify(out.variables[0])
);
check(
  "row variable resetOn keeps preserved repeat alias",
  out.variables[1].resetOn === "sp_azienda_dettagli",
  JSON.stringify(out.variables[1])
);

// fields[] canonical, metadata preserved, deduped.
const fieldByPath = new Map(out.fields.map((field) => [field.path, field]));
check(
  "non-model parameter field preserved",
  fieldByPath.get("@Titolo")?.type === "string" &&
    fieldByPath.get("@Titolo")?.label === "Titolo"
);
check(
  "fields[] deduped exact paths",
  out.fields.filter((field) => field.path === "sp_azienda_dettagli.CITTA").length === 1 &&
    out.fields.length === ir.fields.length - 1,
  `count=${out.fields.length}`
);
const detField = fieldByPath.get("sp_azienda_dettagli.ragioneSociale");
check(
  "fields[] entry rewritten (path/sourceId/modelPath, metadata preserved)",
  detField?.sourceId === "DataSetDeckReport" &&
    detField?.modelPath === "DataSetDeckReport.SP_Azienda_dettagli.ragioneSociale" &&
    detField?.label === "Ragione Sociale" &&
    detField?.type === "string",
  JSON.stringify(detField)
);
const idField = fieldByPath.get("sp_azienda_dettagli.idAzienda");
check(
  "fields[] number format preserved",
  idField?.format?.kind === "number" &&
    idField?.format?.pattern === "#,##0" &&
    idField?.label === "Id Azienda" &&
    idField?.modelPath === "DataSetDeckReport.SP_Azienda_dettagli.idAzienda"
);
const dataField = out.fields.find(
  (field) =>
    field.modelPath ===
    "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio.rientroData"
);
check(
  "fields[] column canonical case",
  dataField?.type === "date" &&
    dataField?.path ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio.rientroData",
  JSON.stringify(dataField)
);
check(
  "no legacy sourceId/modelPath remains in fields[]",
  out.fields.every(
    (field) =>
      !field.sourceId || field.sourceId === "DataSetDeckReport"
  ) &&
    out.fields.every(
      (field) =>
        !field.modelPath || field.modelPath.startsWith("DataSetDeckReport.")
    )
);

const issues = validateMappedPaths(out, targetModel);
check("every rewritten path resolves exactly in the target model", issues.length === 0, issues.slice(0, 5).join("; "));
const diagnostics = tree.bindingDiagnostics(out);
check(
  "modelTree bindingDiagnostics accepts the mapped IR",
  diagnostics.length === 0,
  diagnostics.map((d) => `${d.code}:${d.fieldPath ?? d.path}`).slice(0, 5).join("; ")
);

// ── 2. persistence roundtrip ────────────────────────────────────────────────
const saved = mod.toSavedMapping(plan);
const sameMap = (a, b) =>
  eq(Object.entries(a).sort(([x], [y]) => x.localeCompare(y)), Object.entries(b).sort(([x], [y]) => x.localeCompare(y)));
check(
  "saved mapping is versioned canonical",
  saved.version === 1 &&
    saved.targetSourceId === "DataSetDeckReport" &&
    saved.targetModelId === "DataSetDeckReport" &&
    sameMap(saved.tableMap, plan.tableMap) &&
    sameMap(saved.fieldMap, plan.fieldMap)
);
const text = mod.serializeMapping(plan);
const parsed = mod.parseMapping(text);
check("parseMapping roundtrip", eq(parsed, saved));
const savedResult = mod.applySavedMapping(ir, text, targetModel);
check(
  "applySavedMapping produces the same IR",
  savedResult.ok && savedResult.complete && eq(savedResult.ir, out),
  savedResult.errors.map((e) => e.message).join("; ")
);
let versionRefused = false;
try {
  mod.parseMapping(JSON.stringify({ ...saved, version: 2 }));
} catch (error) {
  versionRefused = error instanceof mod.MappingError && error.code === "mapping.version";
}
check("parseMapping refuses unknown version", versionRefused);
let invalidRefused = false;
try {
  mod.parseMapping("{not json");
} catch (error) {
  invalidRefused = error instanceof mod.MappingError && error.code === "mapping.invalid";
}
check("parseMapping refuses invalid JSON", invalidRefused);

// ── 3. existing target source kind/description/query preserved ──────────────
const withTarget = clone(ir);
withTarget.dataSources.push({
  id: "DataSetDeckReport",
  kind: "customKind",
  description: "Deck model",
  query: "SELECT 1",
});
const preservedResult = mod.mapReport(withTarget, {
  ir: withTarget,
  targetSourceId: "DataSetDeckReport",
  targetModel,
});
check(
  "existing target source kind/description/query preserved",
  preservedResult.ok &&
    preservedResult.ir.dataSources.length === 1 &&
    preservedResult.ir.dataSources[0].kind === "customKind" &&
    preservedResult.ir.dataSources[0].description === "Deck model" &&
    preservedResult.ir.dataSources[0].query === "SELECT 1" &&
    eq(preservedResult.ir.dataSources[0].model, targetModel)
);

// ── 4. explicit maps with wrong case / relative values canonicalize ─────────
const explicitIr = clone(ir);
const explicitPlan = mod.planMapping(explicitIr, {
  ir: explicitIr,
  targetSourceId: "Deck",
  targetModel,
  tableMap: {
    sp_Azienda_Dettagli: "sp_azienda_dettagli",
    sp_NoloVeicolo_Dettaglio: "SP_NOLOVEICOLO_DETTAGLIO",
    sp_NoloVeicoloMovimento_Dettaglio:
      "DataSetDeckReport.sp_noloveicolo_dettaglio.sp_noloveicolo_movimento_dettaglio",
  },
  fieldMap: {
    "sp_azienda_dettagli.RagioneSociale": "ragionesociale",
    "sp_Azienda_Dettagli.Citta": "DataSetDeckReport.SP_Azienda_dettagli.citta",
    "sp_noloveicolo_dettaglio.Km": "km",
  },
});
check(
  "explicit maps resolve relative/absolute values with declared case",
  explicitPlan.ok &&
    explicitPlan.tableMap["sp_Azienda_Dettagli"] === "DataSetDeckReport.SP_Azienda_dettagli" &&
    explicitPlan.tableMap["sp_NoloVeicoloMovimento_Dettaglio"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.SP_NoloVeicolo_Movimento_Dettaglio" &&
    explicitPlan.fieldMap["sp_Azienda_Dettagli.RagioneSociale"] ===
      "DataSetDeckReport.SP_Azienda_dettagli.ragioneSociale" &&
    explicitPlan.fieldMap["sp_Azienda_Dettagli.Citta"] ===
      "DataSetDeckReport.SP_Azienda_dettagli.CITTA" &&
    explicitPlan.fieldMap["sp_NoloVeicolo_Dettaglio.Km"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.KM",
  JSON.stringify({ errors: explicitPlan.errors, tableMap: explicitPlan.tableMap, fieldMap: explicitPlan.fieldMap })
);
check(
  "explicit mapping marks via=explicit",
  explicitPlan.tables.find((t) => t.legacyTableKey === "sp_Azienda_Dettagli")?.via === "explicit" &&
    explicitPlan.fields.find((f) => f.legacyFieldKey === "sp_Azienda_Dettagli.RagioneSociale")?.via === "explicit"
);

// ── 5. partial mapping: unmapped field retained source ──────────────────────
const partialIr = clone(ir);
partialIr.dataSources[0].model.root.item.children.push({ name: "Extra", kind: "string" });
partialIr.document.children.push({
  id: "extraField",
  kind: "field",
  data: { fieldPath: "sp_Azienda_Dettagli.Extra" },
});
partialIr.fields.push(
  fieldEntry(
    "sp_azienda_dettagli.Extra",
    "string",
    "sp_Azienda_Dettagli",
    "sp_Azienda_Dettagli.Extra"
  )
);
const partialPlan = mod.planMapping(partialIr, {
  ir: partialIr,
  targetSourceId: "DataSetDeckReport",
  targetModel,
});
check(
  "unmapped field reported, plan still applicable",
  partialPlan.ok &&
    !partialPlan.complete &&
    partialPlan.unmappedFields.some((f) => f.legacyFieldKey === "sp_Azienda_Dettagli.Extra" && f.reason === "no-match") &&
    partialPlan.retainedLegacySourceIds.includes("sp_Azienda_Dettagli") &&
    !partialPlan.removedLegacySourceIds.includes("sp_Azienda_Dettagli") &&
    partialPlan.removedLegacySourceIds.includes("sp_NoloVeicolo_Dettaglio"),
  JSON.stringify({ unmapped: partialPlan.unmappedFields, retained: partialPlan.retainedLegacySourceIds })
);
const partialOut = mod.applyMapping(partialIr, partialPlan);
check(
  "partial apply keeps unmapped path and retains its legacy source",
  partialOut.dataSources.some((s) => s.id === "sp_Azienda_Dettagli") &&
    partialOut.dataSources.some((s) => s.id === "DataSetDeckReport") &&
    !partialOut.dataSources.some((s) => s.id === "sp_NoloVeicolo_Dettaglio") &&
    nodeById(partialOut.document, "extraField").data.fieldPath === "sp_Azienda_Dettagli.Extra" &&
    nodeById(partialOut.document, "hdrRagione").data.fieldPath ===
      "DataSetDeckReport.SP_Azienda_dettagli.ragioneSociale"
);

// ── 6. ambiguity refusal (tables and fields) ────────────────────────────────
const ambiguousTableModel = {
  version: 1,
  root: {
    name: "DataSetDeckReport",
    kind: "object",
    children: [
      {
        name: "GroupA",
        kind: "object",
        children: [
          {
            name: "SP_Azienda_dettagli",
            kind: "array",
            item: { name: "SP_Azienda_dettagli", kind: "object", children: [{ name: "ragioneSociale", kind: "string" }] },
          },
        ],
      },
      {
        name: "GroupB",
        kind: "object",
        children: [
          {
            name: "sp_azienda_dettagli",
            kind: "array",
            item: { name: "sp_azienda_dettagli", kind: "object", children: [{ name: "ragioneSociale", kind: "string" }] },
          },
        ],
      },
    ],
  },
};
const ambTablePlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: ambiguousTableModel,
});
check(
  "ambiguous table auto-match is reported and left unmapped",
  ambTablePlan.ok &&
    ambTablePlan.ambiguous.some((a) => a.kind === "table" && a.legacyKey === "sp_Azienda_Dettagli" && a.candidates.length === 2) &&
    ambTablePlan.unmappedSources.some((s) => s.legacyTableKey === "sp_Azienda_Dettagli" && s.reason === "ambiguous") &&
    !("sp_Azienda_Dettagli" in ambTablePlan.tableMap) &&
    ambTablePlan.unmappedFields.some((f) => f.legacyTableKey === "sp_Azienda_Dettagli" && f.reason === "table-unmapped"),
  JSON.stringify(ambTablePlan.ambiguous)
);
const ambTableOut = mod.applyMapping(ir, ambTablePlan);
check(
  "ambiguous table is never guessed on apply",
  nodeById(ambTableOut.document, "detail").repeat.collectionPath === "sp_Azienda_Dettagli" &&
    nodeById(ambTableOut.document, "detRag").data.fieldPath === "sp_azienda_dettagli.RagioneSociale"
);

const ambiguousFieldModel = {
  version: 1,
  root: {
    name: "DataSetDeckReport",
    kind: "object",
    children: [
      {
        name: "SP_Azienda_dettagli",
        kind: "array",
        item: {
          name: "SP_Azienda_dettagli",
          kind: "object",
          children: [
            {
              name: "Anagrafica",
              kind: "object",
              children: [{ name: "ragioneSociale", kind: "string" }],
            },
            {
              name: "Fiscale",
              kind: "object",
              children: [{ name: "ragioneSociale", kind: "string" }],
            },
            { name: "CITTA", kind: "string" },
            { name: "PartitaIva", kind: "string" },
            { name: "idAzienda", kind: "number" },
            { name: "DataFondazione", kind: "date" },
          ],
        },
      },
      {
        name: "sp_noloveicolo_dettaglio",
        kind: "array",
        item: {
          name: "sp_noloveicolo_dettaglio",
          kind: "object",
          children: [
            { name: "Targa", kind: "string" },
            { name: "marca", kind: "string" },
            { name: "KM", kind: "number" },
            { name: "Attivo", kind: "boolean" },
            {
              name: "SP_NoloVeicolo_Movimento_Dettaglio",
              kind: "array",
              item: {
                name: "SP_NoloVeicolo_Movimento_Dettaglio",
                kind: "object",
                children: [
                  { name: "Targa", kind: "string" },
                  { name: "rientroData", kind: "date" },
                  { name: "RientroKm", kind: "number" },
                  { name: "Note", kind: "string" },
                ],
              },
            },
          ],
        },
      },
    ],
  },
};
const ambFieldPlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: ambiguousFieldModel,
});
check(
  "ambiguous field auto-match is reported and left unmapped",
  ambFieldPlan.ok &&
    ambFieldPlan.ambiguous.some(
      (a) =>
        a.kind === "field" &&
        a.legacyKey === "sp_Azienda_Dettagli.RagioneSociale" &&
        a.candidates.length === 2
    ) &&
    ambFieldPlan.unmappedFields.some(
      (f) =>
        f.legacyFieldKey === "sp_Azienda_Dettagli.RagioneSociale" &&
        f.reason === "ambiguous"
    ) &&
    !("sp_Azienda_Dettagli.RagioneSociale" in ambFieldPlan.fieldMap),
  JSON.stringify(ambFieldPlan.ambiguous)
);
const ambFieldOut = mod.applyMapping(ir, ambFieldPlan);
check(
  "ambiguous field is never guessed on apply",
  nodeById(ambFieldOut.document, "hdrRagione").data.fieldPath ===
    "sp_azienda_dettagli.RagioneSociale" &&
    nodeById(ambFieldOut.document, "detId").data.fieldPath === "sp_azienda_dettagli.idAzienda"
);
const ambFieldResolvedPlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: ambiguousFieldModel,
  fieldMap: {
    "sp_Azienda_Dettagli.RagioneSociale": "Anagrafica.ragioneSociale",
  },
});
check(
  "explicit fieldMap resolves an ambiguous auto-match",
  ambFieldResolvedPlan.ok &&
    ambFieldResolvedPlan.fieldMap["sp_Azienda_Dettagli.RagioneSociale"] ===
      "DataSetDeckReport.SP_Azienda_dettagli.Anagrafica.ragioneSociale" &&
    !ambFieldResolvedPlan.unmappedFields.some(
      (f) => f.legacyFieldKey === "sp_Azienda_Dettagli.RagioneSociale"
    )
);

// ── 7. type mismatch warning / refusal, mixed accepts ───────────────────────
const mismatchModel = clone(targetModel);
mismatchModel.root.children[1].item.children[2].kind = "string"; // KM: number -> string
const mismatchPlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: mismatchModel,
});
check(
  "type mismatch is reported as warning + error and refused",
  !mismatchPlan.ok &&
    mismatchPlan.warnings.some((w) => w.code === "field.typeMismatch") &&
    mismatchPlan.errors.some((e) => e.code === "field.typeMismatch") &&
    mismatchPlan.unmappedFields.some(
      (f) => f.legacyFieldKey === "sp_NoloVeicolo_Dettaglio.Km" && f.reason === "type-mismatch"
    ) &&
    !("sp_NoloVeicolo_Dettaglio.Km" in mismatchPlan.fieldMap)
);
let refused = false;
try {
  mod.applyMapping(ir, mismatchPlan);
} catch (error) {
  refused = error instanceof mod.MappingError && error.code === "mapping.refused";
}
check("applyMapping refuses a type-mismatched plan", refused);
const mismatchAllowedPlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: mismatchModel,
  allowTypeMismatch: true,
});
check(
  "allowTypeMismatch keeps mapping as warning",
  mismatchAllowedPlan.ok &&
    mismatchAllowedPlan.warnings.some((w) => w.code === "field.typeMismatch") &&
    mismatchAllowedPlan.errors.length === 0 &&
    mismatchAllowedPlan.fieldMap["sp_NoloVeicolo_Dettaglio.Km"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.KM"
);
const mixedModel = clone(targetModel);
mixedModel.root.children[1].item.children[2].kind = "mixed"; // KM accepts number
const mixedPlan = mod.planMapping(ir, {
  ir,
  targetSourceId: "DataSetDeckReport",
  targetModel: mixedModel,
});
check(
  "target mixed leaf accepts any legacy type",
  mixedPlan.ok &&
    !mixedPlan.errors.some((e) => e.code === "field.typeMismatch") &&
    mixedPlan.fieldMap["sp_NoloVeicolo_Dettaglio.Km"] ===
      "DataSetDeckReport.sp_noloveicolo_dettaglio.KM"
);

// ── 8. real converted Crystal integration (guarded, local fixture) ──────────
const realPath =
  process.env.RPT_STUDIO_REAL_MAPPING_FIXTURE ??
  path.join(repoRoot, "samples", "local", "report.rpts");
if (fs.existsSync(realPath)) {
  const realIr = JSON.parse(fs.readFileSync(realPath, "utf8"));
  const realTarget = {
    version: 1,
    root: {
      name: "DataSetDeckReport",
      kind: "object",
      children: [],
    },
  };
  const tableNames = {
    sp_Azienda_Dettagli: "Azienda",
    sp_NoloVeicolo_Dettaglio: "NoloVeicolo",
    sp_NoloVeicoloMovimento_Dettaglio: "Movimento",
    sp_DocumentoTestata_Dettaglio: "DocumentoTestata",
    sp_Cliente_Dettaglio: "Cliente",
    sp_ClienteVeicolo_Dettaglio: "ClienteVeicolo",
  };
  const realTableMap = {};
  for (const source of realIr.dataSources) {
    const root = source.model?.root;
    if (!root) continue;
    const targetName = tableNames[source.id] ?? source.id;
    const columns = (root.item?.children ?? []).map((column) => ({
      name: column.name,
      kind: column.kind,
    }));
    if (source.id === "sp_NoloVeicoloMovimento_Dettaglio") {
      // Nest the movimento table under NoloVeicolo to exercise nested tables.
      const nolo = realTarget.root.children.find((t) => t.name === "NoloVeicolo");
      nolo.item.children.push({
        name: targetName,
        kind: "array",
        item: { name: targetName, kind: "object", children: columns },
      });
      realTableMap[source.id] =
        `DataSetDeckReport.NoloVeicolo.${targetName}`;
    } else {
      realTarget.root.children.push({
        name: targetName,
        kind: "array",
        item: { name: targetName, kind: "object", children: columns },
      });
      realTableMap[source.id] = `DataSetDeckReport.${targetName}`;
    }
  }
  const realPlan = mod.planMapping(realIr, {
    ir: realIr,
    targetSourceId: "DataSetDeckReport",
    targetModel: realTarget,
    tableMap: realTableMap,
  });
  check(
    "real report maps completely against nested DataSetDeckReport model",
    realPlan.ok && realPlan.complete,
    JSON.stringify({
      errors: realPlan.errors.slice(0, 3),
      ambiguous: realPlan.ambiguous.slice(0, 3),
      unmappedSources: realPlan.unmappedSources.slice(0, 3),
      unmappedFields: realPlan.unmappedFields.slice(0, 5),
    })
  );
  if (realPlan.ok) {
    const realOut = mod.applyMapping(realIr, realPlan);
    check(
      "real report dataSources replaced by target",
      realOut.dataSources.length === 1 &&
        realOut.dataSources[0].id === "DataSetDeckReport" &&
        eq(realOut.dataSources[0].model, realTarget)
    );
    check(
      "real report losses/decisions untouched",
      eq(realOut.losses, realIr.losses) && eq(realOut.decisions, realIr.decisions)
    );
    const realDiagnostics = tree.bindingDiagnostics(realOut);
    check(
      "real report mapped IR passes modelTree bindingDiagnostics",
      realDiagnostics.length === 0,
      realDiagnostics.map((d) => `${d.code}:${d.fieldPath ?? d.path}`).slice(0, 5).join("; ")
    );
    const realFieldsOk = realOut.fields
      .filter((f) => f.modelPath)
      .every(
        (f) =>
          f.sourceId === "DataSetDeckReport" &&
          f.modelPath.startsWith("DataSetDeckReport.") &&
          mod.resolveTargetModelPath(realTarget, f.modelPath) !== undefined
      );
    check("real report fields[] modelPaths canonical", realFieldsOk);
    // Expression refs must all point at target paths (or non-model params).
    const leftoverExpr = [];
    walkAllNodes(realOut.document, (node) => {
      for (const expr of [
        node.data?.expr,
        ...(node.runs ?? []).map((run) => run.expr),
      ]) {
        if (!expr) continue;
        for (const match of expr.source.matchAll(/\bfield\(\s*(?:"([^"]*)"|'([^']*)')\s*\)/g)) {
          const p = match[1] ?? match[2] ?? "";
          if (!p.startsWith("@") && !p.startsWith("?") && !p.startsWith("DataSetDeckReport.")) {
            leftoverExpr.push(p);
          }
        }
      }
    });
    check(
      "real report expressions reference canonical target paths",
      leftoverExpr.length === 0,
      leftoverExpr.slice(0, 5).join(", ")
    );
    const realSaved = mod.serializeMapping(realPlan);
    const realSavedResult = mod.applySavedMapping(realIr, realSaved, realTarget);
    check(
      "real report saved mapping roundtrip",
      realSavedResult.ok && eq(realSavedResult.ir, realOut)
    );
  }
} else {
  console.log("SKIP - real mapping fixture not present (set RPT_STUDIO_REAL_MAPPING_FIXTURE)");
}

// ── summary ─────────────────────────────────────────────────────────────────
console.log(`\n${failed === 0 ? "ALL PASS" : `${failed} FAILURE(S)`}`);
if (failed > 0) process.exit(1);
