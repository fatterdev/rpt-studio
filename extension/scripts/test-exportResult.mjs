// Export result gate (D017 / WP31): the primary file skips the README and the
// path resolves inside the export folder.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-export-result-"));
const outfile = path.join(tmp, "exportResult.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "exportResult.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile,
  logLevel: "silent",
});
const result = await import(url.pathToFileURL(outfile).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const files = [
  { path: "README.md", content: "readme" },
  { path: "report.hbs", content: "template" },
  { path: "sample-data.json", content: "{}" },
];
check("primary skips the README", result.primaryExportedFile(files)?.path === "report.hbs");
check(
  "primary falls back to the first file",
  result.primaryExportedFile([{ path: "README.md", content: "readme" }])?.path === "README.md"
);
check("an empty export has no primary", result.primaryExportedFile([]) === undefined);
check(
  "the target resolves inside the export folder",
  result.exportedFilePath(path.join("C:", "workspace", "export", "handlebars"), files[1]) ===
    path.join("C:", "workspace", "export", "handlebars", "report.hbs")
);

console.log(failed === 0 ? "\nEXPORT RESULT GREEN" : `\nEXPORT RESULT: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
