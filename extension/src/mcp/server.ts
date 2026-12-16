#!/usr/bin/env node
// rpt-studio MCP stdio server (WP22).
//
// Launch: `node dist/mcp-server.cjs --workspace <dir>` (default: cwd).
// Transport: newline-delimited JSON-RPC 2.0 over stdin/stdout. stdout is
// protocol only; every log goes to stderr.
//
// The server is plain Node: no `vscode` import. Migration, validation,
// writing, the semantic view, grid recompute, pack/unpack and rendering all
// go through the Rust core (`coreWasm.ts`); this file only owns the protocol
// loop and the workspace filesystem.
import { readFileSync } from "node:fs";
import * as path from "node:path";
import { initCoreWasm } from "../coreWasm";
import { initImportWasm } from "../importers/wasm";
import { normalizePath } from "../reportsetPaths";
import { nodeReportsetFs } from "../reportsetNodeFs";
import { redactForLog, redactSecrets } from "../redaction";
import { createHostLogger } from "../hostLog";
import { McpContext } from "./workspace";
import { TOOLS, callTool, findTool } from "./tools";
import { listResourceTemplates, listResources, readResource } from "./resources";
import {
  INTERNAL_ERROR,
  INVALID_PARAMS,
  JsonRpcRequest,
  JsonRpcResponse,
  LATEST_PROTOCOL_VERSION,
  METHOD_NOT_FOUND,
  McpError,
  PARSE_ERROR,
  SUPPORTED_PROTOCOL_VERSIONS,
  isPlainObject,
  takeLines,
} from "./protocol";

const SERVER_NAME = "rpt-studio";
const INVALID_REQUEST = -32600;
// One JSON-RPC line is bounded: a runaway client cannot make the server buffer
// an unbounded message. The largest legitimate tool call carries a model or a
// definition; 64 MiB is far above it.
const MAX_LINE_BYTES = 64 * 1024 * 1024;

function log(message: string): void {
  process.stderr.write(`[rpt-studio-mcp] ${redactForLog(message)}\n`);
}

// PR12: the MCP server is a separate process; its structured log goes to
// stderr (stdout is protocol only) with the same event names as the host.
const mcpLog = createHostLogger({
  level: process.env.RPT_STUDIO_LOG_LEVEL ?? "info",
  sink: (line) => process.stderr.write(`${line}\n`),
});

function serverVersion(): string {
  try {
    const text = readFileSync(
      path.join(__dirname, "..", "package.json"),
      "utf8"
    );
    const parsed = JSON.parse(text) as { version?: string };
    return parsed.version ?? "0.0.1";
  } catch {
    return "0.0.1";
  }
}

function usage(): string {
  return [
    "rpt-studio MCP server (stdio, JSON-RPC 2.0)",
    "",
    "Usage: node dist/mcp-server.cjs [--workspace <dir>]",
    "",
    "  --workspace <dir>  Workspace root the tools operate on (default: cwd)",
    "  --help             Show this message (stderr; stdout is protocol only)",
  ].join("\n");
}

function parseArgs(argv: string[]): { workspace: string; help: boolean } {
  let workspace = process.cwd();
  let help = false;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--workspace" || arg === "-w") {
      const value = argv[index + 1];
      if (!value) {
        throw new Error("--workspace requires a directory");
      }
      workspace = value;
      index += 1;
    } else if (arg.startsWith("--workspace=")) {
      workspace = arg.slice("--workspace=".length);
    } else if (arg === "--help" || arg === "-h") {
      help = true;
    } else {
      throw new Error(`unknown argument ${JSON.stringify(arg)}`);
    }
  }
  return { workspace: normalizePath(path.resolve(workspace)), help };
}

function errorResponse(
  id: string | number | null,
  code: number,
  message: string,
  data?: unknown
): JsonRpcResponse {
  return {
    jsonrpc: "2.0",
    id,
    error: {
      code,
      message: redactSecrets(message),
      ...(data === undefined ? {} : { data }),
    },
  };
}

