// D020 / WP38: the generated static site index works in a real browser — the
// report links resolve and navigate to the per-report sample pages.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";
import esbuild from "esbuild";
import puppeteer from "puppeteer";

const require = createRequire(import.meta.url);

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-site-"));

const bundlePath = path.join(tmp, "buildAll.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "buildAll.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundlePath,
  logLevel: "silent",
});
const { siteIndex } = require(bundlePath);

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const site = path.join(tmp, "site");
fs.mkdirSync(path.join(site, "orders"), { recursive: true });
fs.mkdirSync(path.join(site, "invoices"), { recursive: true });
fs.writeFileSync(
  path.join(site, "index.html"),
  siteIndex([
    { outputId: "orders", title: "Orders", pdf: "orders.pdf" },
    { outputId: "invoices", title: "Invoices" },
  ])
);
fs.writeFileSync(
  path.join(site, "orders", "index.html"),
  "<!doctype html><title>Orders sample</title><h1>Orders sample</h1>"
);
fs.writeFileSync(
  path.join(site, "invoices", "index.html"),
  "<!doctype html><title>Invoices sample</title><h1>Invoices sample</h1>"
);

const server = http.createServer((req, res) => {
  const pathname = decodeURIComponent((req.url ?? "/").split("?")[0]);
  const file = pathname === "/" ? path.join(site, "index.html") : path.join(site, pathname);
  if (!file.startsWith(site) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader(
    "Content-Type",
    file.endsWith(".html") ? "text/html" : file.endsWith(".pdf") ? "application/pdf" : "text/plain"
  );
  res.end(fs.readFileSync(file));
});
await new Promise((resolve) => server.listen(0, resolve));
const port = server.address().port;

const browser = await puppeteer.launch({
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const page = await browser.newPage();
await page.goto(`http://localhost:${port}/`, { waitUntil: "networkidle0" });

const links = await page.evaluate(() =>
  [...document.querySelectorAll("a")].map((a) => ({ href: a.getAttribute("href"), text: a.textContent }))
);
check("the site index lists both reports", links.length === 3, JSON.stringify(links));
check("the orders link", links.some((link) => link.href === "orders/index.html" && link.text === "Orders"));
check("the invoices link", links.some((link) => link.href === "invoices/index.html"));
check("the PDF link", links.some((link) => link.href === "orders/orders.pdf" && link.text === "PDF"));

await Promise.all([page.waitForNavigation({ waitUntil: "networkidle0" }), page.click('a[href="orders/index.html"]')]);
check("clicking a report opens its sample", page.url().endsWith("/orders/index.html"));
check(
  "the sample page is the report's",
  (await page.evaluate(() => document.querySelector("h1")?.textContent)) === "Orders sample"
);
await page.goBack({ waitUntil: "networkidle0" });
check("back returns to the index", (await page.title()) === "Reports");

await browser.close();
await new Promise((resolve) => server.close(resolve));
fs.rmSync(tmp, { recursive: true, force: true });

if (failures > 0) {
  console.error(`\n${failures} check(s) FAILED`);
  process.exit(1);
}
console.log("\nBUILD SITE E2E GREEN");
