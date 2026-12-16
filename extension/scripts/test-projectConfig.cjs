// D020 / WP34: the project configuration core — TOML parsing, typed sections,
// line/column issues, the nearest-wins walk-up, the workspace stop and the
// reportset precedence helpers. Pure: no vscode, no real filesystem.
const path = require("path");
const os = require("os");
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

const config = bundle("config/parse.ts", "rpt-d020-config.js");

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};
const has = (issues, code) => issues.some((entry) => entry.code === code);

// ── template ────────────────────────────────────────────────────────────────
console.log("template:");
const template = config.configTemplate();
const parsedTemplate = config.parseConfig(template, "rpt-studio.toml");
check("the template parses with no issues", parsedTemplate.issues.length === 0, JSON.stringify(parsedTemplate.issues));
check("the template version is 1", parsedTemplate.config?.version === 1);
check("the template page size is A4", parsedTemplate.config?.defaults.pageSize === "A4");
check("the template orientation is portrait", parsedTemplate.config?.defaults.orientation === "portrait");
check("the template margin is 10 mm", parsedTemplate.config?.defaults.margin?.top === "10");
check("the template unit is mm", parsedTemplate.config?.defaults.unit === "mm");
check("the template grid is 5", parsedTemplate.config?.defaults.grid === 5);
check("the template exporter is razor", parsedTemplate.config?.export.defaultExporter === "razor");
check("the template bundle is local", parsedTemplate.config?.bundle.pagedjs === "local");
check("the template locale is en", parsedTemplate.config?.ui.locale === "en");
check("the template sample is sample-data.json", parsedTemplate.config?.data.sampleData === "sample-data.json");

// ── version gate ────────────────────────────────────────────────────────────
console.log("version:");
const missing = config.parseConfig('defaults = { page_size = "A4" }\n');
check("a missing version is a warning", has(missing.issues, "config.version") && missing.issues[0].severity === "warning");
check("a missing version assumes 1", missing.config?.version === 1);
const future = config.parseConfig('version = 2\n[defaults]\npage_size = "A4"\n');
check("a different version is an error", has(future.issues, "config.version") && future.issues[0].severity === "error");
check("the error names the supported version", future.issues[0].message.includes("supports 1"));
const stringVersion = config.parseConfig('version = "1"\n');
check("a non-integer version is an error", has(stringVersion.issues, "config.version"));

// ── typed values ────────────────────────────────────────────────────────────
console.log("values:");
const badPage = config.parseConfig('version = 1\n[defaults]\npage_size = "B5"\n');
check("an unknown page size is an error", has(badPage.issues, "config.value"));
check("the page-size error carries the line", badPage.issues[0].line === 3, JSON.stringify(badPage.issues[0]));
check("the page-size error carries the column", badPage.issues[0].column === 1);
check("the invalid value is dropped", badPage.config?.defaults.pageSize === undefined);
const badGrid = config.parseConfig('version = 1\n[defaults]\ngrid = 0\n');
check("a grid below 1 is an error", has(badGrid.issues, "config.value"));
const badMargin = config.parseConfig('version = 1\n[defaults]\nmargin = { top = "-5" }\n');
check("a negative margin is an error", has(badMargin.issues, "config.value"));
check("the inline margin error points at the key", badMargin.issues[0].column > 1, JSON.stringify(badMargin.issues[0]));
const badExporter = config.parseConfig('version = 1\n[export]\ndefault_exporter = "pdf"\n');
check("an unknown exporter is an error", has(badExporter.issues, "config.value"));
const badBoolean = config.parseConfig('version = 1\n[bundle]\nsample = "yes"\n');
check("a non-boolean sample is an error", has(badBoolean.issues, "config.value"));
const badSkip = config.parseConfig('version = 1\n[build]\nskip = "node_modules"\n');
check("a non-array skip is an error", has(badSkip.issues, "config.value"));

// ── unknown keys (forward compatibility) ────────────────────────────────────
console.log("unknown keys:");
const unknown = config.parseConfig('version = 1\nfuture = true\n[defaults]\npage_size = "A4"\nbleed = "3"\n');
check("an unknown top-level key warns", unknown.issues.some((entry) => entry.code === "config.unknownKey" && entry.message.includes('"future"')));
check("an unknown section key warns", unknown.issues.some((entry) => entry.code === "config.unknownKey" && entry.message.includes("defaults.bleed")));
check("unknown keys never fail the config", unknown.config?.defaults.pageSize === "A4");
check("unknown keys are recorded", unknown.config?.unknown.includes("future") && unknown.config?.unknown.includes("defaults.bleed"));
check("unknown-key issues are warnings", unknown.issues.filter((entry) => entry.code === "config.unknownKey").every((entry) => entry.severity === "warning"));

