// D020 / WP39: the preview render log — the merge/summary/copy model, the
// "Go to block" command and the closed preview message grammar.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const log = bundle("previewLog.ts", "rpt-d020-previewlog.js");
const messages = bundle("webviewMessages.ts", "rpt-d020-previewmessages.js");

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const host = [
  { stage: "load", level: "info", ms: 2, message: "Orders (120 bytes)" },
  { stage: "validate", level: "warning", ms: 1, message: "0 error(s), 1 warning(s)" },
  { stage: "resolve", level: "info", ms: 1, message: "sample data resolved" },
];
const local = [
  { stage: "render", level: "info", ms: 12, message: "1 diagnostic(s)" },
  { stage: "paginate", level: "info", ms: 40, message: "2 page(s)" },
  {
    stage: "render",
    level: "warning",
    code: "value.missing",
    nodeId: "docTitle",
    message: "field has no value",
  },
];

console.log("merge:");
const merged = log.mergePreviewLog(host, local);
check("host stages come first", merged.slice(0, 3).map((entry) => entry.stage).join(",") === "load,validate,resolve");
check("local stages follow", merged.slice(3).map((entry) => entry.stage).join(",") === "render,paginate,render");
check("the warning is preserved", merged.some((entry) => entry.code === "value.missing" && entry.nodeId === "docTitle"));

console.log("summary:");
const summary = log.summarizePreviewLog(merged);
check("two warnings (validate + diagnostic)", summary.warnings === 2, String(summary.warnings));
check("no error", summary.errors === 0, String(summary.errors));
check("measured milliseconds add up", summary.ms === 56, String(summary.ms));

console.log("copy:");
const copy = log.previewLogCopy(merged);
check("the copy has one line per entry", copy.split("\n").length === merged.length);
check("the copy names the stage and level", copy.includes("[paginate] info 40ms"));
check("the copy names the diagnostic", copy.includes("value.missing docTitle"));
check("the copy is redactable text", copy.includes("[render] warning"));

console.log("go to block:");
const goTo = log.previewLogGoToBlock(merged[5]);
check("the command is selectBlock", goTo?.command === "rpt-studio.selectBlock");
check("the argument is the node id", goTo?.arguments?.[0] === "docTitle");
check("a timer entry has no navigation", log.previewLogGoToBlock(merged[0]) === undefined);

console.log("messages:");
const parsedLog = messages.parsePreviewMessage({ type: "log", entries: local });
check("a log message parses", parsedLog.ok === true, JSON.stringify(parsedLog));
check("the entries survive", parsedLog.ok && parsedLog.value.entries.length === 3);
const parsedGo = messages.parsePreviewMessage({ type: "goToBlock", id: "docTitle" });
check("goToBlock parses", parsedGo.ok && parsedGo.value.type === "goToBlock" && parsedGo.value.id === "docTitle");
check("copyDiagnostics parses", messages.parsePreviewMessage({ type: "copyDiagnostics" }).ok === true);
check("openOutput parses", messages.parsePreviewMessage({ type: "openOutput" }).ok === true);
check(
  "an unknown log level is refused",
  messages.parsePreviewMessage({ type: "log", entries: [{ stage: "render", level: "fatal", message: "x" }] }).ok === false
);
check(
  "an unknown entry key is refused",
  messages.parsePreviewMessage({ type: "log", entries: [{ stage: "render", level: "info", message: "x", extra: 1 }] }).ok === false
);
check(
  "a log above the cap is refused",
  messages.parsePreviewMessage({
    type: "log",
    entries: Array.from({ length: 201 }, () => ({ stage: "render", level: "info", message: "x" })),
  }).ok === false
);
check(
  "a negative timing is refused",
  messages.parsePreviewMessage({ type: "log", entries: [{ stage: "render", level: "info", ms: -1, message: "x" }] }).ok === false
);

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\npreview log checks passed");
