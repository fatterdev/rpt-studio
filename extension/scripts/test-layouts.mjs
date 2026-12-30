// Sidebar layout presets gate (W6): the pure layout helpers, the manifest
// `when` clauses, the context-key names and the EN/IT copy stay in sync.
// The test evaluates the real package.json clauses with a small `when`
// expression parser, so the manifest and layouts.ts cannot drift silently.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-layouts-"));

function load(entry, name) {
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

const layouts = await load("src/layouts.ts", "layouts");
const hostCopy = await load("src/hostCopy.ts", "hostCopy");
const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
const nlsEn = JSON.parse(
  fs.readFileSync(path.join(extRoot, "package.nls.json"), "utf8")
);
const nlsIt = JSON.parse(
  fs.readFileSync(path.join(extRoot, "package.nls.it.json"), "utf8")
);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// ── tiny VS Code `when` clause evaluator ─────────────────────────────────────
function tokenize(expr) {
  const tokens = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    const two = expr.slice(i, i + 2);
    if (two === "==" || two === "!=" || two === "&&" || two === "||") {
      tokens.push({ type: two });
      i += 2;
      continue;
    }
    if (ch === "!" || ch === "(" || ch === ")") {
      tokens.push({ type: ch });
      i++;
      continue;
    }
    const match = /^[A-Za-z0-9_.-]+/.exec(expr.slice(i));
    if (match) {
      tokens.push({ type: "id", value: match[0] });
      i += match[0].length;
      continue;
    }
    throw new Error(`unexpected token at ${JSON.stringify(expr.slice(i))} in ${expr}`);
  }
  return tokens;
}

function evaluateWhen(expr, context) {
  if (expr === undefined) {
    return true;
  }
  const tokens = tokenize(expr);
  let pos = 0;
  const peek = () => tokens[pos]?.type;
  const take = () => tokens[pos++];
  const valueOf = (token) => {
    if (token.type !== "id") {
      throw new Error(`expected identifier, got ${token.type}`);
    }
    if (token.value === "true") return true;
    if (token.value === "false") return false;
    if (Object.prototype.hasOwnProperty.call(context, token.value)) {
      return context[token.value];
    }
    return token.value;
  };
  const parsePrimary = () => {
    if (peek() === "(") {
      take();
      const value = parseOr();
      if (take()?.type !== ")") {
        throw new Error(`missing ) in ${expr}`);
      }
      return value;
    }
    return valueOf(take());
  };
  const parseUnary = () => {
    if (peek() === "!") {
      take();
      return !parseUnary();
    }
    return parsePrimary();
  };
  const parseEquality = () => {
    let left = parseUnary();
    while (peek() === "==" || peek() === "!=") {
      const op = take().type;
      const right = parseUnary();
      left = op === "==" ? left === right : left !== right;
    }
    return left;
  };
  const parseAnd = () => {
    let value = parseEquality();
    while (peek() === "&&") {
      take();
      const right = parseEquality();
      value = Boolean(value) && Boolean(right);
    }
    return value;
  };
  const parseOr = () => {
    let value = parseAnd();
    while (peek() === "||") {
      take();
      const right = parseAnd();
      value = Boolean(value) || Boolean(right);
    }
    return value;
  };
  const result = parseOr();
  if (pos !== tokens.length) {
    throw new Error(`trailing tokens in ${expr}`);
  }
  return Boolean(result);
}

// ── pure preset helpers ──────────────────────────────────────────────────────
check(
  "layout presets are ordered Author / Import-Migrate / Data / All",
  layouts.LAYOUT_PRESETS.join(",") === "author,import,data,all",
  layouts.LAYOUT_PRESETS.join(",")
);
check("default layout is Author", layouts.DEFAULT_LAYOUT === "author");
check(
  "workspaceState key is rptStudio.layout",
  layouts.LAYOUT_STATE_KEY === "rptStudio.layout"
);
for (const id of ["author", "import", "data", "all"]) {
  check(`normalizeLayout keeps ${id}`, layouts.normalizeLayout(id) === id);
}
for (const value of [undefined, null, "", "bogus", 42, "IMPORT"]) {
  check(
    `normalizeLayout(${JSON.stringify(value)}) falls back to Author`,
    layouts.normalizeLayout(value) === "author"
  );
}
check(
  "context key names are pinned",
  layouts.LAYOUT_CONTEXT_KEYS.layout === "rptStudio.layout" &&
    layouts.LAYOUT_CONTEXT_KEYS.hasWorkingReportset ===
      "rptStudio.hasWorkingReportset" &&
    layouts.LAYOUT_CONTEXT_KEYS.hasModel === "rptStudio.hasModel" &&
    layouts.LAYOUT_CONTEXT_KEYS.hasSelection === "rptStudio.hasSelection" &&
    layouts.LAYOUT_CONTEXT_KEYS.hasLosses === "rptStudio.hasLosses"
);

