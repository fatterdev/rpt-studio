// AI-assisted import tests: the v2-native repair loop, the deterministic
// heuristic solver (including the Crystal->Rhai translator), the OpenAI-
// compatible provider over a local mock endpoint, the edit patch decision
// replay, and the bundled CLI output (rpts + rptz + ledger + audit report).
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import esbuild from "../node_modules/esbuild/lib/main.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const extRoot = path.resolve(__dirname, "..");
const repoRoot = path.resolve(extRoot, "..");
const require = createRequire(import.meta.url);

let failed = 0;
const check = (name, cond, detail) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${!cond && detail ? ` - ${detail}` : ""}`);
  if (!cond) failed += 1;
};

function harness() {
  const out = path.join(os.tmpdir(), "rpt-aiimport-harness.js");
  esbuild.buildSync({
    stdin: {
      contents: [
        'export * as ai from "./src/aiImport";',
        'export * as core from "./src/coreWasm";',
        'export * as wasmImport from "./src/importers/wasm";',
        'export * as ir from "./src/ir";',
      ].join("\n"),
      resolveDir: extRoot,
      loader: "ts",
    },
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const harnessMod = harness();
const ai = harnessMod.ai;
const core = harnessMod.core;
const wasmImport = harnessMod.wasmImport;
const irMod = harnessMod.ir;

core.initCoreWasm(extRoot);
wasmImport.initImportWasm(extRoot);

const temp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-aiimport-"));
const occurrenceId = (catalogId, sourceRef) =>
  crypto
    .createHash("sha256")
    .update(`${catalogId}\0${sourceRef}`, "utf8")
    .digest("hex")
    .slice(0, 16);

// --- Crystal -> Rhai translator --------------------------------------------
console.log("formula translator:");
{
  const compile = (source) => {
    try {
      core.compileExpr(source);
      return true;
    } catch {
      return false;
    }
  };
  const nullTime = ai.translateCrystalFormula(
    "If IsNull({sp_Revisione_ProvaFreni.InizioMisura}) Then\n    Time(1, 2 ,3)\nelse\n    formatta_ora({sp_Revisione_ProvaFreni.InizioMisura});"
  );
  check(
    "null-guarded time formula lowers to a compiling Rhai script",
    typeof nullTime === "string" &&
      nullTime.includes('is_nil(field("sp_Revisione_ProvaFreni.InizioMisura"))') &&
      nullTime.includes('format_value(field("sp_Revisione_ProvaFreni.InizioMisura"), "HH:mm")') &&
      compile(nullTime),
    nullTime
  );
  const boolChr = ai.translateCrystalFormula(
    "if {sp_ClienteVeicolo_Dettaglio.ultimaRevEsterna} = True \nthen \nChr(254)\nelse \nChr(111)"
  );
  check(
    "Chr boolean formula lowers to a compiling Rhai script",
    typeof boolChr === "string" &&
      boolChr.includes('field("sp_ClienteVeicolo_Dettaglio.ultimaRevEsterna") == true') &&
      boolChr.includes("chr(254)") &&
      compile(boolChr),
    boolChr
  );
  const minTime = ai.translateCrystalFormula(
    'orarioMinore([formatta_ora(if isnull({A.Inizio}) then "" else {A.Inizio}), formatta_ora(if isnull({B.Inizio}) then "" else {B.Inizio})])'
  );
  check(
    "orarioMinore lowers to a compiling Rhai script",
    typeof minTime === "string" && minTime.includes("let __times") && compile(minTime),
    minTime
  );
  const maxTime = ai.translateCrystalFormula(
    'orarioMaggiore([formatta_ora({A.Fine}), formatta_ora({B.Fine})])'
  );
  check(
    "orarioMaggiore lowers to a compiling Rhai script",
    typeof maxTime === "string" && maxTime.includes("__t > __best") && compile(maxTime),
    maxTime
  );
  check(
    "an unknown formula shape stays unresolved",
    ai.translateCrystalFormula("if {A.X} = 1 then CustomThing() else 0") === undefined
  );
}

// --- edit patch + repair loop with a scripted provider ---------------------
console.log("repair loop:");
{
  const blank = core.migrateReport(
    fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
  ).ir;
  const editId = occurrenceId("loss.kind.image", "Picture1");
  const ir = structuredClone(blank);
  ir.losses = [
    {
      catalogId: "loss.kind.image",
      status: "open",
      sourceRef: "Picture1",
      occurrenceId: editId,
      message: "picture payload is not embeddable",
      nodeIds: [],
    },
  ];
  ir.decisions = [];
  const provider = {
    name: "scripted",
    async propose() {
      return {
        summary: "annotate the picture",
        actions: [
          {
            kind: "resolveLoss",
            occurrenceId: editId,
            patch: {
              kind: "edit",
              summary: "Annotate Picture1",
              ops: [
                { op: "set", path: "/document/notes", value: "Picture1 resolved by test" },
              ],
            },
          },
        ],
      };
    },
  };
  const result = await ai.runAssistedImport({
    bytes: new Uint8Array(),
    sourceName: "blank.rpts",
    reportId: "blank",
    initialIr: ir,
    provider,
    maxRounds: 2,
  });
  check("scripted provider resolves the loss", result.report.final.openLosses === 0);
  check("the decision is recorded", result.ir.decisions.length === 1);
  check(
    "the edit landed in the document",
    result.ir.document.notes === "Picture1 resolved by test"
  );
  check("the round is audited as accepted", result.report.rounds[0]?.outcome === "accepted");
  check("the ledger projects the decision", result.ledger.includes("Annotate Picture1"));
  check(
    "the canonical output validates",
    core.validateReport(result.text).errors.length === 0
  );
  check(
    "an already clean document stops without a provider call",
    (
      await ai.runAssistedImport({
        bytes: new Uint8Array(),
        sourceName: "blank.rpts",
        reportId: "blank",
        initialIr: { ...ir, losses: [], decisions: [] },
        provider: {
          name: "must-not-run",
          async propose() {
            throw new Error("should not be called");
          },
        },
      })
    ).report.rounds.length === 0
  );
  const rejecting = await ai.runAssistedImport({
    bytes: new Uint8Array(),
    sourceName: "blank.rpts",
    reportId: "blank",
    initialIr: ir,
    provider: {
      name: "bad",
      async propose() {
        return {
          actions: [
            {
              kind: "resolveLoss",
              occurrenceId: editId,
              patch: {
                kind: "edit",
                summary: "broken",
                ops: [{ op: "set", path: "not/a/pointer", value: 1 }],
              },
            },
          ],
        };
      },
    },
    maxRounds: 2,
  });
  check(
    "a rejected candidate keeps the loss and audits the rejection",
    rejecting.report.final.openLosses === 1 &&
      rejecting.report.rounds[0]?.outcome === "rejected"
  );
}

// --- heuristic provider on a neutral fixture -------------------------------
console.log("heuristic fixture:");
{
  const bytes = new Uint8Array(
    fs.readFileSync(path.join(repoRoot, "samples", "rdl", "order-summary.rdl"))
  );
  const result = await ai.runAssistedImport({
    bytes,
    sourceName: "order-summary.rdl",
    reportId: "order-summary",
    importerId: "rdl",
    provider: ai.createHeuristicProvider(),
    maxRounds: 3,
  });
  check(
    "RDL fixture imports and validates through the assisted flow",
    result.report.final.validationErrors === 0 && result.report.final.renderErrors === 0
  );
  check(
    "the audit report carries provider and initial/final summaries",
    result.report.schemaVersion === 1 &&
      result.report.provider.name === "heuristic" &&
      typeof result.report.initial.cost === "number" &&
      typeof result.report.final.cost === "number"
  );
}

// --- OpenAI-compatible provider over a local mock --------------------------
console.log("openai-compatible provider:");
{
  let requests = [];
  let rejectResponseFormat = true;
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (chunk) => (body += chunk));
    req.on("end", () => {
      const parsed = JSON.parse(body);
      requests.push(parsed);
      if (rejectResponseFormat && parsed.response_format) {
        res.writeHead(400, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: "response_format unsupported" }));
        return;
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          choices: [
            {
              message: {
                content: JSON.stringify({
                  summary: "model repair",
                  actions: [
                    { kind: "setNodeNotes", nodeId: "root", notes: "from the model" },
                  ],
                }),
              },
            },
          ],
        })
      );
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  try {
    const provider = new ai.OpenAiCompatibleProvider({
      baseUrl: `http://127.0.0.1:${port}/v1`,
      model: "test-model",
      timeoutMs: 10_000,
    });
    const proposal = await provider.propose({
      reportId: "orders",
      sourceName: "orders.rpt",
      round: 1,
      maxRounds: 3,
      layout: "positioned",
      document: irMod.blankIr(),
      semanticView: { id: "orders", outline: [] },
      openLosses: [],
      validation: { errors: [], warnings: [] },
      render: { ok: true, warnings: [], errors: [] },
      layoutSummary: { pages: 1, texts: 0, geometry: 0, warnings: 0, errors: 0 },
      history: [],
    });
    check(
      "the model response is parsed into actions",
      proposal.summary === "model repair" &&
        proposal.actions.length === 1 &&
        proposal.actions[0].kind === "setNodeNotes"
    );
    check(
      "response_format is retried without it when the server rejects it",
      requests.length === 2 &&
        requests[0].response_format?.type === "json_object" &&
        requests[1].response_format === undefined &&
        requests[1].model === "test-model"
    );
    const brief = JSON.parse(requests[1].messages[1].content);
    check(
      "the brief carries the semantic view and excludes the raw document field",
      brief.semanticView?.id === "orders" && !("document" in brief)
    );
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

