#!/usr/bin/env node
// AI-assisted import CLI (v2-native).
//
// usage:
//   node dist/ai-import.cjs <input.rpt|.rpts|.rptz> [--out <dir>] [--id <id>]
//        [--provider heuristic|openai|heuristic+openai]
//        [--base-url <url>] [--model <name>] [--api-key <key>]
//        [--rounds N] [--layout-tool <rpt-layout-parity binary>]
//
// The CLI imports a legacy report (or loads an existing reportset), runs the
// AI repair loop, writes the canonical .rpts, the sealed .rptz, the loss
// ledger, the import report and the auditable ai-import-report.json.
import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import * as path from "node:path";
import {
  AiProvider,
  HeuristicThenModelProvider,
  LayoutCheckResult,
  OpenAiCompatibleProvider,
  createHeuristicProvider,
  importerForSource,
  runAssistedImport,
} from "./aiImport";
import {
  initCoreWasm,
  loadBytes,
  migrateReport,
  packReportset,
  probeContainer,
} from "./coreWasm";
import { initImportWasm } from "./importers/wasm";
import { referencedAssetPaths } from "./reportsetCore";
import { ProjectIR } from "./ir";

interface CliOptions {
  input: string;
  outDir: string;
  id?: string;
  provider: string;
  baseUrl?: string;
  model?: string;
  apiKey?: string;
  rounds: number;
  layoutTool?: string;
  json: boolean;
}

function usage(): string {
  return [
    "usage: ai-import <input.rpt|input.rpts|input.rptz> [options]",
    "",
    "  --out <dir>           output directory (default: <cwd>/<id>)",
    "  --id <id>             report id (default: input stem)",
    "  --provider <name>     heuristic | openai | heuristic+openai (default: env RPT_STUDIO_AI_PROVIDER or heuristic)",
    "  --base-url <url>      OpenAI-compatible base URL (default: env RPT_STUDIO_AI_BASE_URL or http://127.0.0.1:8080/v1)",
    "  --model <name>        model id (default: env RPT_STUDIO_AI_MODEL or qwen3.8-27b)",
    "  --api-key <key>       API key (default: env RPT_STUDIO_AI_API_KEY)",
    "  --rounds <n>          maximum repair rounds (default: 4)",
    "  --layout-tool <path>  rpt-layout-parity binary used to compare against the original .rpt",
    "  --json                print the ai-import report JSON on stdout",
  ].join("\n");
}

function parseArgs(argv: string[]): CliOptions {
  let input: string | undefined;
  let outDir: string | undefined;
  let id: string | undefined;
  let provider = process.env.RPT_STUDIO_AI_PROVIDER ?? "heuristic";
  let baseUrl: string | undefined;
  let model: string | undefined;
  let apiKey: string | undefined;
  let rounds = 4;
  let layoutTool: string | undefined;
  let json = false;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const value = (): string => {
      const next = argv[index + 1];
      if (!next) throw new Error(`${arg} requires a value`);
      index += 1;
      return next;
    };
    switch (arg) {
      case "--out":
      case "-o":
        outDir = value();
        break;
      case "--id":
        id = value();
        break;
      case "--provider":
        provider = value();
        break;
      case "--base-url":
        baseUrl = value();
        break;
      case "--model":
        model = value();
        break;
      case "--api-key":
        apiKey = value();
        break;
      case "--rounds":
        rounds = Math.max(1, Number.parseInt(value(), 10) || 4);
        break;
      case "--layout-tool":
        layoutTool = value();
        break;
      case "--json":
        json = true;
        break;
      case "--help":
      case "-h":
        console.log(usage());
        process.exit(0);
        break;
      default:
        if (arg.startsWith("-")) {
          throw new Error(`unknown argument ${arg}\n${usage()}`);
        }
        if (input) {
          throw new Error(`unexpected extra argument ${arg}\n${usage()}`);
        }
        input = arg;
    }
  }
  if (!input) {
    throw new Error(usage());
  }
  const absoluteInput = path.resolve(input);
  const stem = path.basename(absoluteInput).replace(/\.[^.]+$/, "");
  const reportId = (id ?? stem).replace(/[^A-Za-z0-9_-]/g, "-");
  return {
    input: absoluteInput,
    outDir: path.resolve(outDir ?? reportId),
    id: reportId,
    provider,
    baseUrl,
    model,
    apiKey,
    rounds,
    layoutTool,
    json,
  };
}