async function dispatch(
  ctx: McpContext,
  message: JsonRpcRequest,
  version: string
): Promise<JsonRpcResponse | undefined> {
  const { id, method, params } = message;
  const isNotification = id === undefined;
  try {
    if (method === "initialize") {
      const init = isPlainObject(params) ? params : {};
      const requested =
        typeof init.protocolVersion === "string"
          ? init.protocolVersion
          : undefined;
      const protocolVersion =
        requested &&
        (SUPPORTED_PROTOCOL_VERSIONS as readonly string[]).includes(requested)
          ? requested
          : LATEST_PROTOCOL_VERSION;
      return {
        jsonrpc: "2.0",
        id: id ?? null,
        result: {
          protocolVersion,
          capabilities: { tools: {}, resources: {} },
          serverInfo: { name: SERVER_NAME, version },
        },
      };
    }

    if (method === "notifications/initialized" || method === "initialized") {
      return undefined;
    }

    if (method === "ping") {
      return { jsonrpc: "2.0", id: id ?? null, result: {} };
    }

    if (method === "shutdown") {
      return { jsonrpc: "2.0", id: id ?? null, result: {} };
    }

    if (method === "exit") {
      process.exit(0);
    }

    if (method === "tools/list") {
      return { jsonrpc: "2.0", id: id ?? null, result: { tools: TOOLS } };
    }

    if (method === "tools/call") {
      if (!isPlainObject(params)) {
        throw new McpError(INVALID_PARAMS, "tools/call params must be an object");
      }
      const name = params.name;
      if (typeof name !== "string" || name.length === 0) {
        throw new McpError(
          INVALID_PARAMS,
          "tools/call requires a string tool name"
        );
      }
      if (!findTool(name)) {
        throw new McpError(INVALID_PARAMS, `unknown tool ${JSON.stringify(name)}`);
      }
      const args = params.arguments ?? {};
      if (!isPlainObject(args)) {
        throw new McpError(
          INVALID_PARAMS,
          "tools/call arguments must be an object"
        );
      }
      const startedAt = Date.now();
      let result: Awaited<ReturnType<typeof callTool>>;
      try {
        result = await callTool(ctx, name, args);
      } catch (err) {
        mcpLog.warn("mcp.failed", () => ({
          tool: name,
          error: err instanceof Error ? err.message : String(err),
          ms: Date.now() - startedAt,
        }));
        throw err;
      }
      mcpLog.info("mcp.call", () => ({
        tool: name,
        ok: result.isError ? false : true,
        ms: Date.now() - startedAt,
      }));
      return { jsonrpc: "2.0", id: id ?? null, result };
    }

    if (method === "resources/list") {
      return {
        jsonrpc: "2.0",
        id: id ?? null,
        result: { resources: await listResources(ctx) },
      };
    }

    if (method === "resources/templates/list") {
      return {
        jsonrpc: "2.0",
        id: id ?? null,
        result: { resourceTemplates: listResourceTemplates() },
      };
    }

    if (method === "resources/read") {
      if (!isPlainObject(params) || typeof params.uri !== "string") {
        throw new McpError(
          INVALID_PARAMS,
          "resources/read requires a string uri"
        );
      }
      const contents = await readResource(ctx, params.uri);
      return {
        jsonrpc: "2.0",
        id: id ?? null,
        result: { contents: [contents] },
      };
    }

    throw new McpError(METHOD_NOT_FOUND, `method not found: ${method}`);
  } catch (err) {
    if (isNotification) {
      log(
        `notification ${method} failed: ${err instanceof Error ? err.message : String(err)}`
      );
      return undefined;
    }
    if (err instanceof McpError) {
      return errorResponse(id ?? null, err.code, err.message);
    }
    log(
      `${method} failed: ${err instanceof Error ? err.stack ?? err.message : String(err)}`
    );
    return errorResponse(
      id ?? null,
      INTERNAL_ERROR,
      err instanceof Error ? err.message : String(err)
    );
  }
}

