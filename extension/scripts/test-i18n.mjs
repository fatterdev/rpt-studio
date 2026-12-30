// i18n gate (D017 / WP31, U5): every webview catalog has both languages, the
// locale resolver and interpolation behave, the Italian bundle actually
// translates the chrome, and the shared craft tokens are wired into every app.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-i18n-"));

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

async function load(entry, name) {
  const outfile = path.join(tmp, `${name}.cjs`);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(outfile).href);
}

const i18n = await load("src/i18n.ts", "i18n");
check("it resolves to Italian", i18n.resolveLocale("it") === "it");
check("it-IT resolves to Italian", i18n.resolveLocale("it-IT") === "it");
check("it_CH resolves to Italian", i18n.resolveLocale("it_CH") === "it");
check("en-US resolves to English", i18n.resolveLocale("en-US") === "en");
check("an unknown locale falls back to English", i18n.resolveLocale("de-DE") === "en");
check("an empty locale falls back to English", i18n.resolveLocale(undefined) === "en");
check(
  "interpolation fills named placeholders",
  i18n.interpolate("Page {page} of {pages}", { page: 2, pages: 9 }) === "Page 2 of 9"
);
check(
  "an unknown placeholder stays visible",
  i18n.interpolate("Hello {name}", {}) === "Hello {name}"
);

const designer = await load("webview/src/designer/strings.ts", "designer");
const preview = await load("webview/src/preview/strings.ts", "preview");
const props = await load("webview/src/props/strings.ts", "props");
const losses = await load("webview/src/losses/strings.ts", "losses");

for (const [name, mod] of [
  ["designer", designer],
  ["preview", preview],
  ["props", props],
  ["losses", losses],
]) {
  const catalog = mod[`${name.toUpperCase()}_STRINGS`] ?? mod.DESIGNER_STRINGS;
  check(`${name}: catalog exists`, !!catalog);
  if (catalog) {
    const gaps = i18n.catalogGaps(catalog);
    check(`${name}: both languages present`, gaps.length === 0, gaps.join(", "));
    const keys = Object.keys(catalog);
    const untranslated = keys.filter(
      (key) => catalog[key].en !== catalog[key].it
    );
    check(
      `${name}: the Italian bundle translates chrome`,
      untranslated.length >= Math.floor(keys.length * 0.8),
      `${untranslated.length}/${keys.length}`
    );
  }
}

designer.setDesignerLocale("it-IT");
check("designer: Italian zoom label", designer.t("zoomOut") === "Riduci zoom");
check("designer: Italian selection announcement", designer.t("selectionAnnouncement", {
  kind: "Campo",
  label: "cliente.nome",
  page: 1,
  pages: 2,
}).includes("pagina 1 di 2"));
check("designer: kind names localize", designer.kindName("repeat") === "Ripetizione");
designer.setDesignerLocale("en-US");
check("designer: English fallback", designer.t("zoomOut") === "Zoom out");

preview.setPreviewLocale("it");
check("preview: Italian page counter", preview.t("pageOf", { page: 1, pages: 3 }) === "Pagina 1 di 3");
check("preview: Italian toolbar", preview.t("savePdf") === "Salva PDF");

props.setPropsLocale("it");
check("props: Italian empty state", props.t("empty").startsWith("Seleziona un blocco"));
losses.setLossesLocale("it");
check("losses: Italian status filter", losses.t("statusOpen") === "Da controllare");

const copy = await load("src/userCopy.ts", "userCopy");
copy.setUserCopyLocale("it-IT");check("user copy: Italian form name", copy.formName("container").includes("cartella"));
const copyRoot = path.join(process.cwd(), "workspace");
const copyFile = path.join(copyRoot, "orders", "orders.rptz");
check(
  "user copy: Italian package copy uses the relative path",
  copy.packageDoneText(copyFile, 12, copyRoot).includes("orders/orders.rptz")
);
check(
  "user copy: Italian export actions",
  copy.actionOpenFile() === "Apri file" && copy.actionOpenFolder() === "Apri cartella"
);
copy.setUserCopyLocale("en-US");
check("user copy: English fallback", copy.actionOpenFile() === "Open file");

