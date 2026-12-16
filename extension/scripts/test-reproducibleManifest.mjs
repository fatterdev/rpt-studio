// Reproducible release-manifest gate (PR12).
//
// Pins the ZIP content hash (timestamp-independent), the deterministic repack,
// the manifest comparison and the manifest fields. The real two-clean-build
// proof is `node scripts/verifyReproducibleBuild.mjs --a … --b …`; this test is
// the fast, build-free contract check that runs in `npm test` / `test:ci`.
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import {
  contentHashOfEntries,
  deterministicZipBuffer,
  readZipEntries,
  writeDeterministicZip,
} from "./lib/vsixContent.mjs";
import { aggregateContentHash, compareManifests } from "./lib/manifestCompare.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-repro-"));

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const entries = [
  { name: "extension/package.json", data: Buffer.from('{"name":"rpt-studio"}\n') },
  { name: "extension/dist/extension.js", data: Buffer.from("console.log(1);\n") },
  { name: "extension/README.md", data: Buffer.from("# rpt-studio\n") },
];

// ── deterministic repack ───────────────────────────────────────────────────
const first = deterministicZipBuffer(entries);
const second = deterministicZipBuffer([...entries].reverse());
check("the deterministic repack is byte-identical", first.equals(second));
check(
  "the deterministic repack has the fixed 1980 timestamp",
  first.readUInt16LE(10) === 0 && first.readUInt16LE(12) === 0x21,
  `${first.readUInt16LE(10)}/${first.readUInt16LE(12).toString(16)}`
);

const zipA = path.join(tmp, "a.vsix");
const zipB = path.join(tmp, "b.vsix");
writeDeterministicZip(entries, zipA);
writeDeterministicZip(entries, zipB);
check("two repacks on disk are byte-identical", fs.readFileSync(zipA).equals(fs.readFileSync(zipB)));

// ── ZIP round-trip and content hash ────────────────────────────────────────
const read = readZipEntries(fs.readFileSync(zipA));
check("every entry round-trips", read.length === entries.length);
check(
  "entry names and bytes round-trip",
  read.every((entry) => {
    const source = entries.find((candidate) => candidate.name === entry.name);
    return !!source && source.data.equals(entry.data);
  })
);
const hash = contentHashOfEntries(read);
check("content hash is stable", hash === contentHashOfEntries(read));
check("content hash is order-independent", hash === contentHashOfEntries([...read].reverse()));

// A ZIP with different timestamps has the same content hash but different bytes.
const mutated = Buffer.from(first);
for (let index = 0; index < mutated.length - 4; index += 1) {
  if (mutated.readUInt32LE(index) === 0x04034b50) {
    mutated.writeUInt16LE(0x1234, index + 10); // DOS time
    mutated.writeUInt16LE(0x4321, index + 12); // DOS date
  }
}
const mutatedEntries = readZipEntries(mutated);
const rawA = crypto.createHash("sha256").update(first).digest("hex");
const rawB = crypto.createHash("sha256").update(mutated).digest("hex");
check("mutated ZIP bytes differ", rawA !== rawB);
check(
  "content hash ignores ZIP timestamps",
  contentHashOfEntries(mutatedEntries) === hash,
  `${contentHashOfEntries(mutatedEntries)} vs ${hash}`
);
const changed = [...read];
changed[0] = { ...changed[0], data: Buffer.from("changed") };
check("content hash changes with the content", contentHashOfEntries(changed) !== hash);

// ── manifest comparison ────────────────────────────────────────────────────
function manifest(overrides = {}) {
  const artifacts = [
    {
      path: "extension/dist/extension.js",
      bytes: 10,
      sha256: "a".repeat(64),
      contentHash: "a".repeat(64),
    },
    {
      path: "extension/rpt-studio-0.0.1.vsix",
      bytes: 20,
      sha256: "b".repeat(64),
      contentHash: "c".repeat(64),
      repackedSha256: "d".repeat(64),
      entries: 3,
    },
  ];
  return {
    schemaVersion: 2,
    project: "rpt-studio",
    version: "0.0.1",
    commit: "e7d5bd8",
    buildCommand: "npm run package",
    toolchain: { node: "v26.13.1", rustc: "rustc 1.100.0" },
    inputs: { "Cargo.lock": "e".repeat(64) },
    platform: "win32-x64",
    dirty: false,
    artifacts,
    contentHash: aggregateContentHash(artifacts),
    ...overrides,
  };
}

const base = manifest();
check("the same manifest compares equal", compareManifests(base, base).ok);

const vsixOnly = manifest();
vsixOnly.artifacts[1] = { ...vsixOnly.artifacts[1], sha256: "f".repeat(64) };
const vsixResult = compareManifests(base, vsixOnly);
check("a different VSIX container byte hash is accepted", vsixResult.ok);
check("the container difference is reported", vsixResult.containerBytesDiffer);

const contentChanged = manifest();
contentChanged.artifacts[0] = { ...contentChanged.artifacts[0], contentHash: "0".repeat(64) };
check("a changed artifact content hash fails", !compareManifests(base, contentChanged).ok);

const repackChanged = manifest();
repackChanged.artifacts[1] = { ...repackChanged.artifacts[1], repackedSha256: "0".repeat(64) };
check("a changed deterministic repack fails", !compareManifests(base, repackChanged).ok);

const commitChanged = manifest({ commit: "0000000" });
check("a different commit fails", !compareManifests(base, commitChanged).ok);
const dirty = manifest({ dirty: true });
check("a dirty/clean mismatch fails", !compareManifests(base, dirty).ok);
check("two equally dirty builds compare", compareManifests(dirty, dirty).ok);
const missing = manifest();
missing.artifacts = [missing.artifacts[0]];
missing.contentHash = aggregateContentHash(missing.artifacts);
check("a missing artifact fails", !compareManifests(base, missing).ok);
const aggregateChanged = manifest({ contentHash: "0".repeat(64) });
check("a different aggregate content hash fails", !compareManifests(base, aggregateChanged).ok);

// ── the scripts carry the acceptance surface ───────────────────────────────
const releaseSource = fs.readFileSync(path.join(extRoot, "scripts", "releaseManifest.mjs"), "utf8");
for (const token of [
  "schemaVersion: 2",
  "commit:",
  "toolchain:",
  "buildCommand:",
  "inputs,",
  "contentHash:",
  "repackedSha256",
  "wasmBindgen",
  "wasmOpt",
]) {
  check(`releaseManifest.mjs names ${token}`, releaseSource.includes(token));
}
check(
  "releaseManifest.mjs has no timestamp",
  !/\bnew Date\b|\bgeneratedAt\b|\bDate\.now\b/.test(releaseSource)
);
const verifySource = fs.readFileSync(
  path.join(extRoot, "scripts", "verifyReproducibleBuild.mjs"),
  "utf8"
);
for (const token of ["--a", "--b", "--check", "--allow-dirty", "--vsix", "--repack", "contentHash", "repackedSha256"]) {
  check(`verifyReproducibleBuild.mjs names ${token}`, verifySource.includes(token));
}

fs.rmSync(tmp, { recursive: true, force: true });
if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nreproducible-manifest checks passed");