function buildProvider(options: CliOptions): AiProvider {
  const kind = options.provider.toLowerCase();
  if (kind === "heuristic" || kind === "offline") {
    return createHeuristicProvider();
  }
  const modelProvider = new OpenAiCompatibleProvider({
    baseUrl: options.baseUrl,
    model: options.model,
    apiKey: options.apiKey,
  });
  if (kind === "openai" || kind === "openai-compatible" || kind === "llm") {
    return modelProvider;
  }
  if (kind === "heuristic+openai" || kind === "auto") {
    return new HeuristicThenModelProvider(modelProvider);
  }
  throw new Error(`unknown provider ${JSON.stringify(options.provider)}`);
}

function layoutChecker(
  options: CliOptions,
  originalInput: string | undefined
): ((ir: ProjectIR, round: number) => LayoutCheckResult | undefined) | undefined {
  if (!options.layoutTool || !originalInput || !originalInput.toLowerCase().endsWith(".rpt")) {
    return undefined;
  }
  const tool = path.resolve(options.layoutTool);
  return (ir, round) => {
    const candidate = path.join(options.outDir, `.ai-candidate-${round}.rpts`);
    try {
      mkdirSync(options.outDir, { recursive: true });
      // The candidate is the canonical JSON text; the layout tool loads it as
      // a file form and compares it with the original .rpt.
      const text = JSON.stringify(ir);
      writeFileSync(candidate, text, "utf8");
      const run = spawnSync(
        tool,
        ["--original", originalInput, "--converted", candidate, "--json"],
        { encoding: "utf8", timeout: 180_000, maxBuffer: 16 * 1024 * 1024 }
      );
      if (run.status !== 0) {
        process.stderr.write(
          `[ai-import] layout check failed (round ${round}): ${run.stderr || run.stdout}\n`
        );
        return undefined;
      }
      const parsed = JSON.parse(run.stdout) as {
        score: number;
        verdict: string;
        metrics?: Record<string, number>;
        issues?: unknown[];
      };
      return {
        score: parsed.score,
        verdict: parsed.verdict,
        missingTexts: parsed.metrics?.missingTexts,
        extraTexts: parsed.metrics?.extraTexts,
        movedTexts: parsed.metrics?.movedTexts,
        missingGeometry: parsed.metrics?.missingGeometry,
        extraGeometry: parsed.metrics?.extraGeometry,
        issues: (parsed.issues ?? []).slice(0, 12).map((issue) => JSON.stringify(issue)),
      };
    } catch (err) {
      process.stderr.write(
        `[ai-import] layout check error (round ${round}): ${
          err instanceof Error ? err.message : String(err)
        }\n`
      );
      return undefined;
    } finally {
      try {
        // Remove the scratch candidate (best effort).
        spawnSync(process.platform === "win32" ? "cmd" : "rm", process.platform === "win32" ? ["/c", "del", "/q", candidate] : ["-f", candidate]);
      } catch {
        // ignore
      }
    }
  };
}

function readExistingReportset(input: string): {
  ir: ProjectIR;
  assets: Record<string, string>;
} {
  const bytes = readFileSync(input);
  if (probeContainer(new Uint8Array(bytes))) {
    const loaded = loadBytes(new Uint8Array(bytes));
    return { ir: migrateReport(loaded.manifest).ir, assets: loaded.assets };
  }
  const text = bytes.toString("utf8");
  const ir = migrateReport(text).ir;
  const assets: Record<string, string> = {};
  const root = path.dirname(input);
  for (const rel of referencedAssetPaths(ir)) {
    try {
      assets[rel] = readFileSync(path.join(root, rel)).toString("base64");
    } catch {
      // Missing asset: the runtime degrades with missingAsset; the packer
      // will refuse a missing referenced file, which is the correct loud error.
    }
  }
  return { ir, assets };
}