const sampleContext = {
  layout: "author",
  hasWorkingReportset: true,
  hasModel: true,
  hasSelection: false,
  hasLosses: true,
};
const contextValues = layouts.layoutContextValues(sampleContext);
check(
  "layoutContextValues emits all five context keys",
  Object.keys(contextValues).sort().join(",") ===
    [
      "rptStudio.hasLosses",
      "rptStudio.hasModel",
      "rptStudio.hasSelection",
      "rptStudio.hasWorkingReportset",
      "rptStudio.layout",
    ]
      .sort()
      .join(",") &&
    contextValues["rptStudio.layout"] === "author" &&
    contextValues["rptStudio.hasModel"] === true &&
    contextValues["rptStudio.hasSelection"] === false
);

// ── preset copy ──────────────────────────────────────────────────────────────
hostCopy.setHostCopyLocale("en-US");
const enLabels = {};
for (const preset of layouts.LAYOUT_PRESET_COPY) {
  enLabels[preset.id] = hostCopy.tHost(preset.labelKey);
  check(
    `${preset.id}: label and description exist in EN/IT`,
    typeof hostCopy.HOST_COPY[preset.labelKey]?.en === "string" &&
      typeof hostCopy.HOST_COPY[preset.labelKey]?.it === "string" &&
      typeof hostCopy.HOST_COPY[preset.descriptionKey]?.en === "string" &&
      typeof hostCopy.HOST_COPY[preset.descriptionKey]?.it === "string"
  );
}
check(
  "preset copy covers the presets in order",
  layouts.LAYOUT_PRESET_COPY.map((preset) => preset.id).join(",") ===
    layouts.LAYOUT_PRESETS.join(",")
);
check(
  "English preset labels match the QuickPick choices",
  enLabels.author === "Author" &&
    enLabels.import === "Import-Migrate" &&
    enLabels.data === "Data" &&
    enLabels.all === "All",
  JSON.stringify(enLabels)
);
check(
  "preset labels are distinct",
  new Set(Object.values(enLabels)).size === layouts.LAYOUT_PRESETS.length
);
hostCopy.setHostCopyLocale("it-IT");
const itLabels = {};
for (const preset of layouts.LAYOUT_PRESET_COPY) {
  itLabels[preset.id] = hostCopy.tHost(preset.labelKey);
}
check(
  "Italian preset labels are translated",
  itLabels.author === "Autore" &&
    itLabels.import === "Importa e migra" &&
    itLabels.data === "Dati" &&
    itLabels.all === "Tutto",
  JSON.stringify(itLabels)
);
check(
  "QuickPick placeholder is localized in EN and IT",
  hostCopy.HOST_COPY.layoutPickPlaceholder.en !==
    hostCopy.HOST_COPY.layoutPickPlaceholder.it &&
    hostCopy.HOST_COPY.layoutPickPlaceholder.it.includes("layout")
);

// ── manifest views vs. pure visibility ───────────────────────────────────────
const views = pkg.contributes?.views?.rptStudio ?? [];
const viewById = new Map(views.map((view) => [view.id, view]));
check(
  "manifest contributes exactly the expected rptStudio views",
  views.length === Object.keys(layouts.VIEW_IDS).length &&
    Object.values(layouts.VIEW_IDS).every((id) => viewById.has(id)),
  `${views.length} views`
);
for (const [key, id] of Object.entries(layouts.VIEW_IDS)) {
  const view = viewById.get(id);
  const expected = layouts.VIEW_WHEN_CLAUSES[key];
  check(
    `${id}: when clause matches layouts.ts`,
    !!view && view.when === expected,
    view ? `${view.when} vs ${expected}` : "missing view"
  );
  if (view) {
    try {
      evaluateWhen(view.when, sampleContext);
    } catch (err) {
      check(`${id}: when clause parses`, false, err.message);
    }
  }
}

