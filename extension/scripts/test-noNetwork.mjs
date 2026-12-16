// PR8 — no telemetry, no network from the runtime or the importers.
//
// The engine is a pure WASM interpreter: template + data in, HTML/PDF out.
// This test scans the Rust workspace and the shipped TypeScript surfaces for
// network APIs and dependencies. The one documented exception is the generated
// runtime sample's Paged.js CDN <script> (a sample-level HTML preview choice);
// the engine itself never fetches it.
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

/** Comments are documentation, not calls: strip them before the API scan. */
function stripComments(text) {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:])\/\/.*$/gm, "$1");
}

function walk(dir, pattern) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (["target", "node_modules", "vendor", "dist", ".git"].includes(entry.name)) {
        continue;
      }
      out.push(...walk(full, pattern));
    } else if (pattern.test(entry.name)) {
      out.push(full);
    }
  }
  return out;
}

// ── Rust: no network crate or API ──────────────────────────────────────────
const NETWORK_CRATES = [
  "reqwest",
  "hyper",
  "ureq",
  "curl",
  "isahc",
  "surf",
  "attohttpc",
  "awc",
  "tungstenite",
  "tokio-tungstenite",
  "async-std",
];
const manifestFiles = walk(path.join(repoRoot, "crates"), /^Cargo\.toml$/).concat([
  path.join(repoRoot, "Cargo.toml"),
]);
for (const file of manifestFiles) {
  const text = fs.readFileSync(file, "utf8");
  for (const crate of NETWORK_CRATES) {
    const pattern = new RegExp(`^\\s*${crate}\\s*=`, "m");
    check(
      `${path.relative(repoRoot, file)}: no ${crate} dependency`,
      !pattern.test(text)
    );
  }
}

const NETWORK_APIS = [
  [/\bstd::net\b/, "std::net"],
  [/\btokio::net\b/, "tokio::net"],
  [/\bTcpStream\b/, "TcpStream"],
  [/\bUdpSocket\b/, "UdpSocket"],
  [/\breqwest::/, "reqwest::"],
  [/\bhyper::/, "hyper::"],
  [/\bureq::/, "ureq::"],
  [/\bcurl::/, "curl::"],
  [/\bWebSocket\b/, "WebSocket"],
];
const rustFiles = walk(path.join(repoRoot, "crates"), /\.rs$/);
for (const file of rustFiles) {
  const text = stripComments(fs.readFileSync(file, "utf8"));
  for (const [pattern, label] of NETWORK_APIS) {
    check(
      `${path.relative(repoRoot, file)}: no ${label}`,
      !pattern.test(text)
    );
  }
}
check("Rust sources were scanned", rustFiles.length > 50, `${rustFiles.length} files`);

// ── shipped TypeScript surfaces: no network API ────────────────────────────
const NETWORK_TS = [
  [/\bfetch\s*\(/, "fetch("],
  [/\bXMLHttpRequest\b/, "XMLHttpRequest"],
  [/\bnew\s+WebSocket\b/, "new WebSocket("],
  [/\bsendBeacon\s*\(/, "sendBeacon("],
  [/\bnode:https?\b/, "node:http(s)"],
  [/\bnode:net\b/, "node:net"],
  [/\bnode:dns\b/, "node:dns"],
  [/\bhttps?\.request\s*\(/, "http(s).request("],
];
const surfaces = [
  path.join(extRoot, "runtime", "src"),
  path.join(extRoot, "src", "mcp"),
  path.join(extRoot, "src", "coreWasm.ts"),
  path.join(extRoot, "src", "importers", "wasm.ts"),
  path.join(extRoot, "src", "exporters", "wasm.ts"),
  path.join(extRoot, "src", "reportsetCore.ts"),
  path.join(extRoot, "src", "reportsetNodeFs.ts"),
  path.join(extRoot, "src", "diagnostics.ts"),
  path.join(extRoot, "src", "redaction.ts"),
  path.join(extRoot, "src", "hostLog.ts"),
  path.join(extRoot, "src", "crashReport.ts"),
];
const tsFiles = [];
for (const surface of surfaces) {
  if (fs.statSync(surface).isDirectory()) {
    tsFiles.push(...walk(surface, /\.ts$/));
  } else {
    tsFiles.push(surface);
  }
}
for (const file of tsFiles) {
  const text = stripComments(fs.readFileSync(file, "utf8"));
  for (const [pattern, label] of NETWORK_TS) {
    check(
      `${path.relative(extRoot, file)}: no ${label}`,
      !pattern.test(text)
    );
  }
}
check("runtime/import/MCP sources were scanned", tsFiles.length > 8, `${tsFiles.length} files`);

// The runtime package has no runtime dependency at all: the wasm is the engine.
const runtimePackage = JSON.parse(
  fs.readFileSync(path.join(extRoot, "runtime", "package.json"), "utf8")
);
check(
  "runtime package: no runtime dependencies",
  !runtimePackage.dependencies || Object.keys(runtimePackage.dependencies).length === 0
);

// ── the runtime sample is offline (D020 / WP37) ─────────────────────────────
const runtimeBundle = fs.readFileSync(
  path.join(extRoot, "src", "runtimeBundle.ts"),
  "utf8"
);
const sampleStart = runtimeBundle.indexOf("const SAMPLE_HTML");
const sampleEnd = runtimeBundle.indexOf("const SAMPLE_README");
const sample = runtimeBundle.slice(sampleStart, sampleEnd);
const remoteScripts = [...sample.matchAll(/<script[^>]+src="([^"]+)"/g)]
  .map((match) => match[1])
  .filter((src) => !src.startsWith("${"));
check(
  "runtime sample: no remote script",
  remoteScripts.length === 0,
  remoteScripts.join(", ")
);
check(
  "runtime sample: Paged.js is local",
  sample.includes('src="${pagedjsUrl}"') &&
    runtimeBundle.includes('"./paged.polyfill.js"')
);
check(
  "runtime sample: the engine is imported locally",
  sample.includes('import { createRuntime } from "./rpt-runtime.js";')
);
check(
  "runtime sample README states the engine is network-free",
  /No network calls from the engine/.test(runtimeBundle)
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nno-network checks passed");
