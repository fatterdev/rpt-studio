// D020 / WP36: the CodeLens model — the config and reportset titles, the
// commands and the target argument. The provider is exercised with a minimal
// vscode shim; the pure item list needs no host.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-lens-"));

const shimPath = path.join(tmp, "vscode-shim.cjs");
fs.writeFileSync(
  shimPath,
  `class Range { constructor(sl, sc, el, ec) { this.start = { line: sl, character: sc }; this.end = { line: el, character: ec }; } }
class CodeLens { constructor(range, command) { this.range = range; this.command = command; } }
const workspace = { getWorkspaceFolder: () => undefined };
module.exports = { Range, CodeLens, workspace };
`
);

const out = path.join(tmp, "lens.cjs");
esbuild.buildSync({
  stdin: {
    contents:
      'export * from "./config/lens"; export { setHostCopyLocale } from "./hostCopy";',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "lens-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: out,
  logLevel: "silent",
  alias: { vscode: shimPath },
});
const lens = require(out);
lens.setHostCopyLocale("en");

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

console.log("config lens:");
const config = lens.configLensItems("config");
check("two config lenses", config.length === 2);
check("new reportset title", config[0].title === "New reportset here", config[0].title);
check("new reportset command", config[0].command === "rpt-studio.newReportset");
check("open bundle title", config[1].title === "Open bundle folder", config[1].title);
check("open bundle command", config[1].command === "rpt-studio.openBundleFolder");
check("config lenses carry no arguments", config.every((item) => item.arguments === undefined));

console.log("reportset lens:");
const target = { id: "orders", form: "file" };
const reportset = lens.configLensItems("reportset", target);
check("four reportset lenses", reportset.length === 4);
check("open designer title", reportset[0].title === "Open Designer");
check("open designer target", reportset[0].arguments?.[0] === target);
check("preview target", reportset[1].arguments?.[0] === target);
check("export target", reportset[2].arguments?.[0] === target);
check("bundle runtime has no target", reportset[3].arguments === undefined);
const active = lens.configLensItems("reportset");
check("without a target the commands use the working set", active.every((item) => item.arguments === undefined));

console.log("provider:");
const provider = new lens.ConfigLensProvider("config");
const lenses = provider.provideCodeLenses({ uri: { fsPath: "/ws/rpt-studio.toml" } });
check("provider returns one CodeLens per item", lenses.length === 2);
check("provider keeps the command", lenses[0].command.command === "rpt-studio.newReportset");
check("provider keeps the title", lenses[0].command.title === "New reportset here");
check("provider anchors at the document start", lenses[0].range.start.line === 0);

console.log("italian:");
lens.setHostCopyLocale("it");
const italian = lens.configLensItems("config");
check("config lens localizes", italian[0].title === "Nuovo reportset qui", italian[0].title);
check("reportset lens localizes", lens.configLensItems("reportset")[0].title === "Apri designer");

fs.rmSync(tmp, { recursive: true, force: true });
if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nconfig lens checks passed");
