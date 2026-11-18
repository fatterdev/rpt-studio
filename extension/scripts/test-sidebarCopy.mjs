// Sidebar copy gate (D017 / WP31 content pass): tree labels, tooltips, command
// titles and the Problems groups have English + Italian; block names come from
// the shared block catalog.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-sidebar-copy-"));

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

const sidebar = await load("src/sidebar/sidebarCopy.ts", "sidebarCopy");
const i18n = await load("src/i18n.ts", "i18n");
const problems = await load("src/problems.ts", "problems");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const keys = Object.keys(sidebar.SIDEBAR_COPY);
check("sidebar copy has a substantial catalog", keys.length >= 80, `${keys.length}`);
check("every sidebar key has both languages", i18n.catalogGaps(sidebar.SIDEBAR_COPY).length === 0, i18n.catalogGaps(sidebar.SIDEBAR_COPY).join(", "));
check("no empty sidebar translations", Object.values(sidebar.SIDEBAR_COPY).every((entry) => entry.en.trim() && entry.it.trim()));

sidebar.setSidebarCopyLocale("en");
check("English sidebar is the default", sidebar.tSidebar("emptyOutline") === "Open a reportset to see its structure.");
sidebar.setSidebarCopyLocale("it-IT");
check("Italian sidebar copy", sidebar.tSidebar("emptyOutline") === "Apri un reportset per vederne la struttura.");
check("Italian block name", sidebar.tBlockLabel("Field", "it") === "Campo");
sidebar.setSidebarCopyLocale("en");
check("explicit locale switch", sidebar.tSidebar("emptyOutline") === "Open a reportset to see its structure.");
sidebar.setSidebarCopyLocale("it-IT");
check("English block name", sidebar.tBlockLabel("Field", "en") === "Field");

const error = { id: "e", severity: "error", code: "x", message: "m", detail: "d" };
const warning = { id: "w", severity: "warning", code: "y", message: "m", detail: "d" };
check("English problem groups", problems.groupProblems([error, warning], "en").map((g) => g.label).join(",") === "Errors,Warnings");
check("Italian problem groups", problems.groupProblems([error, warning], "it").map((g) => g.label).join(",") === "Errori,Avvisi");
check("Italian problem summary", problems.problemSummary([error, warning], "it").includes("errore") && problems.problemSummary([error, warning], "it").includes("avviso"));

console.log(failed === 0 ? "\nSIDEBAR COPY GREEN" : `\nSIDEBAR COPY: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
