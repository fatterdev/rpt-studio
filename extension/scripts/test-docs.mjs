// Documentation and support-surface gate (PR10): the required pages exist, the
// relative links resolve, the limitations/migration pages cover the contract,
// the sample gallery points at real fixtures and the issue template asks for
// the diagnostics block.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const required = [
  "docs/user/README.md",
  "docs/user/install.md",
  "docs/user/first-report.md",
  "docs/user/import.md",
  "docs/user/data-model.md",
  "docs/user/export.md",
  "docs/user/print-pdf.md",
  "docs/user/troubleshooting.md",
  "docs/user/faq.md",
  "docs/user/logs.md",
  "docs/user/samples.md",
  "docs/contributor/README.md",
  "docs/contributor/build.md",
  "docs/contributor/test.md",
  "docs/contributor/release.md",
  "docs/contributor/architecture.md",
  "docs/KNOWN-LIMITATIONS.md",
  "docs/MIGRATION.md",
  ".github/ISSUE_TEMPLATE/bug_report.yml",
  ".github/ISSUE_TEMPLATE/feature_request.yml",
  ".github/ISSUE_TEMPLATE/config.yml",
];
for (const file of required) {
  check(`exists: ${file}`, fs.existsSync(path.join(repoRoot, file)), file);
}

const read = (file) => fs.readFileSync(path.join(repoRoot, file), "utf8");

// ── relative links resolve ──────────────────────────────────────────────────
const linkFiles = [
  "extension/README.md",
  ...required.filter((file) => file.endsWith(".md")),
];
const broken = [];
for (const file of linkFiles) {
  if (!fs.existsSync(path.join(repoRoot, file))) continue;
  const text = read(file);
  for (const match of text.matchAll(/\]\(([^)\s]+)\)/g)) {
    let target = match[1];
    if (/^(https?:|mailto:|command:|#)/.test(target)) continue;
    target = target.split("#")[0];
    if (!target) continue;
    const resolved = path.resolve(path.dirname(path.join(repoRoot, file)), target);
    if (!fs.existsSync(resolved)) {
      broken.push(`${file} -> ${target}`);
    }
  }
}
check("every relative documentation link resolves", broken.length === 0, broken.join("; "));

// ── known limitations cover the contract ────────────────────────────────────
const limitations = read("docs/KNOWN-LIMITATIONS.md");
for (const boundary of ["hostData", "fontLicense", "foreignRuntime", "nativeLibrary"]) {
  check(`limitations name ${boundary}`, limitations.includes(boundary));
}
check("limitations explain OutOfScope", limitations.includes("OutOfScope"));
check("limitations explain that Open is a defect", limitations.includes("`Open` is not an accepted state"));
check("limitations cover an HTML .rpt", limitations.includes("HTML document named `.rpt`"));
check("limitations cover an empty report", limitations.includes("no printable body"));
check("limitations link the closed catalog", limitations.includes("LOSS-MAP.md"));

// ── migration covers both migrations ────────────────────────────────────────
const migration = read("docs/MIGRATION.md");
for (const token of [
  "v0",
  "v1",
  "v2",
  "schemaVersion",
  "containerVersion",
  "D014",
  "D015",
  "D016",
  "D018",
  "in memory",
]) {
  check(`migration names ${token}`, migration.includes(token));
}
check(
  "migration says D018 supersedes D014 acceptance language",
  migration.includes("supersedes D014")
);

// ── sample gallery points at real fixtures ─────────────────────────────────
const gallery = read("docs/user/samples.md");
for (const fixture of [
  "samples/blank/report.rpts",
  "samples/periods/report.rpts",
  "samples/periods/sample-data.json",
  "samples/models/orders.schema.json",
  "samples/models/order.xsd",
  "samples/models/orders.csv",
  "samples/models/orders.dataset.json",
  "samples/models/report.dataset.xsd",
  "samples/rdl/order-summary.rdl",
  "samples/jrxml/order-summary.jrxml",
  "samples/birt/order-summary.rptdesign",
  "samples/frx/order-summary.frx",
  "samples/mrt/order-summary.mrt",
  "samples/repx/employee-list.repx",
]) {
  check(`gallery references ${fixture}`, gallery.includes(fixture));
  check(`fixture exists: ${fixture}`, fs.existsSync(path.join(repoRoot, fixture)), fixture);
}

// ── README links the docs set ──────────────────────────────────────────────
// The extension README is also the Marketplace listing, where relative paths to
// ../docs do not resolve; it may link the public site route instead.
const readme = read("extension/README.md");
const README_PUBLIC_URLS = new Map([
  ["../docs/user/README.md", "https://fatterdev.github.io/rpt-studio/guide/"],
  ["../docs/user/samples.md", "https://fatterdev.github.io/rpt-studio/guide/samples/"],
  [
    "../docs/KNOWN-LIMITATIONS.md",
    "https://fatterdev.github.io/rpt-studio/reference/known-limitations/",
  ],
  ["../docs/MIGRATION.md", "https://fatterdev.github.io/rpt-studio/reference/migration/"],
  ["../docs/contributor/README.md", "https://fatterdev.github.io/rpt-studio/contributor/"],
  ["../docs/user/logs.md", "https://fatterdev.github.io/rpt-studio/guide/logs/"],
]);
for (const target of README_PUBLIC_URLS.keys()) {
  const publicUrl = README_PUBLIC_URLS.get(target);
  check(
    `README links ${target}`,
    readme.includes(`](${target})`) || readme.includes(`](${publicUrl})`)
  );
}
check(
  "README documents the diagnostics command",
  readme.includes("rpt-studio.diagnostics") && readme.includes("redacted")
);

// ── issue template asks for diagnostics ────────────────────────────────────
const bug = read(".github/ISSUE_TEMPLATE/bug_report.yml");
check("bug template asks for the diagnostics block", bug.includes("Diagnostics block"));
check(
  "bug template names the command",
  bug.includes("rpt-studio: Diagnostics") || bug.includes("rpt-studio.diagnostics")
);
check("bug template asks for steps", bug.includes("Steps to reproduce"));
check("bug template asks for the area", bug.includes("Area"));
check("bug template has a privacy check", bug.includes("Privacy check"));
const feature = read(".github/ISSUE_TEMPLATE/feature_request.yml");
check("feature template exists with a boundary check", feature.includes("Boundary check"));
check(
  "issue config points at the user guide",
  read(".github/ISSUE_TEMPLATE/config.yml").includes("docs/user/README.md")
);

// ── troubleshooting documents the diagnostics command ──────────────────────
const troubleshooting = read("docs/user/troubleshooting.md");
check(
  "troubleshooting documents diagnostics",
  troubleshooting.includes("rpt-studio: Diagnostics") &&
    troubleshooting.includes("redacts") &&
    troubleshooting.includes("no network call")
);
check(
  "troubleshooting links the log page",
  troubleshooting.includes("logs.md")
);

// ── no secret examples in the docs set ─────────────────────────────────────
const secretPattern = /(?:Password|Pwd|User ID|Authorization|Bearer)\s*[=:]\s*(?!\[REDACTED\]|…|\.\.\.)[^\s`]+/i;
const secretHits = [];
for (const file of linkFiles) {
  if (!fs.existsSync(path.join(repoRoot, file))) continue;
  const text = read(file);
  for (const line of text.split(/\r?\n/)) {
    if (secretPattern.test(line) && !line.includes("[REDACTED]") && !line.includes("`Password=`")) {
      secretHits.push(`${file}: ${line.trim()}`);
    }
  }
}
check("no secret-looking example in the docs set", secretHits.length === 0, secretHits.join(" | "));

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\ndocs checks passed");
