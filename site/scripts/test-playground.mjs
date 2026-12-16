// End-to-end gate for /playground/: a local static server over dist/, a real
// Chrome/Edge through playwright-core (the same pattern as test-a11y.mjs), and
// checks that the page renders the embedded sample, downloads a %PDF, reports
// diagnostics, rejects invalid input explicitly and never touches another
// origin. It also asserts that only /playground/ loads the wasm.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import url from "node:url";
import { chromium } from "playwright-core";
import { basePath } from "../src/data/site.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const distRoot = path.join(siteRoot, "dist");

if (!fs.existsSync(distRoot)) {
  console.error("test-playground: site/dist does not exist; run `npm run build` first");
  process.exit(1);
}

const routePath = `${basePath === "/" ? "" : basePath}/playground/`;
const homePath = `${basePath === "/" ? "" : basePath}/`;

const mime = new Map([
  [".html", "text/html; charset=utf-8"],
  [".css", "text/css; charset=utf-8"],
  [".js", "text/javascript; charset=utf-8"],
  [".mjs", "text/javascript; charset=utf-8"],
  [".json", "application/json; charset=utf-8"],
  [".svg", "image/svg+xml"],
  [".png", "image/png"],
  [".jpg", "image/jpeg"],
  [".jpeg", "image/jpeg"],
  [".webp", "image/webp"],
  [".woff", "font/woff"],
  [".woff2", "font/woff2"],
  [".wasm", "application/wasm"],
  [".xml", "application/xml; charset=utf-8"],
  [".txt", "text/plain; charset=utf-8"],
  [".ico", "image/x-icon"],
]);

function stripBase(pathname) {
  if (basePath === "/") return pathname;
  if (pathname === basePath) return "/";
  if (pathname.startsWith(`${basePath}/`)) return pathname.slice(basePath.length);
  return null;
}

function resolveFile(pathname) {
  const clean = decodeURIComponent(pathname);
  const relative = clean.replace(/^\/+/, "");
  const candidates = clean.endsWith("/")
    ? [path.posix.join(relative, "index.html")]
    : [relative, `${relative}.html`, path.posix.join(relative, "index.html")];
  for (const candidate of candidates) {
    const absolute = path.resolve(distRoot, candidate);
    if (absolute.startsWith(distRoot) && fs.existsSync(absolute) && fs.statSync(absolute).isFile()) {
      return absolute;
    }
  }
  return null;
}

const server = http.createServer((request, response) => {
  const requestUrl = new URL(request.url ?? "/", "http://127.0.0.1");
  const stripped = stripBase(requestUrl.pathname);
  if (stripped === null) {
    response.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
    response.end("not found");
    return;
  }
  const file = resolveFile(stripped);
  if (!file) {
    const notFound = path.join(distRoot, "404.html");
    if (fs.existsSync(notFound)) {
      response.writeHead(404, { "Content-Type": "text/html; charset=utf-8" });
      response.end(fs.readFileSync(notFound));
    } else {
      response.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
      response.end("not found");
    }
    return;
  }
  response.writeHead(200, {
    "Content-Type": mime.get(path.extname(file).toLowerCase()) ?? "application/octet-stream",
    "Cache-Control": "no-store",
  });
  response.end(fs.readFileSync(file));
});

const port = await new Promise((resolve, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", () => resolve(server.address().port));
});

const baseUrl = `http://127.0.0.1:${port}`;

const executableCandidates = [
  process.env.PLAYGROUND_EXECUTABLE,
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].filter(Boolean);

async function launchBrowser() {
  const attempts = [];
  if (process.env.PLAYGROUND_CHANNEL) attempts.push({ channel: process.env.PLAYGROUND_CHANNEL });
  attempts.push({ channel: "chrome" }, { channel: "msedge" });
  for (const executablePath of executableCandidates) {
    if (fs.existsSync(executablePath)) attempts.push({ executablePath });
  }
  const failures = [];
  for (const options of attempts) {
    try {
      return await chromium.launch({ headless: true, ...options });
    } catch (error) {
      failures.push(`${options.channel ?? options.executablePath}: ${error.message.split("\n")[0]}`);
    }
  }
  throw new Error(`no usable Chromium browser found:\n  ${failures.join("\n  ")}`);
}

