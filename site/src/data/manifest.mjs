// The single source of truth for the public site: every entry below produces
// one docs route, one sidebar entry and one allowlist check.
//
// Rules:
// - `source` is relative to the repository root (no `..`, no absolute paths).
// - `slug` is unique and becomes both `src/content/docs/<slug>.md` and the route.
// - `title` is the page/sidebar label; `order` controls the sidebar order.
// - A source must exist, must not match the private deny list and must be
//   covered by public-paths.txt. `scripts/check-content.mjs` enforces all four.
//
// Only documents listed here are published. Generated surfaces that are not
// Markdown docs (landing, 404, API, examples, playground, license) live in
// src/pages and are added by their own work packages.
//
// Translations do not change this list: English is the default at the root and
// `site/translations/<locale>/<slug>.md` adds a localized page for an existing
// slug (src/data/i18n.mjs). A translated H1 also becomes the sidebar label for
// that locale; an untranslated page falls back to the English title and page.
import { enabledLocales, translationFor, translationTitle } from "./i18n.mjs";

export const sections = [
  {
    id: "guide",
    label: "User guide",
    items: [
      { source: "docs/user/README.md", slug: "guide", title: "User guide", order: 10 },
      { source: "docs/user/install.md", slug: "guide/install", title: "Install", order: 20 },
      { source: "docs/user/first-report.md", slug: "guide/first-report", title: "Your first report", order: 30 },
      { source: "docs/user/import.md", slug: "guide/import", title: "Import a legacy report", order: 40 },
      { source: "docs/user/data-model.md", slug: "guide/data-model", title: "Data model", order: 50 },
      { source: "docs/user/export.md", slug: "guide/export", title: "Export", order: 60 },
      { source: "docs/user/print-pdf.md", slug: "guide/print-pdf", title: "Print and PDF", order: 70 },
      { source: "docs/user/troubleshooting.md", slug: "guide/troubleshooting", title: "Troubleshooting", order: 80 },
      { source: "docs/user/logs.md", slug: "guide/logs", title: "Log files", order: 90 },
      { source: "docs/user/faq.md", slug: "guide/faq", title: "FAQ", order: 100 },
      { source: "docs/user/samples.md", slug: "guide/samples", title: "Sample gallery", order: 110 },
    ],
  },
  {
    id: "reference",
    label: "Reference",
    items: [
      { source: "docs/README.md", slug: "reference", title: "Reference", order: 10 },
      { source: "docs/PRODUCT.md", slug: "reference/product", title: "Product", order: 20 },
      { source: "docs/ARCHITECTURE.md", slug: "reference/architecture", title: "Architecture", order: 30 },
      { source: "docs/DECISIONS.md", slug: "reference/decisions", title: "Decisions", order: 40 },
      { source: "docs/FORMAT.md", slug: "reference/format", title: "Template format (.rpts)", order: 50 },
      { source: "docs/RUNTIME.md", slug: "reference/runtime", title: "Client template runtime", order: 60 },
      { source: "docs/EXPRESSIONS.md", slug: "reference/expressions", title: "Expressions", order: 70 },
      { source: "docs/MCP.md", slug: "reference/mcp", title: "MCP server", order: 80 },
      { source: "docs/IMPORTS.md", slug: "reference/imports", title: "Import catalog", order: 90 },
      { source: "docs/IMPORT-SUPPORT.md", slug: "reference/import-support", title: "Import support", order: 100 },
      { source: "docs/EXPORTS.md", slug: "reference/exports", title: "Export catalog", order: 110 },
      { source: "docs/LOSS-MAP.md", slug: "reference/loss-map", title: "Loss catalog", order: 120 },
      { source: "docs/KNOWN-LIMITATIONS.md", slug: "reference/known-limitations", title: "Known limitations", order: 130 },
      { source: "docs/MIGRATION.md", slug: "reference/migration", title: "Migration", order: 140 },
      { source: "docs/PROJECT-CONFIG.md", slug: "reference/project-config", title: "Project configuration", order: 150 },
      { source: "docs/SECURITY.md", slug: "reference/security", title: "Security and privacy", order: 160 },
      { source: "docs/PERFORMANCE.md", slug: "reference/performance", title: "Performance", order: 170 },
      { source: "docs/OBSERVABILITY.md", slug: "reference/observability", title: "Observability", order: 180 },
      { source: "docs/PACKAGING.md", slug: "reference/packaging", title: "Packaging", order: 190 },
      { source: "docs/RELEASING.md", slug: "reference/releasing", title: "Releasing", order: 200 },
      { source: "docs/CI.md", slug: "reference/ci", title: "CI", order: 210 },
      { source: "docs/ROADMAP.md", slug: "reference/roadmap", title: "Roadmap", order: 220 },
    ],
  },
  {
    id: "formats",
    label: "Formats",
    items: [
      { source: "docs/formats/README.md", slug: "formats", title: "Formats", order: 10 },
      { source: "docs/formats/rpts-v2.md", slug: "formats/rpts-v2", title: "Template format v2", order: 20 },
      { source: "docs/formats/rptz.md", slug: "formats/rptz", title: "Sealed container (.rptz)", order: 30 },
      { source: "docs/formats/data-model.md", slug: "formats/data-model", title: "Data model", order: 40 },
    ],
  },
  {
    id: "contributor",
    label: "Contributor",
    items: [
      { source: "docs/contributor/README.md", slug: "contributor", title: "Contributor guide", order: 10 },
      { source: "docs/contributor/build.md", slug: "contributor/build", title: "Build", order: 20 },
      { source: "docs/contributor/test.md", slug: "contributor/test", title: "Test", order: 30 },
      { source: "docs/contributor/release.md", slug: "contributor/release", title: "Release", order: 40 },
      { source: "docs/contributor/architecture.md", slug: "contributor/architecture", title: "Architecture (contributor)", order: 50 },
      { source: "docs/IMPLEMENTATION.md", slug: "contributor/implementation", title: "Implementation guide", order: 60 },
    ],
  },
  {
    id: "changelog",
    label: "Changelog",
    items: [
      { source: "extension/CHANGELOG.md", slug: "changelog", title: "Changelog", order: 10 },
    ],
  },
];

/** Every manifest item, in sidebar order. */
export const items = sections.flatMap((section) =>
  [...section.items]
    .sort((a, b) => a.order - b.order)
    .map((item) => ({ ...item, section: section.id }))
);

/**
 * Sidebar label translations for one item, keyed by locale code. Starlight
 * resolves `translations` by the locale's `lang`, which i18n.mjs sets to the
 * code. A missing translation keeps the English label.
 */
function labelTranslations(item) {
  const translations = {};
  for (const locale of enabledLocales()) {
    const entry = translationFor(locale.code, item.slug);
    const title = entry ? translationTitle(entry) : null;
    if (title) translations[locale.code] = title;
  }
  return Object.keys(translations).length > 0 ? translations : undefined;
}

/** Starlight sidebar configuration, derived from the manifest. */
export const sidebar = sections.map((section) => ({
  label: section.label,
  items: [...section.items]
    .sort((a, b) => a.order - b.order)
    .map((item) => {
      const translations = labelTranslations(item);
      return {
        label: item.title ?? item.slug,
        slug: item.slug,
        ...(translations ? { translations } : {}),
      };
    }),
}));

/** Lookup helpers used by the content scripts. */
export const itemBySource = new Map(items.map((item) => [item.source, item]));
export const itemBySlug = new Map(items.map((item) => [item.slug, item]));
