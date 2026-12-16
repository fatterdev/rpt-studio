// PR7: license inventory for the release (the SBOM baseline; PR8 adds the
// machine SBOM). Rust packages come from `cargo metadata`, npm packages from
// the two lockfiles. The report is deterministic: sorted, no timestamps.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");

const args = process.argv.slice(2);
const i = args.indexOf("--out");
const out = path.resolve(i >= 0 && args[i + 1] ? args[i + 1] : path.join(repoRoot, "release", "licenses.json"));

function npmPackages(lockfile) {
  const lock = JSON.parse(fs.readFileSync(lockfile, "utf8"));
  const rows = [];
  for (const [key, entry] of Object.entries(lock.packages ?? {})) {
    if (key === "" || !entry.version) continue;
    const name = entry.name ?? key.slice(key.lastIndexOf("node_modules/") + "node_modules/".length);
    rows.push({
      name,
      version: entry.version,
      license: entry.license ?? "UNKNOWN",
      dev: entry.dev === true,
      optional: entry.optional === true,
    });
  }
  return rows.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

const metadata = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    cwd: repoRoot,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "ignore"],
  }),
);
const rust = metadata.packages
  .map((pkg) => ({
    name: pkg.name,
    version: pkg.version,
    license: pkg.license ?? "UNKNOWN",
    source: pkg.source ?? null,
    workspace: pkg.source === null,
  }))
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const report = {
  schemaVersion: 1,
  generatedBy: "extension/scripts/releaseLicenses.mjs",
  rust,
  npm: {
    extension: npmPackages(path.join(extRoot, "package-lock.json")),
    runtime: npmPackages(path.join(extRoot, "runtime", "package-lock.json")),
  },
};

fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);
console.log(
  `releaseLicenses: wrote ${path.relative(repoRoot, out)} (${rust.length} Rust, ` +
    `${report.npm.extension.length + report.npm.runtime.length} npm packages)`,
);