function walk(directory, result = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(absolute, result);
    else if (entry.isFile()) result.push(absolute);
  }
  return result;
}

const failures = [];
let checks = 0;

function check(name, condition, detail = "") {
  checks += 1;
  if (condition) {
    console.log(`  ok  ${name}`);
  } else {
    const message = detail ? `${name}: ${detail}` : name;
    failures.push(message);
    console.error(`FAIL  ${message}`);
  }
}

let browser;
let serverClosed = false;
let playgroundRequestCount = 0;
let playgroundExternalCount = 0;
let playgroundWasmCount = 0;
let pdfBytes = Buffer.alloc(0);

try {
  // Static assertion: no page other than /playground/ loads the runtime. Docs
  // pages legitimately mention `rpt-runtime.wasm` in prose and code blocks; the
  // check looks at resource attributes (src/href), not at text.
  const runtimeReferrers = [];
  for (const file of walk(distRoot).filter((absolute) => absolute.endsWith(".html"))) {
    const relative = path.relative(distRoot, file).split(path.sep).join("/");
    if (relative === "playground/index.html") continue;
    const text = fs.readFileSync(file, "utf8");
    const targets = [
      ...text.matchAll(/\b(?:src|href)\s*=\s*"([^"]*)"/gi),
      ...text.matchAll(/\b(?:src|href)\s*=\s*'([^']*)'/gi),
    ].map((match) => match[1]);
    if (
      targets.some(
        (target) =>
          target.includes("playground/runtime/") || target.includes("rpt-runtime.wasm")
      )
    ) {
      runtimeReferrers.push(relative);
    }
  }
  check("only /playground/ loads the playground runtime", runtimeReferrers.length === 0, runtimeReferrers.join(", "));

  const playgroundHtmlPath = path.join(distRoot, "playground", "index.html");
  const playgroundHtml = fs.readFileSync(playgroundHtmlPath, "utf8");
  check(
    "the sample is embedded (no preset fetch)",
    playgroundHtml.includes('id="playground-preset"') &&
      playgroundHtml.includes("samples/periods/report.rpts")
  );

  const sitemapText = fs
    .readdirSync(distRoot)
    .filter((name) => /^sitemap.*\.xml$/.test(name))
    .map((name) => fs.readFileSync(path.join(distRoot, name), "utf8"))
    .join("\n");
  check("the sitemap lists /playground/", sitemapText.includes("/playground/"));
  check("the playground OG image exists", fs.existsSync(path.join(distRoot, "og", "playground.png")));

  browser = await launchBrowser();
  const context = await browser.newContext({
    acceptDownloads: true,
    viewport: { width: 1280, height: 900 },
  });
  const page = await context.newPage();

  const requests = [];
  const failedRequests = [];
  const pageErrors = [];
  page.on("request", (request) => {
    if (/^https?:/i.test(request.url())) requests.push(request.url());
  });
  page.on("requestfailed", (request) => {
    if (!/^https?:/i.test(request.url())) return;
    failedRequests.push(`${request.url()} (${request.failure()?.errorText ?? "failed"})`);
  });
  page.on("pageerror", (error) => pageErrors.push(error.message));

  const playgroundUrl = new URL(routePath, baseUrl).href;
  await page.goto(playgroundUrl, { waitUntil: "load" });
  await page.waitForFunction(
    () => {
      const state = document.querySelector("#playground")?.getAttribute("data-state");
      return state === "ready" || state === "error" || state === "unavailable";
    },
    null,
    { timeout: 120000 }
  );

  const initialState = await page.getAttribute("#playground", "data-state");
  check("the playground reaches a terminal state", initialState === "ready", `state=${initialState}`);
  if (initialState !== "ready") {
    console.error(`  page error: ${await page.textContent("#playground-error")}`);
  }

  const frame = page.frameLocator("#playground-preview");
  const frameBody = frame.locator("body");
  await frameBody.waitFor({ state: "visible", timeout: 30000 });
  const previewText = await frameBody.innerText();
  check("the preview iframe has content", previewText.trim().length > 0);
  check(
    "the preview contains the sample rows",
    previewText.includes("Quarter") && previewText.includes("Month"),
    previewText.slice(0, 120)
  );
  const pageCount = await frame.locator(".rs-page").count();
  check("the preview contains a page sheet", pageCount >= 1, `pages=${pageCount}`);

  const counts = (await page.textContent("#playground-diagnostic-counts")) ?? "";
  check(
    "the diagnostics panel renders",
    counts.length > 0 && (counts.includes("No diagnostics") || counts.includes("0 error")),
    counts
  );
  const summaryText = (await page.textContent("#playground-summary")) ?? "";
  check(
    "the summary reports the sample",
    summaryText.includes("samples/periods/report.rpts") && summaryText.includes("schemaVersion 2"),
    summaryText
  );

  const downloadPromise = page.waitForEvent("download", { timeout: 30000 });
  await page.click("#playground-pdf");
  const download = await downloadPromise;
  const pdfPath = await download.path();
  pdfBytes = pdfPath ? fs.readFileSync(pdfPath) : Buffer.alloc(0);
  check(
    "the PDF download starts with %PDF",
    pdfBytes.subarray(0, 5).toString("latin1") === "%PDF-",
    pdfBytes.subarray(0, 5).toString("latin1")
  );
  check("the PDF download has content", pdfBytes.length > 1000, `${pdfBytes.length} B`);
  check(
    "the PDF download is named after the template",
    download.suggestedFilename().endsWith(".pdf"),
    download.suggestedFilename()
  );

  // Invalid JSON: an explicit error, not a blank preview.
  await page.setInputFiles("#playground-rpts", {
    name: "broken.rpts",
    mimeType: "application/json",
    buffer: Buffer.from('{ "schemaVersion": "2", ', "utf8"),
  });
  await page.waitForFunction(
    () => document.querySelector("#playground-error")?.textContent?.includes("not valid JSON"),
    null,
    { timeout: 15000 }
  );
  const invalidJsonError = (await page.textContent("#playground-error")) ?? "";
  check("invalid JSON shows an explicit error", invalidJsonError.includes("not valid JSON"), invalidJsonError);
  const invalidJsonDiagnostics = (await page.textContent("#playground-diagnostic-list")) ?? "";
  check(
    "invalid JSON adds a diagnostics entry",
    invalidJsonDiagnostics.includes("playground.invalid-json"),
    invalidJsonDiagnostics.slice(0, 120)
  );

  // Invalid IR: valid JSON, no schemaVersion/document.
  await page.setInputFiles("#playground-rpts", {
    name: "not-a-template.rpts",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify({ hello: "world" }), "utf8"),
  });
  await page.waitForFunction(
    () => document.querySelector("#playground-error")?.textContent?.includes("not a .rpts template"),
    null,
    { timeout: 15000 }
  );
  const invalidIrError = (await page.textContent("#playground-error")) ?? "";
  check("invalid IR shows an explicit error", invalidIrError.includes("not a .rpts template"), invalidIrError);

  // Unsupported schema version: explicit, lists what the runtime accepts.
  await page.setInputFiles("#playground-rpts", {
    name: "future.rpts",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        schemaVersion: "99",
        document: { id: "root", kind: "section", children: [] },
      }),
      "utf8"
    ),
  });
  await page.waitForFunction(
    () => document.querySelector("#playground-error")?.textContent?.includes("Unsupported .rpts schemaVersion"),
    null,
    { timeout: 15000 }
  );
  const unsupportedError = (await page.textContent("#playground-error")) ?? "";
  check(
    "an unsupported version names the supported versions",
    unsupportedError.includes("0, 1, 2"),
    unsupportedError
  );

  // Missing asset: the runtime reports image.asset; the page shows it.
  await page.setInputFiles("#playground-rpts", {
    name: "missing-asset.rpts",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        schemaVersion: "2",
        layout: "flow",
        meta: { name: "Missing asset" },
        pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
        fields: [],
        document: {
          id: "root",
          kind: "section",
          children: [
            { id: "logo", kind: "image", image: { source: "assets/missing.png" } },
          ],
        },
      }),
      "utf8"
    ),
  });
  await page.waitForFunction(
    () => document.querySelector("#playground-diagnostic-list")?.textContent?.includes("image.asset"),
    null,
    { timeout: 15000 }
  );
  const assetDiagnostics = (await page.textContent("#playground-diagnostic-list")) ?? "";
  check("a missing asset is a structured diagnostic", assetDiagnostics.includes("image.asset"), assetDiagnostics.slice(0, 160));
  const assetError = (await page.textContent("#playground-error")) ?? "";
  check("a missing asset shows an explicit error", assetError.includes("Render failed"), assetError);

  // Back to the embedded sample: the page recovers.
  await page.click("#playground-reset");
  await page.waitForFunction(
    () => document.querySelector("#playground")?.getAttribute("data-state") === "ready",
    null,
    { timeout: 30000 }
  );
  check(
    "the reset button returns to the sample",
    (await page.getAttribute("#playground", "data-state")) === "ready"
  );

  // Network: only this origin, and the wasm is loaded here.
  const external = requests.filter((requestUrl) => new URL(requestUrl).origin !== baseUrl);
  check("zero external requests on /playground/", external.length === 0, external.slice(0, 5).join(", "));
  const wasmRequests = requests.filter((requestUrl) =>
    requestUrl.endsWith("/playground/runtime/rpt-runtime.wasm")
  );
  check("the playground loads its wasm from this origin", wasmRequests.length >= 1, `${wasmRequests.length} request(s)`);
  const glueRequests = requests.filter((requestUrl) =>
    requestUrl.endsWith("/playground/runtime/index.js")
  );
  check("the playground imports the runtime glue", glueRequests.length >= 1, `${glueRequests.length} request(s)`);
  check("no failed requests on /playground/", failedRequests.length === 0, failedRequests.slice(0, 5).join(", "));

  playgroundRequestCount = requests.length;
  playgroundExternalCount = external.length;
  playgroundWasmCount = wasmRequests.length;

  // The wasm is not loaded on any other page.
  requests.length = 0;
  failedRequests.length = 0;
  await page.goto(new URL(homePath, baseUrl).href, { waitUntil: "load" });
  await page.waitForTimeout(500);
  const otherRuntimeRequests = requests.filter(
    (requestUrl) => requestUrl.endsWith(".wasm") || requestUrl.includes("/playground/runtime/")
  );
  check(
    "the landing page does not load the playground runtime",
    otherRuntimeRequests.length === 0,
    otherRuntimeRequests.slice(0, 5).join(", ")
  );
  const otherExternal = requests.filter((requestUrl) => new URL(requestUrl).origin !== baseUrl);
  check("zero external requests on the landing page", otherExternal.length === 0, otherExternal.slice(0, 5).join(", "));

  check("no uncaught page errors", pageErrors.length === 0, pageErrors.slice(0, 3).join(" | "));
} catch (error) {
  failures.push(error instanceof Error ? error.message : String(error));
} finally {
  await browser?.close();
  if (!serverClosed) {
    await new Promise((resolve) => server.close(resolve));
    serverClosed = true;
  }
}

if (failures.length > 0) {
  console.error(`\ntest-playground: ${failures.length} problem(s)`);
  for (const failure of failures) console.error(`  - ${failure}`);
  process.exit(1);
}

console.log(`\ntest-playground: ${checks} check(s) passed (same-origin only, %PDF download, diagnostics)`);
console.log(
  `  /playground/: ${playgroundRequestCount} same-origin request(s), ${playgroundExternalCount} external; ` +
    `wasm ${playgroundWasmCount} request(s); PDF ${pdfBytes.length} B`
);
