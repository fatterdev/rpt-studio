// Onboarding and error-copy gate (PR10): every host error has a recovery
// action, the action labels are bilingual, the walkthrough covers the import
// path and no host error bypasses the actionable helper.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-onboarding-"));

const load = (entry, name) => {
  const out = path.join(tmp, `${name}.cjs`);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(out).href);
};

const errorActions = await load("src/errorActions.ts", "errorActions");
const hostCopy = await load("src/hostCopy.ts", "hostCopy");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// ── labels ──────────────────────────────────────────────────────────────────
const labels = errorActions.RECOVERY_LABELS;
const labelKeys = Object.keys(labels);
check("every recovery action has a label", labelKeys.length >= 8, String(labelKeys.length));
for (const key of labelKeys) {
  check(`label ${key}: both languages`, !!labels[key]?.en?.trim() && !!labels[key]?.it?.trim());
  check(`label ${key}: Italian translates`, labels[key].en !== labels[key].it, labels[key].it);
}
check(
  "every mapped action has a label",
  Object.values(errorActions.ERROR_RECOVERY)
    .flat()
    .every((action) => !!labels[action])
);

// ── explicit recovery mappings ──────────────────────────────────────────────
const expected = {
  openFolderFirst: ["openFolder"],
  errorPrefixed: ["runDiagnostics"],
  exportFailed: ["showProblems", "runDiagnostics"],
  importFailed: ["importReport", "runDiagnostics"],
  editorValidationFailed: ["showProblems", "runDiagnostics"],
  fieldNoneDeclared: ["importDataModel", "openDesigner"],
  dataModelNoModel: ["importDataModel"],
  modelImportFailed: ["importDataModel", "runDiagnostics"],
  importDoneWithLosses: ["openLosses"],
  designerOpenToSave: ["openDesigner"],
};
for (const [key, actions] of Object.entries(expected)) {
  check(
    `${key}: mapped to ${actions.join(" + ")}`,
    errorActions.recoveryFor(key).join(",") === actions.join(","),
    errorActions.recoveryFor(key).join(",")
  );
}
check(
  "an unknown key still gets diagnostics",
  errorActions.recoveryFor("a.new.error").join(",") === "runDiagnostics"
);

// ── every host error goes through the actionable helper ─────────────────────
const walk = (dir) => {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...walk(full));
    else if (entry.name.endsWith(".ts")) files.push(full);
  }
  return files;
};
const sources = walk(path.join(extRoot, "src"));
const rawError = [];
const usedKeys = new Set();
for (const file of sources) {
  const text = fs.readFileSync(file, "utf8");
  const relative = path.relative(extRoot, file).replaceAll("\\", "/");
  // The helper module itself owns the one legitimate `showErrorMessage` call;
  // errorActions only mentions it in a comment.
  if (relative === "src/hostErrors.ts" || relative === "src/errorActions.ts") continue;
  if (/showErrorMessage\(\s*tHost\s*\(/.test(text)) {
    rawError.push(relative);
  }
  for (const match of text.matchAll(/showError\(\s*"([^"]+)"/g)) {
    usedKeys.add(match[1]);
  }
}
check(
  "no host error bypasses the actionable helper",
  rawError.length === 0,
  rawError.join(", ")
);
check("the helper is used", usedKeys.size >= 10, String(usedKeys.size));
for (const key of usedKeys) {
  check(`used key ${key}: has a recovery action`, errorActions.recoveryFor(key).length >= 1);
  check(`used key ${key}: exists in host copy`, typeof hostCopy.HOST_COPY[key] === "object", key);
}
check(
  "the locale is set at activation",
  sources.some((file) => {
    const text = fs.readFileSync(file, "utf8");
    return (
      text.includes("setErrorActionsLocale(vscode.env.language)") ||
      // D020 / WP36: the project config's `[ui] locale` overrides the
      // workbench language, so activation passes the resolved host locale.
      text.includes("setErrorActionsLocale(uiLocale())")
    );
  })
);
check(
  "the diagnostics command is registered",
  sources.some((file) =>
    fs.readFileSync(file, "utf8").includes('registerCommand("rpt-studio.diagnostics"')
  )
);

// ── walkthrough import step ─────────────────────────────────────────────────
const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
const walkthrough = (pkg.contributes?.walkthroughs ?? []).find(
  (entry) => entry.id === "rptStudio.gettingStarted"
);
check("walkthrough has six steps", walkthrough?.steps?.length === 6, String(walkthrough?.steps?.length));
const importStep = walkthrough?.steps?.find((step) => step.id === "import");
check("walkthrough has an import step", !!importStep);
check(
  "the import step points at the import media",
  importStep?.media?.markdown === "walkthrough/import.md"
);
check(
  "the import media exists",
  fs.existsSync(path.join(extRoot, "walkthrough", "import.md"))
);
check(
  "the import step declares completion events",
  (importStep?.completionEvents ?? []).length >= 1
);
const importMedia = fs.readFileSync(path.join(extRoot, "walkthrough", "import.md"), "utf8");
check(
  "the import media links every importer",
  [
    "rpt-studio.importCrystal",
    "rpt-studio.importRdl",
    "rpt-studio.importJrxml",
    "rpt-studio.importBirt",
    "rpt-studio.importFrx",
    "rpt-studio.importMrt",
    "rpt-studio.importRepx",
  ].every((command) => importMedia.includes(`command:${command}`))
);

// ── empty states and first-run links ────────────────────────────────────────
const welcome = pkg.contributes?.viewsWelcome ?? [];
const nlsEn = JSON.parse(fs.readFileSync(path.join(extRoot, "package.nls.json"), "utf8"));
const localize = (value) =>
  String(value).replace(/%([^%]+)%/g, (match, key) => nlsEn[key] ?? match);
const welcomeText = welcome.map((entry) => localize(entry.contents)).join("\n");
check("empty states offer a new reportset", welcomeText.includes("rpt-studio.newReportset"));
check("empty states offer an import", welcomeText.includes("rpt-studio.importRdl"));
check("empty states offer a data model", welcomeText.includes("rpt-studio.importDataModel"));

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nonboarding checks passed");
