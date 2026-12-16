// PR7/PR12: deterministic release manifest. Records the commit, the toolchain
// versions, the build command and the hashes of every shipped build artifact.
// Run after `npm run package`; the release workflow uploads the JSON next to
// the VSIX and the SBOM.
//
// PR12 additions (schemaVersion 2):
// - `inputs`: sha256 of the lockfiles and `rust-toolchain.toml`;
// - `toolchain`: rustc host, wasm-bindgen and wasm-opt versions;
// - per-artifact `contentHash` (the raw sha256 for a file, the timestamp-free
//   entry hash for the VSIX) and `repackedSha256` for the VSIX;
// - an aggregate `contentHash` over the sorted artifact rows.
//
// The manifest has no timestamp: two clean builds of the same commit produce
// the same JSON except for the VSIX raw `sha256`, which the comparison ignores
// (see `scripts/verifyReproducibleBuild.mjs`).
import { execFileSync, execSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import {
  contentHashOfEntries,
  readZipEntries,
  repackedSha256,
} from "./lib/vsixContent.mjs";
import { aggregateContentHash } from "./lib/manifestCompare.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");

const args = process.argv.slice(2);
const opt = (name, fallback = null) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const out = path.resolve(opt("--out", path.join(repoRoot, "release-manifest.json")));
const licenses = opt("--licenses");
const tag = opt("--tag");

function run(cmd, cmdArgs, cwd = repoRoot) {
  try {
    // npm is a .cmd shim on Windows; execFile cannot launch it without a
    // shell, and the shell+args form is deprecated. execSync keeps the shell
    // out of the other tools (git/rustc/cargo/wasm-pack are real binaries).
    if (process.platform === "win32" && cmd === "npm") {
      return execSync(`npm ${cmdArgs.join(" ")}`, {
        cwd,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      }).trim();
    }
    return execFileSync(cmd, cmdArgs, {
      cwd,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return null;
  }
}

function sha256File(file) {
  return crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

/** Locale-independent ordering: the manifest must be byte-stable on every host. */
function compareText(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

function artifact(rel) {
  const abs = path.join(repoRoot, rel);
  if (!fs.existsSync(abs)) return null;
  const stat = fs.statSync(abs);
  const normalized = rel.replaceAll("\\", "/");
  const sha256 = sha256File(abs);
  const row = { path: normalized, bytes: stat.size, sha256, contentHash: sha256 };
  if (normalized.endsWith(".vsix")) {
    const entries = readZipEntries(fs.readFileSync(abs));
    row.contentHash = contentHashOfEntries(entries);
    row.entries = entries.length;
    row.repackedSha256 = repackedSha256(abs);
  }
  return row;
}

function walk(dir, rel, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    compareText(a.name, b.name)
  )) {
    const abs = path.join(dir, entry.name);
    const next = `${rel}/${entry.name}`;
    if (entry.isDirectory()) walk(abs, next, acc);
    else if (/\.(js|css|wasm|json)$/.test(entry.name)) acc.push(next);
  }
  return acc;
}

function lockVersion(name) {
  try {
    const text = fs.readFileSync(path.join(repoRoot, "Cargo.lock"), "utf8");
    const match = text.match(
      new RegExp(`\\[\\[package\\]\\]\\r?\\nname = "${name}"\\r?\\nversion = "([^"]+)"`)
    );
    return match ? match[1] : null;
  } catch {
    return null;
  }
}

function packageVersion(file) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8")).version ?? null;
  } catch {
    return null;
  }
}

function rustcHost() {
  const verbose = run("rustc", ["-vV"]);
  const match = verbose?.match(/^host: (.+)$/m);
  return match ? match[1].trim() : null;
}

function inputHash(rel) {
  const abs = path.join(repoRoot, rel);
  return fs.existsSync(abs) ? sha256File(abs) : null;
}

const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
const vsix = fs
  .readdirSync(extRoot)
  .filter((name) => /^rpt-studio-.*\.vsix$/.test(name))
  .sort()
  .at(-1);
if (!vsix) {
  console.error("releaseManifest: no extension/rpt-studio-*.vsix found; run `npm run package` first");
  process.exit(1);
}

const webview = walk(path.join(extRoot, "webview", "dist"), "extension/webview/dist");
const candidates = [
  `extension/${vsix}`,
  "extension/vendor/rpt-import/rpt-import_bg.wasm",
  "extension/vendor/rpt-export/rpt-export_bg.wasm",
  "extension/vendor/rpt-runtime/rpt-runtime_bg.wasm",
  "extension/runtime/dist/rpt-runtime.wasm",
  "extension/runtime/dist/index.js",
  "extension/runtime/dist/pageTokens.js",
  "extension/dist/extension.js",
  "extension/dist/mcp-server.cjs",
  "extension/dist/ir-schema-v2.json",
  ...webview,
  ...(licenses ? [path.relative(repoRoot, path.resolve(licenses)).replaceAll("\\", "/")] : []),
];

const artifacts = candidates
  .map(artifact)
  .filter(Boolean)
  .sort((a, b) => compareText(a.path, b.path));
const missing = candidates.filter((rel) => !artifacts.some((a) => a.path === rel.replaceAll("\\", "/")));
if (missing.length > 0) {
  console.error(`releaseManifest: missing artifacts: ${missing.join(", ")}`);
  process.exit(1);
}

const inputs = Object.fromEntries(
  [
    "Cargo.lock",
    "rust-toolchain.toml",
    "extension/package-lock.json",
    "extension/runtime/package-lock.json",
  ]
    .map((rel) => [rel, inputHash(rel)])
    .filter(([, hash]) => hash !== null)
    .sort(([left], [right]) => compareText(left, right))
);

const manifest = {
  schemaVersion: 2,
  generatedBy: "extension/scripts/releaseManifest.mjs",
  project: "rpt-studio",
  version: pkg.version,
  tag: tag ?? run("git", ["describe", "--tags", "--exact-match"]),
  commit: run("git", ["rev-parse", "HEAD"]),
  describe: run("git", ["describe", "--tags", "--always", "--dirty"]),
  dirty: (run("git", ["status", "--porcelain"]) ?? "") !== "",
  platform: `${process.platform}-${process.arch}`,
  toolchain: {
    rustc: run("rustc", ["--version"]),
    rustcHost: rustcHost(),
    cargo: run("cargo", ["--version"]),
    node: process.version,
    npm: run("npm", ["--version"]),
    wasmPack: run("wasm-pack", ["--version"]),
    wasmBindgen: lockVersion("wasm-bindgen"),
    wasmOpt: packageVersion(path.join(extRoot, "node_modules", "wasm-opt", "package.json")),
  },
  buildCommand:
    "npm run bootstrap && npm run build:wasm && npm run build:wasm:web && " +
    "npm run compile && npm test && npm run package && npm run test:budget",
  inputs,
  artifacts,
  contentHash: aggregateContentHash(artifacts),
};

fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(
  `releaseManifest: wrote ${path.relative(repoRoot, out)} ` +
    `(${artifacts.length} artifacts, contentHash ${manifest.contentHash})`
);