async function main(): Promise<void> {
  const options = parseArgs(process.argv.slice(2));
  const extensionRoot = path.resolve(__dirname, "..");
  initCoreWasm(extensionRoot);
  initImportWasm(extensionRoot);
  mkdirSync(options.outDir, { recursive: true });

  const lower = options.input.toLowerCase();
  const isLegacy = !lower.endsWith(".rpts") && !lower.endsWith(".rptz");
  let result: Awaited<ReturnType<typeof runAssistedImport>>;
  let assets: Record<string, string> = {};
  const provider = buildProvider(options);

  if (isLegacy) {
    const importerId = importerForSource(options.input);
    if (!importerId) {
      throw new Error(`unsupported input extension: ${path.basename(options.input)}`);
    }
    const bytes = new Uint8Array(readFileSync(options.input));
    result = await runAssistedImport({
      bytes,
      sourceName: path.basename(options.input),
      reportId: options.id!,
      importerId,
      provider,
      maxRounds: options.rounds,
      layoutCheck: layoutChecker(options, options.input),
      log: (event, data) => {
        if (!options.json) {
          process.stderr.write(`[ai-import] ${event}${data ? ` ${JSON.stringify(data)}` : ""}\n`);
        }
      },
    });
  } else {
    const loaded = readExistingReportset(options.input);
    assets = loaded.assets;
    result = await runAssistedImport({
      bytes: new Uint8Array(),
      sourceName: path.basename(options.input),
      reportId: options.id!,
      initialIr: loaded.ir,
      provider,
      maxRounds: options.rounds,
      log: (event, data) => {
        if (!options.json) {
          process.stderr.write(`[ai-import] ${event}${data ? ` ${JSON.stringify(data)}` : ""}\n`);
        }
      },
    });
  }

  const rptsPath = path.join(options.outDir, `${options.id}.rpts`);
  const rptzPath = path.join(options.outDir, `${options.id}.rptz`);
  writeFileSync(rptsPath, result.text, "utf8");
  const referenced = referencedAssetPaths(result.ir);
  const files: Record<string, string> = {};
  for (const rel of referenced) {
    if (assets[rel]) {
      files[rel] = assets[rel];
      continue;
    }
    try {
      files[rel] = readFileSync(path.join(path.dirname(options.input), rel)).toString("base64");
    } catch {
      // packReportset will fail loudly with the missing path list.
    }
  }
  const sealed = packReportset(result.text, JSON.stringify(files));
  writeFileSync(rptzPath, Buffer.from(sealed));
  writeFileSync(path.join(options.outDir, "loss-ledger.md"), result.ledger, "utf8");
  writeFileSync(
    path.join(options.outDir, "import-report.json"),
    `${JSON.stringify(result.ir.losses ?? [], null, 2)}\n`,
    "utf8"
  );
  const reportPath = path.join(options.outDir, "ai-import-report.json");
  writeFileSync(reportPath, `${JSON.stringify(result.report, null, 2)}\n`, "utf8");

  if (options.json) {
    console.log(JSON.stringify(result.report, null, 2));
  } else {
    const final = result.report.final;
    console.log(
      `assisted import ${options.id}: ${result.report.rounds.length} round(s), ` +
        `open losses ${result.report.initial.openLosses} -> ${final.openLosses}, ` +
        `validation errors ${final.validationErrors}, render errors ${final.renderErrors}` +
        (final.layoutScore !== undefined ? `, layout ${final.layoutScore.toFixed(3)} (${final.layoutVerdict})` : "")
    );
    console.log(`wrote ${rptsPath}`);
    console.log(`wrote ${rptzPath}`);
    console.log(`wrote ${reportPath}`);
  }
}

main().catch((err) => {
  process.stderr.write(`ai-import: ${err instanceof Error ? err.stack ?? err.message : String(err)}\n`);
  process.exit(1);
});
