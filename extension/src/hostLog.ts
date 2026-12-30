// Structured host log (PR12).
//
// One logger for the extension host and the MCP stdio server: levels, a closed
// set of stable event names and redaction through the shared PR8 helper. Pure
// and `vscode`-free so `scripts/test-hostLog.mjs` can pin the format, the lazy
// formatting and the redaction without an editor host.
//
// Hot path: `logEvent` checks the active logger and the level before it calls a
// field factory, so a disabled level does no string building, no redaction and
// no allocation beyond the call itself. Callers pass `() => ({ ... })` when a
// field set is expensive; a plain object is also accepted for the cold paths.
//
// Hard rules:
// - No report bytes, no sample data, no secrets, no full paths beyond the
//   active reportset. Field values pass through `redactForLog`.
// - The event names are a closed union; a new event is a code change here and
//   a row in `docs/OBSERVABILITY.md`.
// - The in-memory ring buffer is what the diagnostics bundle writes as
//   `host.log`; the output channel is the live view.

import { redactForLog } from "./redaction";

export const LOG_LEVELS = ["off", "error", "warn", "info", "debug"] as const;
export type LogLevel = (typeof LOG_LEVELS)[number];
export type EmitLevel = Exclude<LogLevel, "off">;

/** Stable event names (docs/OBSERVABILITY.md §1). */
export const LOG_EVENTS = [
  "activation",
  "import.started",
  "import.finished",
  "import.failed",
  "ai.round",
  "ai.import.finished",
  "ai.import.failed",
  "save",
  "save.failed",
  "export",
  "export.failed",
  "runtime.render",
  "runtime.render.failed",
  "mcp.call",
  "mcp.failed",
  "diagnostics.bundle",
  "diagnostics.failed",
  "crash.local",
] as const;
export type LogEvent = (typeof LOG_EVENTS)[number];

export type LogValue = string | number | boolean | null | undefined;
export type LogFields = Record<string, LogValue>;
/** A field set, or a factory invoked only when the level is enabled. */
export type LogFieldsArg = LogFields | (() => LogFields);

const RANK: Record<LogLevel, number> = {
  off: 0,
  error: 1,
  warn: 2,
  info: 3,
  debug: 4,
};

const DEFAULT_MAX_LINES = 400;
const DEFAULT_MAX_LENGTH = 2000;

export interface HostLoggerOptions {
  /** Receives each formatted line (the output channel, or stderr for MCP). */
  sink?: (line: string) => void;
  /** Initial level; an unknown value falls back to `info`. */
  level?: LogLevel | string;
  /** Injectable clock for deterministic tests. */
  now?: () => Date;
  /** Ring-buffer capacity for `snapshot()`. */
  maxLines?: number;
  /** Maximum length of one line, including the fields. */
  maxLength?: number;
}

export interface HostLogger {
  readonly level: LogLevel;
  setLevel(level: LogLevel | string): void;
  isEnabled(level: EmitLevel): boolean;
  emit(level: EmitLevel, event: LogEvent, fields?: LogFieldsArg): void;
  error(event: LogEvent, fields?: LogFieldsArg): void;
  warn(event: LogEvent, fields?: LogFieldsArg): void;
  info(event: LogEvent, fields?: LogFieldsArg): void;
  debug(event: LogEvent, fields?: LogFieldsArg): void;
  /** A copy of the bounded ring buffer, oldest first. */
  snapshot(): string[];
  clear(): void;
}

/** Normalizes a setting value; anything outside the closed list is `info`. */
export function normalizeLogLevel(value: string | undefined | null): LogLevel {
  return (LOG_LEVELS as readonly string[]).includes(value ?? "")
    ? (value as LogLevel)
    : "info";
}

/** The `rpt-studio.logLevel` setting value as a level. */
export function logLevelFromSetting(value: unknown): LogLevel {
  return normalizeLogLevel(typeof value === "string" ? value : undefined);
}