// --- CLI --------------------------------------------------------------------
console.log("cli:");
{
  const cli = path.join(extRoot, "dist", "ai-import.cjs");
  if (!fs.existsSync(cli)) {
    check("dist/ai-import.cjs is built (run npm run compile)", false);
  } else {
    const outDir = path.join(temp, "cli-out");
    const run = spawnSync(
      process.execPath,
      [
        cli,
        path.join(repoRoot, "samples", "rdl", "order-summary.rdl"),
        "--out",
        outDir,
        "--provider",
        "heuristic",
        "--json",
      ],
      { encoding: "utf8", timeout: 120_000 }
    );
    check("the CLI exits 0", run.status === 0, run.stderr);
    const reportPath = path.join(outDir, "ai-import-report.json");
    const rptsPath = path.join(outDir, "order-summary.rpts");
    const rptzPath = path.join(outDir, "order-summary.rptz");
    check(
      "the CLI writes rpts, rptz, ledger, import report and audit report",
      fs.existsSync(rptsPath) &&
        fs.existsSync(rptzPath) &&
        fs.existsSync(path.join(outDir, "loss-ledger.md")) &&
        fs.existsSync(path.join(outDir, "import-report.json")) &&
        fs.existsSync(reportPath)
    );
    check(
      "the CLI rpts validates and the rptz probes as a sealed reportset",
      core.validateReport(fs.readFileSync(rptsPath, "utf8")).errors.length === 0 &&
        core.probeContainer(new Uint8Array(fs.readFileSync(rptzPath)))
    );
    const report = JSON.parse(fs.readFileSync(reportPath, "utf8"));
    check(
      "the CLI audit report is schemaVersion 1",
      report.schemaVersion === 1 && report.reportId === "order-summary"
    );
  }
}

fs.rmSync(temp, { recursive: true, force: true });

if (failed > 0) {
  console.error(`\n${failed} AI import test(s) failed`);
  process.exit(1);
}
console.log("\nAI-assisted import tests passed");
