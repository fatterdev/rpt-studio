// Byte budget gate. Records a baseline for the site's own HTML and JS (gzip
// bytes, level 9) and enforces, per file and in total:
//
//     size <= max(absolute cap, baseline * 1.15)
//
// The baseline is committed (site/budget-baseline.json); the first run without
// it records and passes. Generated API docs (dist/api/) and the Pagefind index
// are excluded: they are external generated surfaces, not authored pages.
//
// The playground is measured separately: its runtime glue + wasm are raw bytes
// (the wasm is the deployable payload, not a page asset that gzip represents)
// and must stay under 3 MiB. The playground's own page HTML and Astro JS are
// covered by the normal HTML/JS budgets above.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import zlib from "node:zlib";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const distRoot = path.join(siteRoot, "dist");
const baselineFile = path.join(siteRoot, "budget-baseline.json");

if (!fs.existsSync(distRoot)) {
  console.error("test-budget: site/dist does not exist; run `npm run build` first");
  process.exit(1);
}

/** Absolute caps (gzip bytes), from docs/PERFORMANCE-style thresholds: §10 of the plan. */
const ABSOLUTE = {
  html: 100 * 1024, // one docs page
  js: 150 * 1024, // all site JS together
};
const PLAYGROUND_CAP = 3 * 1024 * 1024; // runtime glue + wasm, raw bytes
const GROWTH = 1.15;

function walk(directory, result = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(absolute, result);
    else if (entry.isFile()) result.push(absolute);
  }
  return result;
}

const files = walk(distRoot)
  .map((absolute) => ({
    relative: path.relative(distRoot, absolute).split(path.sep).join("/"),
    absolute,
  }))
  .filter(
    (file) =>
      // Generated API docs and the search index are external generated
      // surfaces, both at the root and inside a version snapshot (/v1/api/...).
      !/(^|\/)api\/(rust|runtime)\//.test(file.relative) &&
      !/(^|\/)pagefind\//.test(file.relative)
  );

const html = {};
const js = {};

for (const file of files) {
  if (file.relative.endsWith(".html")) {
    const bytes = zlib.gzipSync(fs.readFileSync(file.absolute), { level: 9 }).length;
    html[file.relative] = bytes;
  } else if (file.relative.endsWith(".js") && file.relative.startsWith("_astro/")) {
    const bytes = zlib.gzipSync(fs.readFileSync(file.absolute), { level: 9 }).length;
    js[file.relative] = bytes;
  }
}

const totals = {
  htmlMax: Math.max(0, ...Object.values(html)),
  jsTotal: Object.values(js).reduce((sum, value) => sum + value, 0),
};

/** The playground runtime is generated into dist/playground/runtime/. */
const playground = {};
for (const [key, relative] of Object.entries({
  js: "playground/runtime/index.js",
  wasm: "playground/runtime/rpt-runtime.wasm",
})) {
  const absolute = path.join(distRoot, relative);
  if (fs.existsSync(absolute)) playground[key] = fs.statSync(absolute).size;
}
const playgroundTotal = Object.values(playground).reduce((sum, value) => sum + value, 0);

const baselineExists = fs.existsSync(baselineFile);
const baseline = baselineExists ? JSON.parse(fs.readFileSync(baselineFile, "utf8")) : null;

if (!baselineExists) {
  const record = {
    note:
      "Recorded by site/scripts/test-budget.mjs. Gzip level 9; site pages only " +
      "(dist/api and the Pagefind index excluded). The playground runtime is raw " +
      "bytes (glue + wasm) with a 3 MiB cap. Regenerate only with a deliberate, " +
      "reviewed size change.",
    absoluteCaps: ABSOLUTE,
    growth: GROWTH,
    totals,
    playground: { ...playground, total: playgroundTotal },
    html,
    js,
  };
  fs.writeFileSync(baselineFile, `${JSON.stringify(record, null, 2)}\n`, "utf8");
  console.log(
    `test-budget: baseline recorded (html max ${(totals.htmlMax / 1024).toFixed(1)} KiB, ` +
      `js total ${(totals.jsTotal / 1024).toFixed(1)} KiB, playground ${(
        playgroundTotal /
        (1024 * 1024)
      ).toFixed(2)} MiB) -> site/budget-baseline.json`
  );
  process.exit(0);
}

