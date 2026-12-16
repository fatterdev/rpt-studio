// PR7: the local `npm test` is the full suite. CI splits it into `test:ci`
// (everything except the real-browser checks) and `test:browser` (the
// Chromium E2E + axe jobs that need a display/browser install). This script
// keeps the split aligned: the union of the two CI lists must equal the full
// suite, so a new test cannot silently stay out of CI.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const pkg = JSON.parse(fs.readFileSync(path.join(here, "..", "package.json"), "utf8"));

const SELF = "node scripts/test-suiteParity.mjs";

/** Split a package script into its `node <file>` commands. */
function commands(script) {
  if (typeof script !== "string" || script.trim() === "") return [];
  return script
    .split(" && ")
    .map((part) => part.trim())
    .filter((part) => part.startsWith("node "));
}

const full = commands(pkg.scripts?.test);
const ci = commands(pkg.scripts?.["test:ci"]).filter((cmd) => cmd !== SELF);
const browser = commands(pkg.scripts?.["test:browser"]);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const fullSet = new Set(full);
const union = new Set([...ci, ...browser]);
const missing = [...fullSet].filter((cmd) => !union.has(cmd));
const extra = [...union].filter((cmd) => !fullSet.has(cmd));
const duplicated = full.filter((cmd, index) => full.indexOf(cmd) !== index);

check("test:ci and test:browser are defined", ci.length > 0 && browser.length > 0);
check("the split covers every npm test command", missing.length === 0, missing.join(", "));
check("the split adds no command outside npm test", extra.length === 0, extra.join(", "));
check("npm test has no duplicate command", duplicated.length === 0, duplicated.join(", "));
check(
  "test:browser carries the real-browser checks",
  browser.length === 5 &&
    browser.every((cmd) =>
      [
        "test-canvasBrowser.mjs",
        "test-buildSiteBrowser.mjs",
        "test-previewBrowser.mjs",
        "test-webviewA11y.mjs",
        "test-keyboardJourney.mjs",
      ].some((file) => cmd.endsWith(file)),
    ),
);

if (failed > 0) process.exit(1);