function fieldText(value: LogValue, maxLength: number): string | undefined {
  if (value === undefined) {
    return undefined;
  }
  if (value === null) {
    return "null";
  }
  if (typeof value === "string") {
    // Redact first, then JSON-quote: a value with a space or a quote stays one
    // field and a credential never reaches the line.
    return JSON.stringify(redactForLog(value, maxLength));
  }
  return String(value);
}

/**
 * One line: `<ISO-8601> <level> <event> key=value ...`, field keys sorted so
 * the same event with the same fields formats identically on every run.
 */
export function formatLogLine(
  at: Date,
  level: EmitLevel,
  event: LogEvent,
  fields: LogFields | undefined,
  maxLength = DEFAULT_MAX_LENGTH
): string {
  const parts = [at.toISOString(), level, event];
  if (fields) {
    for (const key of Object.keys(fields).sort()) {
      const text = fieldText(fields[key], maxLength);
      if (text !== undefined) {
        parts.push(`${key}=${text}`);
      }
    }
  }
  const line = parts.join(" ");
  return line.length > maxLength ? `${line.slice(0, maxLength)}…` : line;
}

class StructuredLogger implements HostLogger {
  private current: LogLevel;
  private readonly sink: ((line: string) => void) | undefined;
  private readonly now: () => Date;
  private readonly maxLines: number;
  private readonly maxLength: number;
  private readonly lines: string[] = [];

  public constructor(options: HostLoggerOptions) {
    this.current = normalizeLogLevel(options.level);
    this.sink = options.sink;
    this.now = options.now ?? (() => new Date());
    this.maxLines = Math.max(1, options.maxLines ?? DEFAULT_MAX_LINES);
    this.maxLength = Math.max(64, options.maxLength ?? DEFAULT_MAX_LENGTH);
  }

  public get level(): LogLevel {
    return this.current;
  }

  public setLevel(level: LogLevel | string): void {
    this.current = normalizeLogLevel(level);
  }

  public isEnabled(level: EmitLevel): boolean {
    return RANK[this.current] >= RANK[level];
  }

  public emit(level: EmitLevel, event: LogEvent, fields?: LogFieldsArg): void {
    if (!this.isEnabled(level)) {
      return;
    }
    const resolved = typeof fields === "function" ? fields() : fields;
    const line = formatLogLine(this.now(), level, event, resolved, this.maxLength);
    this.lines.push(line);
    if (this.lines.length > this.maxLines) {
      this.lines.splice(0, this.lines.length - this.maxLines);
    }
    try {
      this.sink?.(line);
    } catch {
      // A log sink must never break the operation it observes (a disposed
      // output channel, a closed stderr pipe).
    }
  }

  public error(event: LogEvent, fields?: LogFieldsArg): void {
    this.emit("error", event, fields);
  }

  public warn(event: LogEvent, fields?: LogFieldsArg): void {
    this.emit("warn", event, fields);
  }

  public info(event: LogEvent, fields?: LogFieldsArg): void {
    this.emit("info", event, fields);
  }

  public debug(event: LogEvent, fields?: LogFieldsArg): void {
    this.emit("debug", event, fields);
  }

  public snapshot(): string[] {
    return [...this.lines];
  }

  public clear(): void {
    this.lines.length = 0;
  }
}

export function createHostLogger(options: HostLoggerOptions = {}): HostLogger {
  return new StructuredLogger(options);
}

// ── the process-wide logger ──────────────────────────────────────────────────
//
// The host sets it once at activation; the MCP server creates its own instance
// (a separate process) with stderr as the sink. `logEvent` is the hot-path
// helper: no active logger or a disabled level returns before any field factory
// runs.

let active: HostLogger | undefined;

export function setActiveLogger(logger: HostLogger | undefined): void {
  active = logger;
}

export function activeLogger(): HostLogger | undefined {
  return active;
}

/** Emits through the active logger; a no-op when none is installed. */
export function logEvent(
  level: EmitLevel,
  event: LogEvent,
  fields?: LogFieldsArg
): void {
  const logger = active;
  if (!logger || !logger.isEnabled(level)) {
    return;
  }
  logger.emit(level, event, fields);
}
