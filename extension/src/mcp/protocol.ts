// JSON-RPC 2.0 framing for the rpt-studio MCP stdio server (WP22).
// Newline-delimited JSON over stdin/stdout: stdout is protocol only, every
// log goes to stderr.

export interface JsonRpcRequest {
  jsonrpc: "2.0";
  id?: string | number | null;
  method: string;
  params?: unknown;
}

export interface JsonRpcErrorObject {
  code: number;
  message: string;
  data?: unknown;
}

export interface JsonRpcResponse {
  jsonrpc: "2.0";
  id: string | number | null;
  result?: unknown;
  error?: JsonRpcErrorObject;
}

/** A protocol failure that maps to a JSON-RPC error response. */
export class McpError extends Error {
  constructor(
    public readonly code: number,
    message: string
  ) {
    super(message);
    this.name = "McpError";
  }
}

export function invalidParams(message: string): McpError {
  return new McpError(-32602, message);
}

export function internalError(message: string): McpError {
  return new McpError(-32603, message);
}

export const PARSE_ERROR = -32700;
export const METHOD_NOT_FOUND = -32601;
export const INVALID_PARAMS = -32602;
export const INTERNAL_ERROR = -32603;

/** The protocol versions this server accepts (`initialize` echoes a known
 * client version, otherwise answers the latest supported one). */
export const SUPPORTED_PROTOCOL_VERSIONS = [
  "2024-11-05",
  "2025-03-26",
  "2025-06-18",
] as const;

export const LATEST_PROTOCOL_VERSION = "2025-06-18";

/** Splits a stream buffer into complete newline-delimited lines. */
export function takeLines(buffer: string): { lines: string[]; rest: string } {
  const lines = buffer.split("\n");
  const rest = lines.pop() ?? "";
  return { lines: lines.map((line) => line.replace(/\r$/, "")), rest };
}

export function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