function writeLine(line: string): Promise<void> {
  return new Promise((resolve) => {
    if (process.stdout.write(`${line}\n`)) {
      resolve();
    } else {
      process.stdout.once("drain", resolve);
    }
  });
}

async function handleLine(
  ctx: McpContext,
  line: string,
  version: string
): Promise<void> {
  if (Buffer.byteLength(line, "utf8") > MAX_LINE_BYTES) {
    await writeLine(
      JSON.stringify(
        errorResponse(
          null,
          INVALID_REQUEST,
          `the JSON-RPC line exceeds the ${MAX_LINE_BYTES} byte limit`
        )
      )
    );
    return;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(line);
  } catch (err) {
    await writeLine(
      JSON.stringify(
        errorResponse(
          null,
          PARSE_ERROR,
          `parse error: ${err instanceof Error ? err.message : String(err)}`
        )
      )
    );
    return;
  }
  if (!isPlainObject(parsed) || parsed.jsonrpc !== "2.0") {
    await writeLine(
      JSON.stringify(
        errorResponse(null, INVALID_REQUEST, "invalid JSON-RPC 2.0 request")
      )
    );
    return;
  }
  if (typeof parsed.method !== "string") {
    await writeLine(
      JSON.stringify(
        errorResponse(
          (parsed.id as string | number | null | undefined) ?? null,
          INVALID_REQUEST,
          "the request has no string method"
        )
      )
    );
    return;
  }
  const response = await dispatch(
    ctx,
    parsed as unknown as JsonRpcRequest,
    version
  );
  if (response) {
    await writeLine(JSON.stringify(response));
  }
}

function main(): void {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (err) {
    log(err instanceof Error ? err.message : String(err));
    process.stderr.write(`${usage()}\n`);
    process.exit(2);
  }
  if (options.help) {
    process.stderr.write(`${usage()}\n`);
    process.exit(0);
  }

  try {
    // The bundled server lives in dist/; the vendored wasm in ../vendor.
    initCoreWasm(path.join(__dirname, ".."));
    initImportWasm(path.join(__dirname, ".."));
  } catch (err) {
    log(
      `cannot load the v2 wasm facades: ${err instanceof Error ? err.message : String(err)}`
    );
    process.exit(1);
  }

  const version = serverVersion();
  const ctx: McpContext = {
    workspace: options.workspace,
    fs: nodeReportsetFs(),
  };
  log(`${SERVER_NAME} ${version} ready (workspace: ${path.basename(ctx.workspace)})`);
  mcpLog.info("activation", () => ({
    server: SERVER_NAME,
    version,
    workspace: path.basename(ctx.workspace),
  }));

  let buffer = "";
  let queue: Promise<void> = Promise.resolve();
  const enqueue = (line: string): void => {
    queue = queue
      .then(() => handleLine(ctx, line, version))
      .catch((err) => {
        log(
          `unhandled protocol error: ${err instanceof Error ? err.stack ?? err.message : String(err)}`
        );
      });
  };

  process.stdin.setEncoding("utf8");
  process.stdin.on("data", (chunk: string) => {
    buffer += chunk;
    if (Buffer.byteLength(buffer, "utf8") > MAX_LINE_BYTES) {
      // A client that never sends a newline must not grow the buffer without
      // bound: report the framing failure and drop the oversized prefix.
      buffer = "";
      void writeLine(
        JSON.stringify(
          errorResponse(
            null,
            INVALID_REQUEST,
            `the JSON-RPC line exceeds the ${MAX_LINE_BYTES} byte limit`
          )
        )
      );
      return;
    }
    const { lines, rest } = takeLines(buffer);
    buffer = rest;
    for (const line of lines) {
      if (line.trim().length > 0) {
        enqueue(line);
      }
    }
  });
  process.stdin.on("end", () => {
    void queue.finally(() => process.exit(0));
  });
}

main();
