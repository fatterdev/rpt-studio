// PR8 — webview CSP and no-eval audit.
//
// The four panels share one shell (`src/webviewHtml.ts`). This test builds the
// exact HTML for each panel and inspects it: strict CSP, no remote origin, no
// inline script, no event-handler attributes, and `wasm-unsafe-eval` only on
// the two wasm hosts (designer, preview). It also scans the webview sources
// (and the built bundles when present) for unsafe sinks.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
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

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-webview-security-"));
const bundle = path.join(tmp, "webviewHtml.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "webviewHtml.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const { panelCsp, panelHtml } = await import(url.pathToFileURL(bundle).href);

const CSP_SOURCE = "vscode-webview://rpt-studio-test";
const panels = [
  { id: "designer", wasm: true, title: "Designer", script: "designer.js", style: "designer.css" },
  { id: "preview", wasm: true, title: "Preview", script: "preview.js", style: "preview.css" },
  { id: "losses", wasm: false, title: "Losses", script: "losses.js", style: "losses.css" },
  { id: "props", wasm: false, title: "Props", script: "props.js", style: "props.css" },
];

const remote = /(?:https?:)?\/\/[A-Za-z0-9]/i;
const withoutCsp = (text) => text.split(CSP_SOURCE).join("");
for (const panel of panels) {
  const html = panelHtml({
    title: panel.title,
    locale: "en",
    cspSource: CSP_SOURCE,
    scriptUri: `${CSP_SOURCE}/${panel.script}`,
    styleUri: `${CSP_SOURCE}/${panel.style}`,
    wasm: panel.wasm,
  });
  const csp = panelCsp(CSP_SOURCE, panel.wasm);

  check(`${panel.id}: default-src 'none'`, csp.includes("default-src 'none'"));
  check(`${panel.id}: connect-src 'none'`, csp.includes("connect-src 'none'"));
  check(`${panel.id}: object-src 'none'`, csp.includes("object-src 'none'"));
  check(
    `${panel.id}: script-src is the webview origin only`,
    csp.includes(`script-src ${CSP_SOURCE}`) && !csp.includes("script-src *")
  );
  check(
    `${panel.id}: wasm-unsafe-eval is ${panel.wasm ? "present" : "absent"}`,
    panel.wasm
      ? csp.includes(`script-src ${CSP_SOURCE} 'wasm-unsafe-eval'`)
      : !csp.includes("wasm-unsafe-eval")
  );
  check(`${panel.id}: no unsafe-eval`, !csp.includes("'unsafe-eval'"));
  check(
    `${panel.id}: no unsafe-inline script`,
    !/script-src[^;]*'unsafe-inline'/.test(csp)
  );
  check(`${panel.id}: no remote origin`, !remote.test(withoutCsp(csp)), csp);
  check(
    `${panel.id}: no remote URL in the document`,
    !remote.test(withoutCsp(html)),
    html.slice(0, 200)
  );
  check(
    `${panel.id}: one local script, no inline script`,
    (html.match(/<script\b/g) ?? []).length === 1 &&
      /<script src="[^"]+"><\/script>/.test(html) &&
      !/<script(?![^>]*\bsrc=)[^>]*>/i.test(html)
  );
  check(
    `${panel.id}: no event-handler attributes`,
    !/\son[a-z]+\s*=/i.test(html),
    html.slice(0, 200)
  );
  check(
    `${panel.id}: no javascript: URL`,
    !/javascript\s*:/i.test(html)
  );
  check(
    `${panel.id}: stylesheet is local`,
    html.includes(`<link rel="stylesheet" href="${CSP_SOURCE}/${panel.style}">`)
  );
}

// ── the panels use the shared shell (no per-panel CSP drift) ─────────────────
const panelSources = [
  "designerPanel.ts",
  "previewPanel.ts",
  "lossesPanel.ts",
  "propsPanel.ts",
];
for (const file of panelSources) {
  const source = fs.readFileSync(path.join(extRoot, "src", file), "utf8");
  check(`${file}: uses panelHtml`, source.includes("panelHtml("));
  check(
    `${file}: does not hand-write a CSP`,
    !source.includes("Content-Security-Policy")
  );
}

// ── unsafe sinks in the webview sources ─────────────────────────────────────
function walk(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walk(full));
    } else if (/\.(ts|tsx)$/.test(entry.name)) {
      out.push(full);
    }
  }
  return out;
}

const UNSAFE = [
  [/\beval\s*\(/, "eval("],
  [/\bnew\s+Function\s*\(/, "new Function("],
  [/\bnew\s+WebSocket\s*\(/, "new WebSocket("],
  [/\bXMLHttpRequest\b/, "XMLHttpRequest"],
  [/\bsendBeacon\s*\(/, "sendBeacon("],
  [/\bimport\s*\(\s*["'`]https?:/, "remote dynamic import"],
  [/\bfetch\s*\(\s*["'`]https?:/, "remote fetch"],
];
for (const file of walk(path.join(extRoot, "webview", "src"))) {
  const source = fs.readFileSync(file, "utf8");
  for (const [pattern, label] of UNSAFE) {
    check(
      `${path.relative(extRoot, file)}: no ${label}`,
      !pattern.test(source)
    );
  }
}

// The runtime client fetches its local wasm asset (`fetch(wasmUri)`), which is
// a same-origin webview resource load, not a network call. Pin that it is the
// only fetch in the webview source.
const runtimeClient = fs.readFileSync(
  path.join(extRoot, "webview", "src", "shared", "runtimeClient.ts"),
  "utf8"
);
check(
  "runtimeClient: the only fetch is the local wasm asset",
  (runtimeClient.match(/\bfetch\s*\(/g) ?? []).length === 1 &&
    /fetch\s*\(\s*wasmUri\s*\)/.test(runtimeClient)
);

// ── built bundles (when the compile step has run) ──────────────────────────
const dist = path.join(extRoot, "webview", "dist");
if (fs.existsSync(dist)) {
  const bundles = fs
    .readdirSync(dist)
    .filter((name) => name.endsWith(".js"))
    .map((name) => path.join(dist, name));
  check("built webview bundles are present", bundles.length > 0, `${bundles.length} files`);
  // Paged.js (bundled into the designer/preview) carries an XHR code path for
  // its own resource loading; `connect-src 'none'` makes it unreachable in the
  // webview. Our own sources are scanned for XHR above.
  const BUNDLE_UNSAFE = UNSAFE.filter(([, label]) => label !== "XMLHttpRequest");
  for (const file of bundles) {
    const source = fs.readFileSync(file, "utf8");
    for (const [pattern, label] of BUNDLE_UNSAFE) {
      check(`${path.basename(file)}: no ${label}`, !pattern.test(source));
    }
  }
} else {
  console.log("  note  webview/dist is absent (run npm run compile for the bundle scan)");
}

// ── the generated runtime sample is the one documented CDN exception ────────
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
  "runtime sample: no remote script (Paged.js is local)",
  remoteScripts.length === 0,
  remoteScripts.join(", ")
);
check(
  "runtime sample: Paged.js is the local polyfill",
  sample.includes('src="${pagedjsUrl}"') &&
    runtimeBundle.includes('"./paged.polyfill.js"')
);
check(
  "runtime sample: the engine import is local",
  sample.includes('import { createRuntime } from "./rpt-runtime.js";')
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nwebview security checks passed");
