// Private-content gate over the built site. It scans dist/ for three things:
//
//   1. private files or directories (deny list, customer report folders, deck/)
//   2. links that point at a private path (href/src/action/poster/url(...)),
//      including links into the GitHub repo (…/blob/main/docs/EXECUTIVE-PLAN.md)
//   3. content signatures that must never ship (public-paths.txt/opencode.jsonc
//      bodies, customer report names)
//
// Prose mentions of internal planning documents are deliberately NOT failures:
// docs/README.md states that EXECUTIVE-PLAN.md, UX-ROADMAP.md, REWRITE-PLAN.md,
// docs/production/ and AGENTS.md are referenced by name but not published. The
// gate fails on the files and the links, not on the names in a sentence.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import { basePath } from "../src/data/site.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const distRoot = path.join(siteRoot, "dist");

if (!fs.existsSync(distRoot)) {
  console.error("check-private: site/dist does not exist; run `npm run build` first");
  process.exit(1);
}

/** Files that must never be published, whatever the link or copy that made them. */
const PRIVATE_FILES = [
  "AGENTS.md",
  "public-paths.txt",
  "opencode.jsonc",
  "docs/EXECUTIVE-PLAN.md",
  "docs/HANDOFF.md",
  "docs/REPO-WORKFLOW.md",
  "docs/TODO.md",
  "docs/UX-ROADMAP.md",
  "docs/REWRITE-PLAN.md",
];

/** Directory prefixes that stay private. */
const PRIVATE_DIRS = ["docs/production", "deck"];

/** Customer/proprietary report names: never a path, never a mention. */
const CUSTOMER_MARKERS = [/ReportAttocessionecredito/i, /ReportAutoSostitutiva/i];

/** Body signatures of the private repository files. */
const CONTENT_SIGNATURES = [
  { pattern: /Public export allowlist/i, what: "public-paths.txt body" },
  { pattern: /opencode\.ai\/config\.json/i, what: "opencode.jsonc body" },
];

const TEXT_EXTENSIONS = new Set([
  ".html",
  ".htm",
  ".css",
  ".js",
  ".mjs",
  ".json",
  ".md",
  ".txt",
  ".xml",
  ".svg",
  ".map",
]);

function walk(directory, result = []) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(absolute, result);
    else if (entry.isFile()) result.push(absolute);
  }
  return result;
}

function decode(value) {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/** Normalize a URL/path to the repo-relative shape the deny list uses. */
function normalizeTarget(value) {
  let target = decode(value).trim().replace(/\\/g, "/");
  if (!target) return null;
  if (/^(?:data|mailto|tel|javascript):/i.test(target)) return null;
  if (target.startsWith("#")) return null;

  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(target) || target.startsWith("//")) {
    try {
      const parsed = new URL(target.startsWith("//") ? `https:${target}` : target);
      target = `${parsed.pathname}${parsed.search}`;
    } catch {
      return null;
    }
  }

  target = target.split(/[?#]/)[0];
  if (!target) return null;

  let normalized = path.posix.normalize(target).replace(/^\/+/, "");
  // Strip the site base path and the copied-public-files prefix: both map a
  // site URL back onto a repository path.
  const base = basePath === "/" ? "" : basePath.replace(/^\/+|\/+$/g, "");
  if (base && (normalized === base || normalized.startsWith(`${base}/`))) {
    normalized = normalized.slice(base.length).replace(/^\/+/, "");
  }
  if (normalized === "files" || normalized.startsWith("files/")) {
    normalized = normalized.slice("files".length).replace(/^\/+/, "");
  }
  return normalized;
}

/** Why a repo-relative path is private, or null when it is publishable. */
function privateReason(candidate) {
  const normalized = candidate.replace(/^\/+/, "");
  if (!normalized) return null;

  for (const file of PRIVATE_FILES) {
    if (normalized === file || normalized.endsWith(`/${file}`)) return `private file ${file}`;
  }
  for (const dir of PRIVATE_DIRS) {
    if (normalized === dir || normalized.startsWith(`${dir}/`) || normalized.includes(`/${dir}/`)) {
      return `private directory ${dir}/`;
    }
  }
  for (const segment of normalized.split("/")) {
    if (/^Report[A-Za-z0-9]/.test(segment)) return "customer report path";
  }
  return null;
}

const errors = [];
let files = 0;
let links = 0;
let texts = 0;

for (const absolute of walk(distRoot)) {
  const relative = path.relative(distRoot, absolute).split(path.sep).join("/");
  files += 1;

  const fileReason = privateReason(relative);
  if (fileReason) errors.push(`private file in dist: ${relative} (${fileReason})`);

  const extension = path.extname(relative).toLowerCase();
  if (!TEXT_EXTENSIONS.has(extension)) continue;

  const text = fs.readFileSync(absolute, "utf8");
  texts += 1;

  for (const marker of CUSTOMER_MARKERS) {
    if (marker.test(text)) {
      errors.push(`${relative}: customer marker ${marker} found in the published output`);
    }
  }
  for (const signature of CONTENT_SIGNATURES) {
    if (signature.pattern.test(text)) {
      errors.push(`${relative}: ${signature.what} found in the published output`);
    }
  }

  if (extension !== ".html" && extension !== ".htm" && extension !== ".css") continue;

  const targets = [];
  for (const match of text.matchAll(/\b(href|src|action|formaction|poster|data-src)\s*=\s*"([^"]*)"/gi)) {
    targets.push(match[2].replace(/&amp;/g, "&"));
  }
  for (const match of text.matchAll(/\b(href|src|action|formaction|poster|data-src)\s*=\s*'([^']*)'/gi)) {
    targets.push(match[2].replace(/&amp;/g, "&"));
  }
  for (const match of text.matchAll(/url\(\s*['"]?([^'")]+)['"]?\s*\)/gi)) {
    targets.push(match[1]);
  }

  for (const raw of targets) {
    const normalized = normalizeTarget(raw);
    if (!normalized) continue;
    links += 1;
    const reason = privateReason(normalized);
    if (reason) errors.push(`${relative}: link points at a private path: ${raw} (${reason})`);
  }
}

if (errors.length > 0) {
  console.error(`check-private: ${errors.length} problem(s)`);
  for (const error of [...new Set(errors)].slice(0, 100)) console.error(`  - ${error}`);
  process.exit(1);
}

console.log(
  `check-private: ${files} file(s), ${links} link target(s), ${texts} text file(s) clean ` +
    `(no private paths, links, allowlist/config bodies or customer markers)`
);
