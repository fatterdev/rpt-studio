// Structured host log gate (PR12).
//
// Pins the level filter, the lazy field factory (a disabled level must not
// format or redact), the closed event list, the stable line format, the shared
// redaction and the bounded ring buffer. Pure module, no editor host.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-host-log-"));
const bundle = path.join(tmp, "hostLog.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "hostLog.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const hostLog = await import(url.pathToFileURL(bundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const REQUIRED_EVENTS = [
  "import.started",
  "import.finished",
  "import.failed",
  "save",
  "export",
  "runtime.render",
  "mcp.call",
  "diagnostics.bundle",
  "crash.local",
];
for (const event of REQUIRED_EVENTS) {
  check(`event list contains ${event}`, hostLog.LOG_EVENTS.includes(event));
}
check(
  "the event list is closed and unique",
  new Set(hostLog.LOG_EVENTS).size === hostLog.LOG_EVENTS.length
);
check(
  "the levels are closed",
  hostLog.LOG_LEVELS.join(",") === "off,error,warn,info,debug"
);

// ── the level filter and the lazy factory ─────────────────────────────────
const lines = [];
const logger = hostLog.createHostLogger({
  level: "info",
  sink: (line) => lines.push(line),
  now: () => new Date("2026-11-20T12:00:00.000Z"),
});
check("info is enabled at info", logger.isEnabled("info"));
check("debug is disabled at info", !logger.isEnabled("debug"));
check("error is enabled at info", logger.isEnabled("error"));

let factoryCalls = 0;
logger.debug("activation", () => {
  factoryCalls += 1;
  return { expensive: "should not be built" };
});
check("a disabled level does not call the field factory", factoryCalls === 0);
check("a disabled level writes no line", lines.length === 0);

logger.info("import.started", () => {
  factoryCalls += 1;
  return { importer: "crystal", source: "orders.rpt" };
});
check("an enabled level calls the factory once", factoryCalls === 1);
check("an enabled level writes one line", lines.length === 1);
check(
  "the line is stable",
  lines[0] ===
    '2026-11-20T12:00:00.000Z info import.started importer="crystal" source="orders.rpt"',
  lines[0]
);
check("the event name is a separate token", lines[0].includes(" info import.started "));

// A plain object is accepted too, and field keys are sorted.
logger.info("export", { files: 2, exporter: "razor" });
check(
  "field keys are sorted",
  lines[1].endsWith('exporter="razor" files=2'),
  lines[1]
);

// ── redaction ──────────────────────────────────────────────────────────────
logger.warn("import.failed", {
  error: "Password=hunter2; connection Server=db.internal;",
  source: "orders.rpt",
});
const redacted = lines[2];
check("the secret is gone", !redacted.includes("hunter2"), redacted);
check("the connection value is gone", !redacted.includes("db.internal"), redacted);
check("the redaction marker is present", redacted.includes("[REDACTED]"), redacted);
const multi = hostLog.createHostLogger({
  level: "debug",
  now: () => new Date(0),
});
multi.info("save", { note: "line one\nline two" });
check("a multi-line field is flattened", !multi.snapshot()[0].includes("\n"), multi.snapshot()[0]);

// ── the ring buffer and setLevel ──────────────────────────────────────────
const ring = hostLog.createHostLogger({
  level: "debug",
  maxLines: 3,
  now: () => new Date(0),
});
for (let index = 0; index < 5; index += 1) {
  ring.info("activation", { index });
}
check("the ring keeps the newest lines", ring.snapshot().length === 3);
check("the ring keeps the newest content", ring.snapshot()[2].includes("index=4"));
const copy = ring.snapshot();
copy.push("mutation");
check("snapshot returns a copy", ring.snapshot().length === 3);

ring.setLevel("error");
ring.info("activation", { after: "info" });
check("setLevel filters later lines", ring.snapshot().length === 3);
ring.error("crash.local", { kind: "uncaughtException" });
check(
  "error passes at the error level",
  ring.snapshot()[ring.snapshot().length - 1].includes("crash.local")
);

check("an unknown level falls back to info", hostLog.normalizeLogLevel("verbose") === "info");
check("a setting value normalizes", hostLog.logLevelFromSetting("debug") === "debug");
check("a non-string setting falls back", hostLog.logLevelFromSetting(3) === "info");

// ── the process-wide helper ───────────────────────────────────────────────
const activeLines = [];
const active = hostLog.createHostLogger({
  level: "info",
  sink: (line) => activeLines.push(line),
  now: () => new Date(0),
});
hostLog.setActiveLogger(active);
hostLog.logEvent("info", "mcp.call", () => ({ tool: "render_preview" }));
check("logEvent reaches the active logger", activeLines.length === 1);
check("logEvent carries the event", activeLines[0].includes("mcp.call"));
let unusedFactory = 0;
hostLog.logEvent("debug", "mcp.call", () => {
  unusedFactory += 1;
  return {};
});
check("logEvent is lazy when disabled", unusedFactory === 0);
hostLog.setActiveLogger(undefined);
hostLog.logEvent("info", "mcp.call", { tool: "noop" });
check("logEvent is a no-op without an active logger", activeLines.length === 1);

// A sink that throws (a disposed output channel, a closed stderr pipe) must not
// break the operation.
const throwing = hostLog.createHostLogger({
  level: "info",
  sink: () => {
    throw new Error("closed");
  },
  now: () => new Date(0),
});
let sinkThrew = false;
try {
  throwing.info("activation", { ok: true });
} catch {
  sinkThrew = true;
}
check("a throwing sink is contained", !sinkThrew);
check("the line is still in the ring", throwing.snapshot().length === 1);

// ── source rules ──────────────────────────────────────────────────────────
const source = fs.readFileSync(path.join(extRoot, "src", "hostLog.ts"), "utf8");
check("hostLog.ts has no vscode import", !/from ["']vscode["']/.test(source));
check(
  "hostLog.ts imports the shared redaction",
  /from ["'][^"']*redaction["']/.test(source)
);
check(
  "hostLog.ts has no network call",
  !/\bfetch\s*\(|node:https?|node:net|XMLHttpRequest|WebSocket/.test(source)
);
check(
  "hostLog.ts has no local redaction regex",
  !/const\s+SECRET_PATTERN\b/.test(source) && !/const\s+REDACTIONS\b/.test(source)
);

fs.rmSync(tmp, { recursive: true, force: true });
if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nhost log checks passed");
