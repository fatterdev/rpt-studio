// MCP tool: assisted_import_report. Imports a legacy report from the
// workspace, runs the AI-assisted repair loop (deterministic heuristic by
// default, optional OpenAI-compatible provider) and writes the canonical v2
// reportset plus the auditable ai-import-report.json. Uses the same
// orchestration as the CLI and the VS Code command (`aiImport.ts`).
import { promises as fsp } from "node:fs";
import * as path from "node:path";
import {
  HeuristicThenModelProvider,
  OpenAiCompatibleProvider,
  createHeuristicProvider,
  importerForSource,
  runAssistedImport,
} from "../aiImport";
import { canonicalIrText, packReportset } from "../coreWasm";
import { normalizePath } from "../reportsetPaths";
import { referencedAssetPaths } from "../reportsetCore";
import { redactSecrets } from "../redaction";
import { McpContext, REPORT_ID_PATTERN } from "./workspace";

interface AiToolResult {
  content: Array<{ type: "text"; text: string }>;
  isError?: boolean;
}

function ok(value: unknown): AiToolResult {
  return { content: [{ type: "text", text: redactSecrets(JSON.stringify(value, null, 2)) }] };
}

function fail(code: string, message: string): AiToolResult {
  return {
    content: [
      {
        type: "text",
        text: JSON.stringify({ errors: [{ severity: "error", code, message }] }, null, 2),
      },
    ],
    isError: true,
  };
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

export async function assistedImportTool(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<AiToolResult> {
  const sourcePath = args.sourcePath;
  if (typeof sourcePath !== "string" || sourcePath.trim().length === 0) {
    return fail("params.invalid", '"sourcePath" must be a non-empty string');
  }
  const workspace = normalizePath(path.resolve(ctx.workspace));
  const absolute = normalizePath(path.resolve(workspace, sourcePath));
  if (absolute !== workspace && !absolute.startsWith(`${workspace}/`)) {
    return fail("params.invalid", '"sourcePath" must stay inside the workspace');
  }
  const importerId = importerForSource(absolute);
  if (!importerId) {
    return fail(
      "params.invalid",
      `unsupported legacy extension for ${path.basename(absolute)} (.rpt/.rdl/.jrxml/.rptdesign/.frx/.mrt/.repx)`
    );
  }
  const stem = path.basename(absolute).replace(/\.[^.]+$/, "");
  const id =
    typeof args.id === "string" && args.id.trim().length > 0
      ? args.id.trim()
      : stem.replace(/[^A-Za-z0-9_-]/g, "-");
  if (!REPORT_ID_PATTERN.test(id)) {
    return fail("params.invalid", `"id" must match ${REPORT_ID_PATTERN.source}`);
  }
  const format = args.format === "sealed" ? "sealed" : "file";
  const overwrite = args.overwrite === true;
  const maxRounds =
    typeof args.maxRounds === "number" && Number.isFinite(args.maxRounds)
      ? Math.max(1, Math.min(20, Math.floor(args.maxRounds)))
      : 4;
  const providerKind =
    typeof args.provider === "string" ? args.provider.toLowerCase() : "heuristic";
  let provider;
  if (providerKind === "heuristic" || providerKind === "offline") {
    provider = createHeuristicProvider();
  } else if (
    providerKind === "openai" ||
    providerKind === "openai-compatible" ||
    providerKind === "llm"
  ) {
    provider = new OpenAiCompatibleProvider({
      baseUrl: typeof args.baseUrl === "string" ? args.baseUrl : undefined,
      model: typeof args.model === "string" ? args.model : undefined,
    });
  } else if (providerKind === "heuristic+openai" || providerKind === "auto") {
    provider = new HeuristicThenModelProvider(
      new OpenAiCompatibleProvider({
        baseUrl: typeof args.baseUrl === "string" ? args.baseUrl : undefined,
        model: typeof args.model === "string" ? args.model : undefined,
      })
    );
  } else {
    return fail("params.invalid", `unknown provider ${JSON.stringify(providerKind)}`);
  }

  let bytes: Uint8Array;
  try {
    bytes = new Uint8Array(await fsp.readFile(absolute));
  } catch (err) {
    return fail(
      "params.invalid",
      `cannot read ${sourcePath}: ${err instanceof Error ? err.message : String(err)}`
    );
  }

  let result;
  try {
    result = await runAssistedImport({
      bytes,
      sourceName: path.basename(absolute),
      reportId: id,
      importerId,
      provider,
      maxRounds,
    });
  } catch (err) {
    return fail(
      "ai.importFailed",
      err instanceof Error ? err.message : String(err)
    );
  }

  const reportDir = path.join(workspace, id);
  const manifestPath = path.join(reportDir, `${id}.rpts`);
  const sealedPath = path.join(reportDir, `${id}.rptz`);
  const targetPath = format === "sealed" ? sealedPath : manifestPath;
  if (!overwrite) {
    const exists = await Promise.all(
      [manifestPath, sealedPath].map(async (candidate) => {
        try {
          await fsp.access(candidate);
          return true;
        } catch {
          return false;
        }
      })
    );
    if (exists.some(Boolean)) {
      return fail(
        "report.exists",
        `reportset "${id}" already exists; pass overwrite:true to replace it`
      );
    }
  }
  await fsp.mkdir(reportDir, { recursive: true });
  const text = result.text || canonicalIrText(result.ir);
  const referenced = referencedAssetPaths(result.ir);
  if (format === "sealed") {
    const files: Record<string, string> = {};
    if (referenced.length > 0) {
      return fail(
        "ai.importFailed",
        `sealed output cannot carry external assets without a source folder: ${referenced.join(", ")}`
      );
    }
    const sealed = packReportset(text, JSON.stringify(files));
    await fsp.writeFile(sealedPath, Buffer.from(sealed));
    // The file form must not coexist with the sealed form.
    await fsp.rm(manifestPath, { force: true });
  } else {
    if (referenced.length > 0) {
      return fail(
        "ai.importFailed",
        `file form cannot reference external assets: ${referenced.join(", ")}`
      );
    }
    await fsp.writeFile(manifestPath, text, "utf8");
    await fsp.rm(sealedPath, { force: true });
  }
  await fsp.writeFile(path.join(reportDir, "loss-ledger.md"), result.ledger, "utf8");
  await fsp.writeFile(
    path.join(reportDir, "import-report.json"),
    `${JSON.stringify(result.ir.losses ?? [], null, 2)}\n`,
    "utf8"
  );
  await fsp.writeFile(
    path.join(reportDir, "ai-import-report.json"),
    `${JSON.stringify(result.report, null, 2)}\n`,
    "utf8"
  );
  return ok({
    id,
    form: format,
    path: normalizePath(targetPath),
    initial: result.report.initial,
    final: result.report.final,
    rounds: result.report.rounds.length,
    resolvedLosses: result.report.resolvedLosses,
    remainingOpenLosses: result.report.remainingOpenLosses,
    reportPath: normalizePath(path.join(reportDir, "ai-import-report.json")),
    ledgerPath: normalizePath(path.join(reportDir, "loss-ledger.md")),
  });
}
