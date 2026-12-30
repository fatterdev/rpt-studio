// WP24 / D017: manifest gate. Pins the user-facing contribution surface:
// onboarding (walkthrough + viewsWelcome), the data-view toggle, marketplace
// metadata, and the removal of the leftover hello command. Every command link
// in walkthrough/welcome content must resolve to a contributed command (or a
// workbench builtin) and every walkthrough media file must exist.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
const nlsEn = JSON.parse(fs.readFileSync(path.join(extRoot, "package.nls.json"), "utf8"));
const nlsIt = JSON.parse(fs.readFileSync(path.join(extRoot, "package.nls.it.json"), "utf8"));
const localize = (value) =>
  typeof value === "string"
    ? value.replace(/%([^%]+)%/g, (match, key) => nlsEn[key] ?? match)
    : value;

let failed = 0;
function check(name, condition, detail) {
  if (condition) {
    console.log(`ok ${name}`);
  } else {
    failed++;
    console.error(`FAIL ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

const contributes = pkg.contributes ?? {};
const commands = new Set((contributes.commands ?? []).map((c) => c.command));
const views = new Set(
  Object.values(contributes.views ?? {})
    .flat()
    .map((v) => v.id)
);
const commandLinks = (text) =>
  [...String(text).matchAll(/command:([A-Za-z0-9_.\-]+)/g)].map((m) => m[1]);
const knownCommand = (id) => id.startsWith("workbench.") || commands.has(id);

// ── hygiene ──────────────────────────────────────────────────────────────────
check("no leftover rpt-studio.hello command", !commands.has("rpt-studio.hello"));
check(
  "marketplace icon exists",
  typeof pkg.icon === "string" && fs.existsSync(path.join(extRoot, pkg.icon)),
  pkg.icon
);
check(
  "categories are more than Other",
  Array.isArray(pkg.categories) &&
    pkg.categories.length > 0 &&
    !(pkg.categories.length === 1 && pkg.categories[0] === "Other"),
  JSON.stringify(pkg.categories)
);
check("keywords are set", Array.isArray(pkg.keywords) && pkg.keywords.length >= 5, `${pkg.keywords?.length ?? 0}`);
check("gallery banner is set", !!pkg.galleryBanner?.color && !!pkg.galleryBanner?.theme);

// ── i18n manifest (WP31) ─────────────────────────────────────────────────────
const referenced = new Set(
  [...JSON.stringify(pkg).matchAll(/%([^%"]+)%/g)].map((match) => match[1])
);
check("manifest uses localized strings", referenced.size > 40, `${referenced.size}`);
check(
  "every referenced key exists in the English bundle",
  [...referenced].every((key) => typeof nlsEn[key] === "string"),
  [...referenced].filter((key) => typeof nlsEn[key] !== "string").join(", ")
);
check(
  "every referenced key exists in the Italian bundle",
  [...referenced].every((key) => typeof nlsIt[key] === "string"),
  [...referenced].filter((key) => typeof nlsIt[key] !== "string").join(", ")
);
check(
  "English and Italian bundles have the same keys",
  Object.keys(nlsEn).sort().join(",") === Object.keys(nlsIt).sort().join(",")
);
check(
  "no empty manifest translations",
  Object.values(nlsEn).every((value) => String(value).trim() !== "") &&
    Object.values(nlsIt).every((value) => String(value).trim() !== "")
);
check(
  "the Italian bundle actually translates the views",
  nlsIt["view.reportsets"] !== nlsEn["view.reportsets"] &&
    nlsIt["view.refs"] !== nlsEn["view.refs"]
);
check("display name resolves", localize(pkg.displayName) === "rpt-studio");

// ── sidebar layout presets (W6) ──────────────────────────────────────────────
check("chooseLayout command contributed", commands.has("rpt-studio.chooseLayout"));
check(
  "chooseLayout is available from the command palette",
  !(contributes.menus?.commandPalette ?? []).some(
    (m) => m.command === "rpt-studio.chooseLayout" && m.when === "false"
  )
);
check(
  "chooseLayout title is localized",
  typeof nlsEn["command.chooseLayout"] === "string" &&
    typeof nlsIt["command.chooseLayout"] === "string" &&
    nlsEn["command.chooseLayout"] !== nlsIt["command.chooseLayout"]
);
check(
  "chooseLayout is on the reportsets title",
  (contributes.menus?.["view/title"] ?? []).some(
    (m) =>
      m.command === "rpt-studio.chooseLayout" &&
      String(m.when).includes("rptStudio.reportsets")
  )
);

// ── data-view toggle (WP24) ──────────────────────────────────────────────────
check("toggleDataView command contributed", commands.has("rpt-studio.toggleDataView"));
check("createProjectConfig command contributed", commands.has("rpt-studio.createProjectConfig"));
check("openBundleFolder command contributed", commands.has("rpt-studio.openBundleFolder"));
check(
  "toggleDataView has a keybinding",
  (contributes.keybindings ?? []).some((k) => k.command === "rpt-studio.toggleDataView")
);
check(
  "toggleDataView is on the editor title",
  (contributes.menus?.["editor/title"] ?? []).some((m) => m.command === "rpt-studio.toggleDataView")
);

// ── sample data (WP27a) ──────────────────────────────────────────────────────
check("editSampleData command contributed", commands.has("rpt-studio.editSampleData"));
check(
  "editSampleData is on the reportset item",
  (contributes.menus?.["view/item/context"] ?? []).some(
    (m) => m.command === "rpt-studio.editSampleData"
  )
);

// ── bindings (WP27b) ────────────────────────────────────────────────────────
const refsView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.refs"
);
check(
  "refs view is named Bindings (EN) / Associazioni (IT)",
  localize(refsView?.name) === "Bindings" &&
    nlsIt["view.refs"] === "Associazioni",
  `${localize(refsView?.name)} / ${nlsIt["view.refs"]}`
);
check("insertField command contributed", commands.has("rpt-studio.insertField"));
check("bindField command contributed", commands.has("rpt-studio.bindField"));
const itemMenus = contributes.menus?.["view/item/context"] ?? [];
check(
  "insertField is on the data-view items",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.insertField" &&
      String(m.when).includes("rptStudio.refs")
  )
);
check(
  "bindField is gated by the selected Field",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.bindField" &&
      String(m.when).includes("rptStudio.selectionKind == Field")
  )
);

// ── clarity (WP30) ─────────────────────────────────────────────────────────
const outlineView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.outline"
);
check("outline view exists in the activity bar", !!outlineView);
const problemsView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.problems"
);
check("problems view exists in the activity bar", !!problemsView);
check(
  "problems view is gated to Import-Migrate/All (native Problems panel stays available)",
  typeof problemsView?.when === "string" &&
    problemsView.when.includes("rptStudio.layout == import") &&
    problemsView.when.includes("rptStudio.layout == all")
);
for (const command of [
  "rpt-studio.renameBlock",
  "rpt-studio.duplicateBlock",
  "rpt-studio.deleteBlock",
  "rpt-studio.wrapInRepeat",
]) {
  check(`${command} is contributed`, commands.has(command));
  check(
    `${command} is on the outline items`,
    itemMenus.some(
      (m) => m.command === command && String(m.when).includes("rptStudio.outline")
    )
  );
}
check(
  "bindField is available on outline data leaves",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.bindField" &&
      String(m.when).includes("rptStudio.outline") &&
      String(m.when).includes("outlineBinding")
  )
);

// ── formulas section ────────────────────────────────────────────────────────
const formulasView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.formulas"
);
check("formulas view exists in the activity bar", !!formulasView);
check(
  "formulas view is named Formulas (EN) / Formule (IT)",
  localize(formulasView?.name) === "Formulas" &&
    nlsIt["view.formulas"] === "Formule",
  `${localize(formulasView?.name)} / ${nlsIt["view.formulas"]}`
);
check(
  "formulas view follows the W6 layout gate for a working reportset",
  typeof formulasView?.when === "string" &&
    formulasView.when.includes("rptStudio.layout == author") &&
    formulasView.when.includes("rptStudio.layout == data") &&
    formulasView.when.includes("rptStudio.layout == all") &&
    formulasView.when.includes("rptStudio.hasWorkingReportset")
);
check("editFormula command contributed", commands.has("rpt-studio.editFormula"));
check(
  "editFormula is available from the command palette",
  !(contributes.menus?.commandPalette ?? []).some(
    (m) => m.command === "rpt-studio.editFormula" && m.when === "false"
  )
);
check(
  "editFormula title is localized",
  typeof nlsEn["command.editFormula"] === "string" &&
    typeof nlsIt["command.editFormula"] === "string" &&
    nlsEn["command.editFormula"] !== nlsIt["command.editFormula"]
);
check(
  "editFormula is on the formula expression items",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.editFormula" &&
      String(m.when).includes("rptStudio.formulas") &&
      String(m.when).includes("viewItem == formulaExpr")
  )
);
const extensionSource = fs.readFileSync(
  path.join(extRoot, "src", "extension.ts"),
  "utf8"
);
check(
  "extension registers the formulas view and editFormula command",
  extensionSource.includes('"rptStudio.formulas"') &&
    extensionSource.includes('"rpt-studio.editFormula"')
);

// ── data model explorer (D019 / DM3) ───────────────────────────────────────
const dataModelView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.dataModel"
);
check("data model view exists in the activity bar", !!dataModelView);
for (const command of [
  "rpt-studio.importDataModel",
  "rpt-studio.generateModelSample",
  "rpt-studio.validateBindings",
  "rpt-studio.editDataModel",
  "rpt-studio.insertModelField",
  "rpt-studio.insertModelCollection",
  "rpt-studio.bindModelField",
]) {
  check(`${command} is contributed`, commands.has(command));
}
const titleMenus = contributes.menus?.["view/title"] ?? [];
const explorerMenus = contributes.menus?.["explorer/context"] ?? [];
check(
  "newReportset is on the Explorer folder context",
  explorerMenus.some(
    (m) =>
      m.command === "rpt-studio.newReportset" &&
      String(m.when).includes("explorerResourceIsFolder")
  )
);
check(
  "importDataModel is on the data model title",
  titleMenus.some(
    (m) =>
      m.command === "rpt-studio.importDataModel" &&
      String(m.when).includes("rptStudio.dataModel")
  )
);
check(
  "validateBindings is on the data model title",
  titleMenus.some(
    (m) =>
      m.command === "rpt-studio.validateBindings" &&
      String(m.when).includes("rptStudio.dataModel")
  )
);
check(
  "insertField is on the model leaves",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.insertField" &&
      String(m.when).includes("rptStudio.dataModel") &&
      String(m.when).includes("modelLeaf")
  )
);
check(
  "insertModelCollection is on the model arrays",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.insertModelCollection" &&
      String(m.when).includes("rptStudio.dataModel") &&
      String(m.when).includes("modelArray")
  )
);
check(
  "bindModelField is gated by the selected Field",
  itemMenus.some(
    (m) =>
      m.command === "rpt-studio.bindModelField" &&
      String(m.when).includes("rptStudio.selectionKind == Field")
  )
);
check(
  "generateModelSample and editDataModel are on the data model items",
  itemMenus.some((m) => m.command === "rpt-studio.generateModelSample") &&
    itemMenus.some((m) => m.command === "rpt-studio.editDataModel")
);
check(
  "the data model view has an import welcome",
  (contributes.viewsWelcome ?? []).some(
    (entry) =>
      entry.view === "rptStudio.dataModel" &&
      commandLinks(localize(entry.contents)).includes("rpt-studio.importDataModel")
  )
);

// ── report → data model mapping (W4) ────────────────────────────────────────
check("mapToDataModel command contributed", commands.has("rpt-studio.mapToDataModel"));
check(
  "mapToDataModel is available from the command palette",
  !(contributes.menus?.commandPalette ?? []).some(
    (m) => m.command === "rpt-studio.mapToDataModel" && m.when === "false"
  )
);
check(
  "mapToDataModel is on the designer editor title",
  (contributes.menus?.["editor/title"] ?? []).some(
    (m) =>
      m.command === "rpt-studio.mapToDataModel" &&
      String(m.when).includes("activeCustomEditorId == rptStudio.designerEditor")
  )
);
check(
  "mapToDataModel is on the data model title",
  titleMenus.some(
    (m) =>
      m.command === "rpt-studio.mapToDataModel" &&
      String(m.when).includes("rptStudio.dataModel")
  )
);
check(
  "mapToDataModel title is localized",
  typeof nlsEn["command.mapToDataModel"] === "string" &&
    typeof nlsIt["command.mapToDataModel"] === "string" &&
    nlsEn["command.mapToDataModel"] !== nlsIt["command.mapToDataModel"]
);

// ── batch runs (W3) ──────────────────────────────────────────────────────────
const batchRunsView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.batchRuns"
);
check("batch runs view exists in the activity bar", !!batchRunsView);
check(
  "batch runs view is named Batch runs (EN/IT)",
  localize(batchRunsView?.name) === "Batch runs" &&
    nlsIt["view.batchRuns"] === "Esecuzioni batch"
);
check("refreshBatchRuns command contributed", commands.has("rpt-studio.refreshBatchRuns"));
check(
  "refreshBatchRuns is on the batch runs title",
  titleMenus.some(
    (m) =>
      m.command === "rpt-studio.refreshBatchRuns" &&
      String(m.when).includes("rptStudio.batchRuns")
  )
);
check(
  "openBatchRun and openBatchEntry commands contributed",
  commands.has("rpt-studio.openBatchRun") && commands.has("rpt-studio.openBatchEntry")
);

// ── custom editor (WP28a) ───────────────────────────────────────────────────
const customEditors = contributes.customEditors ?? [];
const designerEditor = customEditors.find((e) => e.viewType === "rptStudio.designerEditor");
check("designer custom editor contributed", !!designerEditor);
check(
  "custom editor selects .rpts and .rptz",
  (designerEditor?.selector ?? []).some((s) => s.filenamePattern === "*.rpts") &&
    (designerEditor?.selector ?? []).some((s) => s.filenamePattern === "*.rptz")
);
check("custom editor is the default for its selector", designerEditor?.priority === "default");
check(
  "custom editor selectors are scoped to the file scheme",
  (designerEditor?.selector ?? []).every((s) => s.scheme === "file")
);
check(
  "canvas keybindings also match the custom editor",
  (contributes.keybindings ?? []).some(
    (k) =>
      k.command === "rpt-studio.toggleDataView" &&
      String(k.when).includes("activeCustomEditorId == rptStudio.designerEditor")
  )
);

// ── WP29: revert from disk ──────────────────────────────────────────────────
check("revertReport command contributed", commands.has("rpt-studio.revertReport"));
check(
  "revertReport is on the editor title",
  (contributes.menus?.["editor/title"] ?? []).some(
    (m) => m.command === "rpt-studio.revertReport"
  )
);

// ── diagnostics (PR10) ─────────────────────────────────────────────────────
check("diagnostics command contributed", commands.has("rpt-studio.diagnostics"));
check(
  "diagnostics is on a view title",
  [...(contributes.menus?.["view/title"] ?? [])].some(
    (m) => m.command === "rpt-studio.diagnostics"
  )
);
check(
  "diagnostics is available from the command palette",
  !(contributes.menus?.commandPalette ?? []).some(
    (m) => m.command === "rpt-studio.diagnostics" && m.when === "false"
  )
);
check(
  "diagnostics title is localized",
  typeof nlsEn["command.diagnostics"] === "string" &&
    typeof nlsIt["command.diagnostics"] === "string" &&
    nlsEn["command.diagnostics"] !== nlsIt["command.diagnostics"]
);

// ── viewsWelcome ─────────────────────────────────────────────────────────────
const welcome = contributes.viewsWelcome ?? [];
check("viewsWelcome entries exist", welcome.length >= 1);
for (const entry of welcome) {
  check(`viewsWelcome view exists: ${entry.view}`, views.has(entry.view));
  for (const link of commandLinks(localize(entry.contents))) {
    check(`viewsWelcome command resolves: ${link}`, knownCommand(link));
  }
}

// ── walkthrough ──────────────────────────────────────────────────────────────
const walkthrough = (contributes.walkthroughs ?? []).find((w) => w.id === "rptStudio.gettingStarted");
check("getting-started walkthrough exists", !!walkthrough);
if (walkthrough) {
  check("walkthrough has six steps", walkthrough.steps?.length === 6, `${walkthrough.steps?.length ?? 0}`);
  for (const step of walkthrough.steps ?? []) {
    const media = step.media?.markdown;
    check(`step ${step.id}: markdown media declared`, typeof media === "string", media);
    if (typeof media === "string") {
      check(`step ${step.id}: media file exists`, fs.existsSync(path.join(extRoot, media)), media);
      if (fs.existsSync(path.join(extRoot, media))) {
        const text = fs.readFileSync(path.join(extRoot, media), "utf8");
        for (const link of commandLinks(text)) {
          check(`step ${step.id}: media command resolves: ${link}`, knownCommand(link));
        }
      }
    }
    for (const link of commandLinks(localize(step.description))) {
      check(`step ${step.id}: description command resolves: ${link}`, knownCommand(link));
    }
    check(`step ${step.id}: completion events declared`, (step.completionEvents ?? []).length >= 1);
  }
}

console.log(failed === 0 ? "\nCONTRIBUTIONS GREEN" : `\nCONTRIBUTIONS: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