// ── host, sidebar and recovery catalogs (PR10 completeness) ─────────────────
const hostCopy = await load("src/hostCopy.ts", "hostCopy");
const sidebarCopy = await load("src/sidebar/sidebarCopy.ts", "sidebarCopy");
const errorActions = await load("src/errorActions.ts", "errorActions");
for (const [name, catalog] of [
  ["host", hostCopy.HOST_COPY],
  ["sidebar", sidebarCopy.SIDEBAR_COPY],
  ["recovery", errorActions.RECOVERY_LABELS],
]) {
  check(`${name}: catalog exists`, !!catalog);
  if (catalog) {
    const gaps = i18n.catalogGaps(catalog);
    check(`${name}: zero missing en/it keys`, gaps.length === 0, gaps.slice(0, 8).join(", "));
  }
}
check(
  "recovery labels: every action has a label",
  Object.values(errorActions.ERROR_RECOVERY)
    .flat()
    .every((action) => typeof errorActions.RECOVERY_LABELS[action]?.en === "string")
);
check(
  "diagnostics copy: both languages",
  typeof hostCopy.HOST_COPY.diagnosticsCopied?.en === "string" &&
    typeof hostCopy.HOST_COPY.diagnosticsCopied?.it === "string"
);
check(
  "layout preset copy: both languages",
  ["layoutAuthorLabel", "layoutImportLabel", "layoutDataLabel", "layoutAllLabel"].every(
    (key) =>
      typeof hostCopy.HOST_COPY[key]?.en === "string" &&
      typeof hostCopy.HOST_COPY[key]?.it === "string" &&
      hostCopy.HOST_COPY[key].en !== hostCopy.HOST_COPY[key].it
  )
);
check(
  "mapping copy: both languages",
  [
    "mapToDataModelSummaryComplete",
    "mapToDataModelSummaryPartial",
    "mapToDataModelSummaryBlocked",
    "mapToDataModelDone",
    "mapToDataModelFailed",
  ].every(
    (key) =>
      typeof hostCopy.HOST_COPY[key]?.en === "string" &&
      typeof hostCopy.HOST_COPY[key]?.it === "string" &&
      hostCopy.HOST_COPY[key].en !== hostCopy.HOST_COPY[key].it
  )
);
check(
  "bindings scope copy: both languages",
  typeof sidebarCopy.SIDEBAR_COPY.refsScope?.en === "string" &&
    typeof sidebarCopy.SIDEBAR_COPY.refsScope?.it === "string" &&
    sidebarCopy.SIDEBAR_COPY.refsScope.en !== sidebarCopy.SIDEBAR_COPY.refsScope.it
);
check(
  "formulas sidebar copy: both languages",
  [
    "formulasScope",
    "emptyFormulas",
    "noFormulas",
    "formulasBadge",
    "groupNamedFormulas",
    "groupExpressionBindings",
    "groupUnresolvedFormulas",
    "formulaTooltip",
    "formulaExprTooltip",
    "unresolvedFormulaTooltip",
  ].every(
    (key) =>
      typeof sidebarCopy.SIDEBAR_COPY[key]?.en === "string" &&
      typeof sidebarCopy.SIDEBAR_COPY[key]?.it === "string" &&
      sidebarCopy.SIDEBAR_COPY[key].en !== sidebarCopy.SIDEBAR_COPY[key].it
  )
);
check(
  "formulas host copy: both languages",
  [
    "formulaNoDesigner",
    "formulaNoExpressions",
    "formulaPickPlaceholder",
    "formulaEditPrompt",
    "formulaEmptyError",
    "formulaLangError",
    "formulaCompileError",
    "formulaInvalidSource",
    "formulaUnresolvedWarning",
    "formulaNoBinding",
    "formulaNodeNotFound",
    "formulaLangUnsupported",
    "undoEditFormula",
  ].every(
    (key) =>
      typeof hostCopy.HOST_COPY[key]?.en === "string" &&
      typeof hostCopy.HOST_COPY[key]?.it === "string" &&
      hostCopy.HOST_COPY[key].en !== hostCopy.HOST_COPY[key].it
  )
);

// ── shared craft tokens ─────────────────────────────────────────────────────
const tokens = fs.readFileSync(
  path.join(extRoot, "webview", "src", "shared", "tokens.css"),
  "utf8"
);
check("tokens: root font follows the workbench", tokens.includes("var(--vscode-font-size"));
check("tokens: reduced motion is handled", tokens.includes("prefers-reduced-motion: reduce"));
check("tokens: forced colors are handled", tokens.includes("forced-colors: active"));
check("tokens: high-contrast body classes are handled", tokens.includes("vscode-high-contrast"));
check("tokens: a screen-reader utility exists", tokens.includes(".rs-sr-only"));

for (const entry of [
  "webview/src/designer/canvas.tsx",
  "webview/src/preview/main.ts",
  "webview/src/props/main.tsx",
  "webview/src/losses/main.tsx",
]) {
  const source = fs.readFileSync(path.join(extRoot, entry), "utf8");
  check(`${entry}: imports the shared tokens`, source.includes("shared/tokens.css"));
}

for (const css of [
  "webview/src/designer/styles.css",
  "webview/src/preview/styles.css",
  "webview/src/props/styles.css",
  "webview/src/losses/styles.css",
]) {
  const source = fs.readFileSync(path.join(extRoot, css), "utf8");
  check(`${css}: has a forced-colors pass`, source.includes("forced-colors: active"));
  check(
    `${css}: chrome labels use the shared rem scale`,
    !/font-size:\s*\d+px/.test(source.replace(/\/\*[\s\S]*?\*\//g, "")),
    css
  );
}

console.log(failed === 0 ? "\nI18N GREEN" : `\nI18N: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
