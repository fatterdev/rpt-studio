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

// ── data-view toggle (WP24) ──────────────────────────────────────────────────
check("toggleDataView command contributed", commands.has("rpt-studio.toggleDataView"));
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

// ── data & bindings (WP27b) ─────────────────────────────────────────────────
const refsView = (contributes.views?.rptStudio ?? []).find(
  (v) => v.id === "rptStudio.refs"
);
check(
  "refs view is named Data & bindings",
  localize(refsView?.name) === "Data & bindings",
  localize(refsView?.name)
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
  check("walkthrough has five steps", walkthrough.steps?.length === 5, `${walkthrough.steps?.length ?? 0}`);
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
