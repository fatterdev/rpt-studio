// Props model test (D017 / WP30): the information architecture, the
// layout-gated field catalog, and the millimetre ↔ editor-unit conversion.
// Pure module: no VS Code host, no webview.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-props-model-"));
const bundle = path.join(tmp, "propsModel.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "propsModel.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const blocksBundle = path.join(tmp, "blocks.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "blocks.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: blocksBundle,
  logLevel: "silent",
});

const model = await import(url.pathToFileURL(bundle).href);
const blocks = await import(url.pathToFileURL(blocksBundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const keys = (fields) => Object.keys(fields);

// ── field catalog completeness (human labels + help) ────────────────────────
{
  const all = [
    ...Object.entries(blocks.BLOCKS).flatMap(([type, def]) =>
      Object.entries(def.fields).map(([name, field]) => ({ type, name, field }))
    ),
    ...Object.entries(blocks.PAGE_BLOCK.fields).map(([name, field]) => ({
      type: "Page",
      name,
      field,
    })),
  ];
  check("the catalog is not empty", all.length > 30, `${all.length} fields`);
  check(
    "every field declares a section",
    all.every(({ field }) => typeof field.section === "string" && field.section.length > 0)
  );
  check(
    "every field declares a human label",
    all.every(({ field }) => typeof field.label === "string" && field.label.trim().length > 0)
  );
  check(
    "every field declares a help line",
    all.every(({ field }) => typeof field.help === "string" && field.help.trim().length > 0)
  );
  check(
    "every section is one of the five IA sections",
    all.every(({ field }) =>
      ["content", "data", "pagination", "appearance", "advanced"].includes(field.section)
    )
  );
  check(
    "the section order is Content → Data → Pagination → Appearance → Advanced",
    blocks.PROPS_SECTIONS.map((s) => s.id).join(",") ===
      "content,data,pagination,appearance,advanced"
  );
}

// ── layout gating (v2 invariant 11) ─────────────────────────────────────────
{
  const flowSection = model.fieldsForBlock("Section", { layout: "flow", hasGrid: false });
  check("flow Section: no positioned role", !("role" in flowSection));
  check("flow Section: no frame", !("frame.x" in flowSection));
  check("flow Section: no behavior", !("behavior.overflow" in flowSection));
  check("flow Section: keeps pagination breaks", "breakBefore" in flowSection && "keepWithNext" in flowSection);
  check("flow Section: keeps label + notes", "label" in flowSection && "notes" in flowSection);

  const positionedSection = model.fieldsForBlock("Section", {
    layout: "positioned",
    hasGrid: true,
  });
  check("positioned Section: role + frame + grid", ["role", "frame.x", "grid.col"].every((k) => k in positionedSection));
  const noGrid = model.fieldsForBlock("Section", { layout: "positioned", hasGrid: false });
  check("positioned without a page grid: no grid fields", !("grid.col" in noGrid) && "frame.x" in noGrid);

  const flowField = model.fieldsForBlock("Field", { layout: "flow", hasGrid: false });
  check("flow Field: data + label only", keys(flowField).join(",") === "fieldPath,label,notes");
  const positionedField = model.fieldsForBlock("Field", { layout: "positioned", hasGrid: false });
  check("positioned Field: frame fields appended", "frame.width" in positionedField && "frame.height" in positionedField);

  const flowPage = model.pageFields({ layout: "flow", hasGrid: false });
  check("flow Page: page geometry stays", ["size", "width", "margin.top", "runningHeader"].every((k) => k in flowPage));
  check("flow Page: positioned-only fields hidden", !("columns" in flowPage) && !("grid.columns" in flowPage));
  const positionedPage = model.pageFields({ layout: "positioned", hasGrid: false });
  check("positioned Page: columns + grid", "columns" in positionedPage && "grid.columns" in positionedPage);
}

// ── grouping ────────────────────────────────────────────────────────────────
{
  const fields = model.fieldsForBlock("Section", { layout: "positioned", hasGrid: true });
  const groups = model.groupProps(fields);
  check(
    "groups follow the IA order and omit empty sections",
    groups.map((g) => g.id).join(",") === "content,pagination,appearance,advanced",
    groups.map((g) => g.id).join(",")
  );
  check("Content leads with the outline name", groups[0].fields[0][0] === "label");
  const advanced = groups.find((g) => g.id === "advanced");
  check(
    "Advanced carries notes + frame + grid",
    ["notes", "frame.x", "frame.y", "frame.width", "frame.height", "grid.col", "grid.span"].every(
      (name) => advanced.fields.some(([key]) => key === name)
    )
  );
  const empty = model.groupProps({});
  check("no fields → no sections", empty.length === 0);
}

// ── editor units ────────────────────────────────────────────────────────────
{
  const close = (a, b) => Math.abs(a - b) < 0.001;
  check("25.4 mm = 1 in", close(model.mmToUnit(25.4, "in"), 1));
  check("1 in = 25.4 mm", close(model.unitToMm(1, "in"), 25.4));
  check("10 mm = 1 cm", close(model.mmToUnit(10, "cm"), 1));
  check("2.54 cm = 25.4 mm", close(model.unitToMm(2.54, "cm"), 25.4));
  check("25.4 mm = 72 pt", close(model.mmToUnit(25.4, "pt"), 72));
  check("72 pt = 25.4 mm", close(model.unitToMm(72, "pt"), 25.4));
  check("25.4 mm = 96 px", close(model.mmToUnit(25.4, "px"), 96));
  check("96 px = 25.4 mm", close(model.unitToMm(96, "px"), 25.4));
  check(
    "round trip keeps the contract precision",
    model.unitToMm(model.mmToUnit(21.17, "cm"), "cm") === 21.17
  );
  check("mm is the identity unit", model.mmToUnit(12.345, "mm") === 12.345);
  check("step 0.5 mm = 0.05 cm", close(model.unitStep(0.5, "cm"), 0.05));
  check("step 0.5 mm ≈ 0.02 in", close(model.unitStep(0.5, "in"), 0.02));
  check("unit guard accepts the five units", ["mm", "cm", "in", "pt", "px"].every((u) => model.isEditorUnit(u)));
  check("unit guard rejects jargon", !model.isEditorUnit("inch"));
}

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nprops model checks passed");