const failures = [];
const warnings = [];

function check(relative, current, previous, cap) {
  const allowed = Math.max(cap, Math.round((previous ?? 0) * GROWTH));
  if (current > allowed) {
    failures.push(
      `${relative}: ${(current / 1024).toFixed(1)} KiB > allowed ${(allowed / 1024).toFixed(1)} KiB ` +
        `(absolute cap ${(cap / 1024).toFixed(1)} KiB, baseline ${(
          (previous ?? 0) / 1024
        ).toFixed(1)} KiB x ${GROWTH})`
    );
  } else if (previous !== undefined && current > previous) {
    warnings.push(`${relative}: +${current - previous} B (still within budget)`);
  }
}

for (const [relative, bytes] of Object.entries(html)) {
  check(relative, bytes, baseline.html?.[relative], ABSOLUTE.html);
}
check("js total", totals.jsTotal, baseline.totals?.jsTotal, ABSOLUTE.js);
for (const [relative, bytes] of Object.entries(js)) {
  // Per-file JS is informational: the aggregate is the gate.
  if (baseline.js?.[relative] !== undefined && bytes > baseline.js[relative] * GROWTH) {
    warnings.push(`${relative}: ${bytes} B vs baseline ${baseline.js[relative]} B (aggregate still gated)`);
  }
}

if (playgroundTotal > 0) {
  const previous = baseline.playground?.total;
  const allowed = Math.max(PLAYGROUND_CAP, Math.round((previous ?? 0) * GROWTH));
  if (playgroundTotal > allowed) {
    failures.push(
      `playground runtime: ${(playgroundTotal / (1024 * 1024)).toFixed(2)} MiB > allowed ` +
        `${(allowed / (1024 * 1024)).toFixed(2)} MiB (cap ${(
          PLAYGROUND_CAP /
          (1024 * 1024)
        ).toFixed(1)} MiB, baseline ${((previous ?? 0) / (1024 * 1024)).toFixed(2)} MiB x ${GROWTH})`
    );
  }
}

const missing = Object.keys(baseline.html ?? {}).filter((relative) => !(relative in html));
if (missing.length > 0) {
  console.log(`test-budget: ${missing.length} baseline page(s) no longer built (routes moved or removed)`);
}

if (failures.length > 0) {
  console.error(`test-budget: ${failures.length} over budget`);
  for (const failure of failures) console.error(`  - ${failure}`);
  process.exit(1);
}

for (const warning of warnings.slice(0, 10)) console.log(`  note: ${warning}`);
function formatBytes(bytes) {
  return bytes >= 1024 * 1024
    ? `${(bytes / (1024 * 1024)).toFixed(2)} MiB`
    : `${(bytes / 1024).toFixed(1)} KiB`;
}
const playgroundText =
  playgroundTotal > 0
    ? `playground ${formatBytes(playgroundTotal)} (js ${formatBytes(playground.js ?? 0)}, ` +
      `wasm ${formatBytes(playground.wasm ?? 0)}; cap ${formatBytes(PLAYGROUND_CAP)})`
    : "playground runtime not present (build:playground skipped)";
console.log(
  `test-budget: ${Object.keys(html).length} page(s), html max ${(totals.htmlMax / 1024).toFixed(
    1
  )} KiB (cap ${(ABSOLUTE.html / 1024).toFixed(0)} KiB), js total ${(totals.jsTotal / 1024).toFixed(
    1
  )} KiB (cap ${(ABSOLUTE.js / 1024).toFixed(0)} KiB), ${playgroundText}`
);