const contexts = [
  {
    name: "Author (empty)",
    ctx: {
      layout: "author",
      hasWorkingReportset: false,
      hasModel: false,
      hasSelection: false,
      hasLosses: false,
    },
  },
  {
    name: "Author (full)",
    ctx: {
      layout: "author",
      hasWorkingReportset: true,
      hasModel: true,
      hasSelection: true,
      hasLosses: true,
    },
  },
  {
    name: "Import-Migrate (empty)",
    ctx: {
      layout: "import",
      hasWorkingReportset: false,
      hasModel: false,
      hasSelection: false,
      hasLosses: false,
    },
  },
  {
    name: "Import-Migrate (working reportset)",
    ctx: {
      layout: "import",
      hasWorkingReportset: true,
      hasModel: true,
      hasSelection: true,
      hasLosses: true,
    },
  },
  {
    name: "Data (empty)",
    ctx: {
      layout: "data",
      hasWorkingReportset: false,
      hasModel: false,
      hasSelection: false,
      hasLosses: false,
    },
  },
  {
    name: "Data (working reportset)",
    ctx: {
      layout: "data",
      hasWorkingReportset: true,
      hasModel: true,
      hasSelection: true,
      hasLosses: false,
    },
  },
  {
    name: "All (empty)",
    ctx: {
      layout: "all",
      hasWorkingReportset: false,
      hasModel: false,
      hasSelection: false,
      hasLosses: false,
    },
  },
  {
    name: "All (full)",
    ctx: {
      layout: "all",
      hasWorkingReportset: true,
      hasModel: true,
      hasSelection: true,
      hasLosses: true,
    },
  },
];

const contextKeyValues = (ctx) => ({
  "rptStudio.layout": ctx.layout,
  "rptStudio.hasWorkingReportset": ctx.hasWorkingReportset,
  "rptStudio.hasModel": ctx.hasModel,
  "rptStudio.hasSelection": ctx.hasSelection,
  "rptStudio.hasLosses": ctx.hasLosses,
});

for (const { name, ctx } of contexts) {
  const manifestVisible = [];
  for (const [key, id] of Object.entries(layouts.VIEW_IDS)) {
    const view = viewById.get(id);
    const fromManifest = evaluateWhen(view?.when, contextKeyValues(ctx));
    const fromPure = layouts.isViewVisible(key, ctx);
    check(
      `${name} · ${id}: manifest when equals pure visibility`,
      fromManifest === fromPure,
      `manifest=${fromManifest} pure=${fromPure}`
    );
    if (fromManifest) manifestVisible.push(key);
  }
  check(
    `${name} · visibleViews matches manifest`,
    layouts.visibleViews(ctx).join(",") === manifestVisible.join(","),
    layouts.visibleViews(ctx).join(",")
  );
}

const expectedVisibility = [
  [
    "Author empty shows the authoring shell only",
    contexts[0].ctx,
    "reportsets,toolbox,outline",
  ],
  [
    "Author full shows authoring views plus losses, not import-only views",
    contexts[1].ctx,
    "reportsets,toolbox,outline,refs,formulas,dataModel,props,losses",
  ],
  [
    "Import-Migrate shows import/action/loss/batch views",
    contexts[2].ctx,
    "reportsets,losses,problems,actions,batchRuns",
  ],
  [
    "Import-Migrate keeps Outline with a working reportset but hides data views",
    contexts[3].ctx,
    "reportsets,outline,losses,problems,actions,batchRuns",
  ],
  [
    "Data empty shows reportsets and the data model",
    contexts[4].ctx,
    "reportsets,dataModel",
  ],
  [
    "Data with a working reportset adds outline and bindings",
    contexts[5].ctx,
    "reportsets,outline,refs,formulas,dataModel",
  ],
  [
    "All empty exposes every view",
    contexts[6].ctx,
    Object.keys(layouts.VIEW_IDS).join(","),
  ],
  [
    "All full exposes every view",
    contexts[7].ctx,
    Object.keys(layouts.VIEW_IDS).join(","),
  ],
];
for (const [name, ctx, expected] of expectedVisibility) {
  const actual = layouts.visibleViews(ctx).join(",");
  check(name, actual === expected, actual);
}

// ── manifest command and wiring ──────────────────────────────────────────────
const commands = new Set(
  (pkg.contributes?.commands ?? []).map((entry) => entry.command)
);
check("chooseLayout command is contributed", commands.has("rpt-studio.chooseLayout"));
check(
  "chooseLayout title is localized in EN/IT",
  typeof nlsEn["command.chooseLayout"] === "string" &&
    typeof nlsIt["command.chooseLayout"] === "string" &&
    nlsEn["command.chooseLayout"] !== nlsIt["command.chooseLayout"]
);
check(
  "refs view is labeled Bindings / Associazioni",
  nlsEn["view.refs"] === "Bindings" && nlsIt["view.refs"] === "Associazioni"
);
const extensionSource = fs.readFileSync(
  path.join(extRoot, "src", "extension.ts"),
  "utf8"
);
check(
  "extension registers rpt-studio.chooseLayout",
  extensionSource.includes('"rpt-studio.chooseLayout"')
);
check(
  "extension persists the layout in workspaceState and writes the context keys",
  extensionSource.includes("LAYOUT_STATE_KEY") &&
    extensionSource.includes("LAYOUT_CONTEXT_KEYS") &&
    extensionSource.includes("layoutContextValues")
);

console.log(failed === 0 ? "\nLAYOUTS GREEN" : `\nLAYOUTS: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
