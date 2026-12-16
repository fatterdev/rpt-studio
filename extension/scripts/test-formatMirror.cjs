// Designer formatter mirror (PR4): the webview's `applyFormat` executes the
// same closed token grammar as the Rust runtime — weekday tokens, negative
// sections, locale separators and the presentation flags.
const path = require("path");
const os = require("os");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle() {
  const out = path.join(os.tmpdir(), "rpt-format-mirror.cjs");
  esbuild.buildSync({
    stdin: {
      contents: 'export * as render from "./renderIr";',
      resolveDir: path.join(extRoot, "webview", "src", "shared"),
      sourcefile: "test-format-entry.ts",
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

const { render } = bundle();

let failures = 0;
const check = (name, cond) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}`);
  if (!cond) failures++;
};

const fields = [
  {
    path: "amount",
    type: "number",
    format: { kind: "number", pattern: "#,##0.00;(#,##0.00)" },
  },
  { path: "zero", type: "number", format: { kind: "number", pattern: "0.00", suppressIfZero: true } },
  { path: "reverse", type: "number", format: { kind: "number", pattern: "0.00", reverseSign: true } },
  { path: "when", type: "date", format: { kind: "date", pattern: "ddd dd/MM/yyyy" } },
  {
    path: "locale",
    type: "number",
    format: { kind: "number", pattern: "#.##0,00" },
  },
];

check("format mirror: negative section", render.applyFormat(fields, "amount", -1234.5) === "(1,234.50)");
check("format mirror: positive section", render.applyFormat(fields, "amount", 1234.5) === "1,234.50");
check("format mirror: suppressIfZero", render.applyFormat(fields, "zero", 0) === "");
check("format mirror: reverseSign positive", render.applyFormat(fields, "reverse", 12.5) === "-12.50");
check("format mirror: reverseSign negative", render.applyFormat(fields, "reverse", -12.5) === "12.50");
check("format mirror: weekday token", render.applyFormat(fields, "when", "2026-03-07") === "Sat 07/03/2026");
check("format mirror: locale separators", render.applyFormat(fields, "locale", 1234.5) === "1.234,50");

if (failures > 0) {
  console.error(`\n${failures} format-mirror check(s) failed`);
  process.exit(1);
}
console.log("\nformat mirror: all checks passed");