// ── syntax errors ───────────────────────────────────────────────────────────
console.log("syntax:");
const syntax = config.parseConfig('version = 1\n[defaults]\npage_size = @\n');
check("a syntax error is config.parse", has(syntax.issues, "config.parse"));
check("the syntax error carries a line", syntax.issues[0].line === 3, JSON.stringify(syntax.issues[0]));
check("the syntax error carries a column", syntax.issues[0].column > 1);
check("a syntax error yields no config", syntax.config === undefined);

// ── walk-up ─────────────────────────────────────────────────────────────────
console.log("walk-up:");
const root = path.resolve(os.tmpdir(), "rpt-config-ws");
const reports = path.join(root, "reports");
const deep = path.join(reports, "orders", "sub");
const existing = new Set([
  path.join(root, "rpt-studio.toml"),
  path.join(reports, "rpt-studio.toml"),
]);
const exists = (candidate) => existing.has(candidate);
check(
  "the nearest config wins",
  config.findConfigFile(deep, root, exists) === path.join(reports, "rpt-studio.toml")
);
check(
  "the walk stops at the workspace root",
  config.findConfigFile(deep, reports, exists) === path.join(reports, "rpt-studio.toml")
);
const above = new Set([path.resolve(root, "..", "rpt-studio.toml")]);
check(
  "a config above the stop is never found",
  config.findConfigFile(reports, root, (candidate) => above.has(candidate)) === undefined
);
check("no config returns undefined", config.findConfigFile(reports, root, () => false) === undefined);

// ── effective config (nearest wins, no merge) ───────────────────────────────
console.log("effective config:");
const io = {
  exists: (candidate) => existing.has(candidate),
  read: (candidate) => {
    if (candidate === path.join(root, "rpt-studio.toml")) {
      return 'version = 1\n[ui]\nlocale = "it"\n[export]\nout_dir = "root-export"\n';
    }
    if (candidate === path.join(reports, "rpt-studio.toml")) {
      return 'version = 1\n[defaults]\npage_size = "Letter"\n';
    }
    return undefined;
  },
};
const effective = config.resolveEffectiveConfig(deep, root, io);
check("the effective file is the nearest", effective.file === path.join(reports, "rpt-studio.toml"));
check("the nearest page size applies", effective.config?.defaults.pageSize === "Letter");
check("there is no merge with the root config", effective.config?.ui.locale === undefined);
check("there is no merge of the root export", effective.config?.export.outDir === undefined);
const none = config.resolveEffectiveConfig(deep, root, { exists: () => false, read: () => undefined });
check("no file means no config and no issues", none.config === undefined && none.issues.length === 0);
const unreadable = config.resolveEffectiveConfig(
  deep,
  root,
  { exists: (candidate) => candidate === path.join(reports, "rpt-studio.toml"), read: () => undefined }
);
check("an unreadable nearest file is loud", has(unreadable.issues, "config.parse"));

// ── page helpers ────────────────────────────────────────────────────────────
console.log("page helpers:");
check("A4 stays A4", config.irPageSize("A4") === "A4");
check("A5 stays A5", config.irPageSize("A5") === "A5");
check("Letter stays Letter", config.irPageSize("Letter") === "Letter");
const a3 = config.irPageSize("A3");
check("A3 becomes a custom IR size", a3 && a3.width === 297 && a3.height === 420);
const ledger = config.irPageSize("Ledger", "portrait");
check("Ledger is landscape by definition", ledger && ledger.width === 431.8 && ledger.height === 279.4);
const landscape = config.irPageSize("A4", "landscape");
check("landscape swaps the custom size", landscape && landscape.width === 297 && landscape.height === 210);
check(
  "margins default to 20 mm",
  JSON.stringify(config.configMargins(undefined)) ===
    JSON.stringify({ top: 20, right: 20, bottom: 20, left: 20 })
);
check(
  "configured margins apply",
  config.configMargins(parsedTemplate.config).top === 10
);
check(
  "invalid margins fall back per side",
  config.configMargins({ defaults: { margin: { top: "x" } } }).top === 20
);

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nproject config checks passed");
