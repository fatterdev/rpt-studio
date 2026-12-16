// Reproducible-build gate (PR12).
//
// Usage:
//   node scripts/verifyReproducibleBuild.mjs --a release/a.json --b release/b.json
//   node scripts/verifyReproducibleBuild.mjs --check release/release-manifest.json
//   node scripts/verifyReproducibleBuild.mjs --vsix rpt-studio-0.0.1.vsix
//   node scripts/verifyReproducibleBuild.mjs --repack <in.vsix> --out <out.vsix>
//
// `--a/--b` compares two manifests produced by two clean builds of the same
// commit. Every non-VSIX artifact must match byte-for-byte; the VSIX compares
// its timestamp-independent `contentHash` and `repackedSha256` (the raw ZIP
// bytes carry mtimes). `--check` validates one manifest against the files on
// disk and its own aggregate hash (the release workflow runs it after
// `releaseManifest.mjs`). `--repack` writes the deterministic store-only VSIX.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import {
  contentHashOfEntries,
  readZipEntries,
  repackedSha256,
  writeDeterministicZip,
} from "./lib/vsixContent.mjs";
import { aggregateContentHash, compareManifests } from "./lib/manifestCompare.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..");

const args = process.argv.slice(2);
const option = (name) => {
  const index = args.indexOf(name);
  return index >= 0 && args[index + 1] ? args[index + 1] : undefined;
};

function readJson(file) {
  return JSON.parse(fs.readFileSync(path.resolve(file), "utf8"));
}

function sha256(file) {
  return crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function usage() {
  console.error(
    [
      "verifyReproducibleBuild: usage",
      "  --a <manifest> --b <manifest>   compare two clean-build manifests",
      "  --check <manifest>              validate one manifest and its artifact files",
      "  --allow-dirty                   with --check: accept an uncommitted work package",
      "  --vsix <file>                   print the raw/content/repacked hashes",
      "  --repack <file> --out <file>    write the deterministic store-only repack",
    ].join("\n")
  );
}

function compare() {
  const leftFile = option("--a");
  const rightFile = option("--b");
  if (!leftFile || !rightFile) {
    usage();
    process.exit(1);
  }
  const result = compareManifests(readJson(leftFile), readJson(rightFile));
  if (!result.ok) {
    console.error("reproducible-build check FAILED:");
    for (const mismatch of result.mismatches) {
      console.error(`  - ${mismatch}`);
    }
    process.exit(1);
  }
  const left = readJson(leftFile);
  console.log(
    `reproducible-build check passed: ${left.artifacts.length} artifacts, ` +
      `contentHash ${left.contentHash}`
  );
  if (result.containerBytesDiffer) {
    console.log(
      "  note: the VSIX container bytes differ (ZIP mtimes); its contentHash and " +
        "repackedSha256 match, which is the documented acceptance."
    );
  }
}

function check() {
  const file = option("--check");
  if (!file) {
    usage();
    process.exit(1);
  }
  const manifest = readJson(file);
  const allowDirty = args.includes("--allow-dirty");
  const failures = [];
  if (manifest.schemaVersion !== 2) {
    failures.push(`schemaVersion ${manifest.schemaVersion} != 2`);
  }
  if (manifest.project !== "rpt-studio") {
    failures.push(`project ${JSON.stringify(manifest.project)} != "rpt-studio"`);
  }
  if (manifest.dirty !== false && !allowDirty) {
    failures.push("manifest is dirty (build from a clean tree, or pass --allow-dirty for a pre-commit proof)");
  }
  if (!Array.isArray(manifest.artifacts) || manifest.artifacts.length === 0) {
    failures.push("manifest has no artifacts");
  }
  const artifacts = manifest.artifacts ?? [];
  const sorted = [...artifacts].sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  if (JSON.stringify(artifacts.map((a) => a.path)) !== JSON.stringify(sorted.map((a) => a.path))) {
    failures.push("artifacts are not sorted by path");
  }
  if (manifest.contentHash !== aggregateContentHash(artifacts)) {
    failures.push("aggregate contentHash does not match the artifact list");
  }
  for (const artifact of artifacts) {
    const absolute = path.join(repoRoot, artifact.path);
    if (!fs.existsSync(absolute)) {
      failures.push(`${artifact.path}: missing on disk`);
      continue;
    }
    const raw = sha256(absolute);
    if (artifact.path.endsWith(".vsix")) {
      const entries = readZipEntries(fs.readFileSync(absolute));
      const contentHash = contentHashOfEntries(entries);
      if (artifact.contentHash !== contentHash) {
        failures.push(`${artifact.path}: contentHash does not match the container`);
      }
      if (artifact.repackedSha256 !== repackedSha256(absolute)) {
        failures.push(`${artifact.path}: repackedSha256 does not match the container`);
      }
      if (artifact.entries !== entries.length) {
        failures.push(`${artifact.path}: entry count ${artifact.entries} != ${entries.length}`);
      }
    } else {
      if (artifact.sha256 !== raw) {
        failures.push(`${artifact.path}: sha256 does not match the file`);
      }
      if (artifact.contentHash !== raw) {
        failures.push(`${artifact.path}: contentHash does not match the file`);
      }
    }
  }
  if (failures.length > 0) {
    console.error("manifest check FAILED:");
    for (const failure of failures) {
      console.error(`  - ${failure}`);
    }
    process.exit(1);
  }
  console.log(
    `manifest check passed: ${artifacts.length} artifacts, contentHash ${manifest.contentHash}`
  );
}

function vsixInfo() {
  const file = option("--vsix");
  if (!file) {
    usage();
    process.exit(1);
  }
  const entries = readZipEntries(fs.readFileSync(file));
  console.log(`file:          ${path.resolve(file)}`);
  console.log(`bytes:         ${fs.statSync(file).size}`);
  console.log(`sha256:        ${sha256(file)}`);
  console.log(`contentHash:   ${contentHashOfEntries(entries)}`);
  console.log(`repackedSha256:${repackedSha256(file)}`);
  console.log(`entries:       ${entries.length}`);
}

function repack() {
  const file = option("--repack");
  const out = option("--out");
  if (!file || !out) {
    usage();
    process.exit(1);
  }
  const entries = readZipEntries(fs.readFileSync(file));
  const hash = writeDeterministicZip(entries, out);
  console.log(`wrote ${out} (${entries.length} entries, sha256 ${hash})`);
}

if (args.includes("--a") || args.includes("--b")) {
  compare();
} else if (args.includes("--check")) {
  check();
} else if (args.includes("--vsix")) {
  vsixInfo();
} else if (args.includes("--repack")) {
  repack();
} else {
  usage();
  process.exit(1);
}
