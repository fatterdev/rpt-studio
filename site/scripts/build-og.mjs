// Open Graph images for every route: a 1200x630 PNG rendered from an SVG
// template with sharp. Deterministic: the SVG carries only manifest/site data
// (no dates, no randomness), and the same input renders the same bytes on the
// same font stack. Output: site/public/og/<slug>.png (gitignored), copied into
// dist/ by Astro and indexed by nothing (images are not Pagefind content).
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import sharp from "sharp";
import { translationEntries, translationTitle } from "../src/data/i18n.mjs";
import { items, itemBySlug, sections } from "../src/data/manifest.mjs";
import { site } from "../src/data/site.mjs";
import { OG_SIZE, ogFileFor } from "../src/data/og.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const outputRoot = path.join(siteRoot, "public", "og");

const sectionLabels = new Map(sections.map((section) => [section.id, section.label]));

/** Pages that are not manifest items but still get a card image. */
const extraPages = [
  { slug: "api", section: "Reference", title: "API reference" },
  { slug: "api/schema/ir", section: "Reference", title: "IR schema" },
  { slug: "examples", section: "Product", title: "Examples" },
  { slug: "playground", section: "Product", title: "Playground" },
  { slug: "license", section: "Project", title: "License and notices" },
];

// One card per real translation too: the title is the translated H1, the
// kicker stays the English section label (the sidebar uses the same rule).
const translatedPages = translationEntries().map((entry) => {
  const item = itemBySlug.get(entry.slug);
  return {
    slug: entry.slug,
    locale: entry.locale,
    section: item ? sectionLabels.get(item.section) ?? "Documentation" : "Documentation",
    title: translationTitle(entry) ?? entry.slug,
  };
});

const routes = [
  {
    slug: "",
    section: "Product",
    title: "Design reports without the bands.",
  },
  ...items.map((item) => ({
    slug: item.slug,
    section: sectionLabels.get(item.section) ?? "Documentation",
    title: item.title ?? item.slug,
  })),
  ...translatedPages,
  ...extraPages,
];

const FONT = "'DejaVu Sans', Arial, 'Helvetica Neue', Helvetica, sans-serif";
const COLORS = {
  bg: "#0B1220",
  panel: "#111A2B",
  hairline: "#22304A",
  amber: "#FBBF24",
  amberDeep: "#F59E0B",
  paper: "#F7F5F0",
  muted: "#8FA0BF",
};

function escapeXml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

/**
 * Greedy word wrap with a conservative advance estimate for the sans stack
 * (0.56 em average for the bold title). The title is capped at three lines and
 * a trailing ellipsis, so an overlong manifest title never overflows the card.
 */
function wrap(text, { maxWidth, fontSize, factor, maxLines }) {
  const lines = [];
  let current = "";
  for (const word of text.split(/\s+/)) {
    const candidate = current ? `${current} ${word}` : word;
    if (candidate.length * fontSize * factor <= maxWidth || !current) {
      current = candidate;
    } else {
      lines.push(current);
      current = word;
    }
    if (lines.length === maxLines) break;
  }
  if (current && lines.length < maxLines) lines.push(current);
  if (lines.length === maxLines) {
    const consumed = lines.join(" ");
    if (consumed.length < text.length) {
      lines[maxLines - 1] = `${lines[maxLines - 1].replace(/[\s,.;:]+$/, "")}…`;
    }
  }
  return lines;
}

/** The mark from assets/mark.svg, inlined (no remote asset, no font needed). */
const mark = `<g transform="translate(72,64) scale(0.62)">
  <rect width="128" height="128" rx="30" fill="#141E33"/>
  <rect x="0.75" y="0.75" width="126.5" height="126.5" rx="29.25" fill="none" stroke="#22304A" stroke-width="1.5"/>
  <rect x="34" y="22" width="60" height="84" rx="9" fill="#F7F5F0"/>
  <rect x="45.5" y="40.8" width="36.9" height="11" rx="5.5" fill="${COLORS.amber}"/>
  <rect x="45.5" y="60.7" width="25.4" height="11" rx="5.5" fill="${COLORS.amber}"/>
  <rect x="45.5" y="80.6" width="36.9" height="11" rx="5.5" fill="${COLORS.amber}"/>
</g>`;

function template({ section, title }) {
  const titleLines = wrap(title, {
    maxWidth: 1010,
    fontSize: 58,
    factor: 0.54,
    maxLines: 3,
  });
  const titleStart = titleLines.length === 3 ? 268 : titleLines.length === 2 ? 292 : 318;
  const titleTspans = titleLines
    .map(
      (line, index) =>
        `<tspan x="72" y="${titleStart + index * 72}">${escapeXml(line)}</tspan>`
    )
    .join("");

  return `<svg xmlns="http://www.w3.org/2000/svg" width="${OG_SIZE.width}" height="${OG_SIZE.height}" viewBox="0 0 ${OG_SIZE.width} ${OG_SIZE.height}">
  <rect width="${OG_SIZE.width}" height="${OG_SIZE.height}" fill="${COLORS.bg}"/>
  <rect x="0" y="0" width="${OG_SIZE.width}" height="6" fill="${COLORS.amber}"/>
  <g stroke="${COLORS.panel}" stroke-width="1">
    ${Array.from({ length: 12 }, (_, index) => `<line x1="${72 + index * 96}" y1="180" x2="${72 + index * 96}" y2="500"/>`).join("\n    ")}
  </g>
  ${mark}
  <text x="172" y="106" font-family="${FONT}" font-size="24" font-weight="700" letter-spacing="2.4" fill="${COLORS.amber}">${escapeXml(
    section.toUpperCase()
  )}</text>
  <text x="172" y="140" font-family="${FONT}" font-size="22" fill="${COLORS.muted}">rpt-studio</text>
  <rect x="72" y="${titleStart - 56}" width="88" height="8" rx="4" fill="${COLORS.amberDeep}"/>
  <text font-family="${FONT}" font-size="58" font-weight="700" letter-spacing="-1.2" fill="${COLORS.paper}">${titleTspans}</text>
  <line x1="72" y1="528" x2="${OG_SIZE.width - 72}" y2="528" stroke="${COLORS.hairline}" stroke-width="1.5"/>
  <text x="72" y="576" font-family="${FONT}" font-size="22" fill="${COLORS.muted}">${escapeXml(
    site.description.split(":")[0]
  )}</text>
  <text x="${OG_SIZE.width - 72}" y="576" text-anchor="end" font-family="${FONT}" font-size="22" fill="${COLORS.muted}">${escapeXml(
    `${site.name} · ${site.license}`
  )}</text>
</svg>`;
}

fs.rmSync(outputRoot, { recursive: true, force: true });
fs.mkdirSync(outputRoot, { recursive: true });

let written = 0;
for (const route of routes) {
  const svg = template(route);
  const destination = path.join(outputRoot, ogFileFor(route.slug, route.locale));
  await sharp(Buffer.from(svg), { density: 72 })
    .png({ compressionLevel: 9, effort: 7 })
    .toFile(destination);
  written += 1;
}

console.log(`build-og: ${written} image(s) -> public/og/ (${OG_SIZE.width}x${OG_SIZE.height})`);
