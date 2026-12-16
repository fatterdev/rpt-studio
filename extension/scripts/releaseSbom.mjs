// PR8: CycloneDX SBOM for the release.
//
// Rust: `cargo cyclonedx` (one BOM per workspace crate, CycloneDX 1.5 JSON).
// npm: `npm sbom --sbom-format cyclonedx --package-lock-only` for the
// extension and the runtime package. The npm BOMs include the full lockfile
// graph: the shipped webview bundles are built from `devDependencies`
// (React, Paged.js, esbuild), so omitting them would describe a package that
// does not exist. The production-only audit gate stays separate
// (`npm audit --omit=dev`). The generated files are release artifacts, never
// committed.
//
// Usage:
//   node scripts/releaseSbom.mjs [--out <dir>]
//
// `cargo-cyclonedx` is not a repository dependency: install it with
// `cargo binstall cargo-cyclonedx` (or `cargo install --locked
// cargo-cyclonedx`). The release workflow pins 0.5.10.
import { execFileSync, execSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");

const args = process.argv.slice(2);
const outIndex = args.indexOf("--out");
const out = path.resolve(
  outIndex >= 0 && args[outIndex + 1]
    ? args[outIndex + 1]
    : path.join(repoRoot, "release", "sbom")
);

const RUST_SPEC = "1.5";
const OVERRIDE = `rpt-studio-sbom-${process.pid}`;

function run(command, commandArgs, options) {
  return execFileSync(command, commandArgs, {
    encoding: "utf8",
    maxBuffer: 128 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
    ...options,
  });
}

function sha256(text) {
  return crypto.createHash("sha256").update(text).digest("hex");
}

// The BOM's `bom-ref` carries the absolute workspace path; normalize it so the
// artifact does not leak the builder's home directory.
function normalizeRustBom(text) {
  const escaped = repoRoot.replace(/\\/g, "/");
  return text
    .split(`path+file:///${escaped}`)
    .join("path+file:///<workspace>")
    .split(`path+file:///${escaped.toLowerCase()}`)
    .join("path+file:///<workspace>");
}

function write(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
  return {
    path: path.relative(repoRoot, file).split(path.sep).join("/"),
    bytes: Buffer.byteLength(text),
    sha256: sha256(text),
  };
}

function rustBoms() {
  try {
    run("cargo", ["cyclonedx", "--version"]);
  } catch {
    throw new Error(
      "cargo-cyclonedx is not installed; run `cargo binstall cargo-cyclonedx` " +
        "(or `cargo install --locked cargo-cyclonedx`)"
    );
  }
  const metadata = JSON.parse(
    run("cargo", ["metadata", "--format-version", "1", "--locked"], {
      cwd: repoRoot,
    })
  );
  const members = new Map(
    metadata.workspace_members.map((id) => [
      id,
      metadata.packages.find((pkg) => pkg.id === id),
    ])
  );
  const generated = [];
  try {
    run(
      "cargo",
      [
        "cyclonedx",
        "--manifest-path",
        path.join(repoRoot, "Cargo.toml"),
        "--format",
        "json",
        "--spec-version",
        RUST_SPEC,
        "--override-filename",
        OVERRIDE,
      ],
      { cwd: repoRoot }
    );
    const rows = [];
    for (const pkg of members.values()) {
      const manifest = path.resolve(pkg.manifest_path);
      const file = path.join(path.dirname(manifest), `${OVERRIDE}.json`);
      if (!fs.existsSync(file)) {
        throw new Error(
          `cargo cyclonedx did not write ${file}; check the workspace members`
        );
      }
      generated.push(file);
      const text = normalizeRustBom(fs.readFileSync(file, "utf8"));
      const target = path.join(out, "rust", `${pkg.name}.cdx.json`);
      rows.push({ name: pkg.name, version: pkg.version, ...write(target, text) });
    }
    return rows.sort((left, right) => left.name.localeCompare(right.name));
  } finally {
    for (const file of generated) {
      fs.rmSync(file, { force: true });
    }
  }
}

function npmBom(name, cwd) {
  // A constant command string: the shell is needed for `npm.cmd` on Windows,
  // and no user input reaches it.
  const stdout = execSync(
    "npm sbom --sbom-format cyclonedx --package-lock-only",
    {
      cwd,
      encoding: "utf8",
      maxBuffer: 128 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    }
  );
  // npm may prepend warnings to stdout on some versions; the BOM starts at the
  // first `{`.
  const start = stdout.indexOf("{");
  if (start < 0) {
    throw new Error(`npm sbom in ${cwd} did not print a JSON BOM`);
  }
  const text = `${stdout.slice(start).trim()}\n`;
  const pkg = JSON.parse(fs.readFileSync(path.join(cwd, "package.json"), "utf8"));
  return {
    name,
    version: pkg.version,
    ...write(path.join(out, `${name}.cdx.json`), text),
  };
}

fs.mkdirSync(path.join(out, "rust"), { recursive: true });
const rust = rustBoms();
const npm = [
  npmBom("npm-extension", extRoot),
  npmBom("npm-runtime", path.join(extRoot, "runtime")),
];

const inventory = {
  schemaVersion: 1,
  generatedBy: "extension/scripts/releaseSbom.mjs",
  format: "CycloneDX JSON",
  specVersion: RUST_SPEC,
  generators: {
    rust: "cargo cyclonedx --format json --spec-version 1.5",
    npm: "npm sbom --sbom-format cyclonedx --package-lock-only",
  },
  rust,
  npm,
};
write(path.join(out, "sbom-manifest.json"), `${JSON.stringify(inventory, null, 2)}\n`);
write(
  path.join(out, "README.txt"),
  [
    "rpt-studio release SBOM",
    "",
    "Rust:  cargo cyclonedx --format json --spec-version 1.5 (one BOM per workspace crate)",
    "npm:   npm sbom --sbom-format cyclonedx --package-lock-only (full lockfile graph; the shipped bundles are built from devDependencies)",
    "",
    `Rust BOMs: ${rust.length}`,
    `npm BOMs:  ${npm.length}`,
    "",
    "The generated files are release artifacts; they are not committed.",
    "The Rust bom-ref path is normalized to path+file:///<workspace> so the",
    "builder's home directory is not embedded.",
    "",
  ].join("\n")
);

console.log(
  `releaseSbom: wrote ${path.relative(repoRoot, out)} ` +
    `(${rust.length} Rust, ${npm.length} npm BOMs)`
);
