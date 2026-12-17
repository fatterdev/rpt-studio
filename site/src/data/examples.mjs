// Catalog of the sample corpus presented at /examples/.
//
// `examples` are rendered at build time by scripts/build-examples.mjs with the
// Node @rpt-studio/runtime — the same contract as
// extension/runtime/test/local.mjs: `createRuntime({ wasm: bytes })`,
// `renderToHtml`, `renderToPdf`. `legacySources` are import-only fixtures: the
// page offers them as downloads and names the import command, but never renders
// them live.
//
// The generated status lives in .cache/examples.json (gitignored, no
// timestamps). The Astro pages and the sitemap read it so a checkout without
// the web runtime degrades to a notice instead of linking at pages that were
// not generated.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));

/**
 * The site root, resolved without relying on `import.meta.url`: Astro bundles
 * this module for the page build, so the bundled URL no longer points at
 * site/src/data. Both entry points (the site scripts and Astro) run with the
 * site directory as cwd; the repo root is accepted too. The URL-based fallback
 * keeps a direct `node site/scripts/build-examples.mjs` working.
 */
function resolveSiteRoot() {
  const candidates = [process.cwd(), path.resolve(process.cwd(), "site")];
  for (const candidate of candidates) {
    const manifest = path.join(candidate, "package.json");
    if (!fs.existsSync(manifest)) continue;
    try {
      if (JSON.parse(fs.readFileSync(manifest, "utf8")).name === "@rpt-studio/site") {
        return candidate;
      }
    } catch {
      // Not the site package; keep looking.
    }
  }
  return path.resolve(here, "..", "..");
}

const siteRoot = resolveSiteRoot();

/** Status written by scripts/build-examples.mjs (gitignored build artifact). */
export const examplesStatusFile = path.join(siteRoot, ".cache", "examples.json");

/** The `.rpts` samples rendered to HTML and PDF. */
export const examples = [
  {
    id: "demo",
    title: "Invoice",
    summary:
      "A flow invoice with a header table, line items, totals, notes and a running footer.",
    source: "samples/demo/invoice.rpts",
    data: "samples/demo/sample-data.json",
  },
  {
    id: "periods",
    title: "Periods and conditional styles",
    summary:
      "A positioned report whose repeat carries quarter and month period groups, with first-match conditional background colors on the amount field.",
    source: "samples/periods/report.rpts",
    data: "samples/periods/sample-data.json",
  },
  {
    id: "blank",
    title: "Blank report",
    summary:
      "The designer's starting point: A4 page setup, a running header, page numbers and a simple flow of title, bound fields and a repeated block.",
    source: "samples/blank/report.rpts",
    data: null,
    dataNote:
      "The fixture ships no sample-data.json, so the runtime's deterministic sample data is used.",
  },
];

/**
 * Legacy report sources: import fixtures only, never rendered live. The
 * `download` name is the file copied to public/examples/sources/.
 */
export const legacySources = [
  {
    id: "rdl",
    title: "SSRS report",
    format: "RDL",
    source: "samples/rdl/order-summary.rdl",
    download: "order-summary.rdl",
    importer: "rpt-studio: Import SSRS Report",
    summary:
      "Tablix detail band to repeat, typed dataset fields, a parameter in the page header and a page footer.",
  },
  {
    id: "jrxml",
    title: "JasperReports report",
    format: "JRXML",
    source: "samples/jrxml/order-summary.jrxml",
    download: "order-summary.jrxml",
    importer: "rpt-studio: Import JasperReports Report",
    summary:
      "Detail band to repeat, typed fields, a parameter in the running header, named styles and page numbers.",
  },
  {
    id: "birt",
    title: "BIRT report design",
    format: "RPTDESIGN",
    source: "samples/birt/order-summary.rptdesign",
    download: "order-summary.rptdesign",
    importer: "rpt-studio: Import BIRT Report Design",
    summary:
      "Table detail rows to repeat, column bindings, typed data-set columns, a scalar parameter and a named style.",
  },
  {
    id: "frx",
    title: "FastReport report",
    format: "FRX",
    source: "samples/frx/order-summary.frx",
    download: "order-summary.frx",
    importer: "rpt-studio: Import FastReport Report",
    summary:
      "Data band to repeat with alias-prefixed bindings, page numbers, a parameter binding and a named style.",
  },
  {
    id: "mrt",
    title: "Stimulsoft report (XML)",
    format: "MRT",
    source: "samples/mrt/order-summary.mrt",
    download: "order-summary.mrt",
    importer: "rpt-studio: Import Stimulsoft Report",
    summary:
      "ReportUnit page setup, data band to repeat, alias-prefixed bindings, page numbers and group bands mapped with the grouping reported.",
  },
  {
    id: "mrt-json",
    title: "Stimulsoft report (JSON)",
    format: "MRT (JSON)",
    source: "samples/mrt/order-summary-json.mrt",
    download: "order-summary-json.mrt",
    importer: "rpt-studio: Import Stimulsoft Report",
    summary:
      "The JSON form of the same fixture, converted into the XML model before the import.",
  },
  {
    id: "repx",
    title: "DevExpress report",
    format: "REPX",
    source: "samples/repx/employee-list.repx",
    download: "employee-list.repx",
    importer: "rpt-studio: Import DevExpress Report",
    summary:
      "Detail band to repeat, alias-prefixed expression and data bindings, hundredths-of-inch page setup and style resolution.",
  },
];

/**
 * Reads the build status when it exists and still matches the generated files.
 * A stale cache (examples removed by hand) reports `rendered: false`, so the
 * pages never link at a missing preview.
 */
export function readExamplesStatus() {
  if (!fs.existsSync(examplesStatusFile)) return null;
  let status;
  try {
    status = JSON.parse(fs.readFileSync(examplesStatusFile, "utf8"));
  } catch {
    return null;
  }
  if (status?.schemaVersion !== 1) return null;

  if (status.rendered) {
    const complete = (status.examples ?? []).every((example) =>
      ["index.html", `${example.id}.pdf`, "template.rpts", "data.json", "meta.json"].every(
        (file) => fs.existsSync(path.join(siteRoot, "public", "examples", example.id, file))
      )
    );
    if (!complete) {
      return { ...status, rendered: false, examples: [] };
    }
  }
  return status;
}
