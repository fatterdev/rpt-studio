# rpt-studio site

The public product site and documentation for rpt-studio: Astro + Starlight,
static output, built for GitHub Pages from the public repository.

`docs/` is the only content source. The site is a build artifact: generated
content, copied assets, the API reference, OG images, the feed and `llms.txt`
are gitignored and rebuilt on every build. English is the default locale at the
site root; a real translation is a hand-written file under
`site/translations/` and a locale exists only while it has one. The site is
latest-only until v1: `/latest/` is a stable alias for the current docs and
`/v1/` appears only when a snapshot is declared and its artifact exists.

## Requirements

- Node.js **24.14 or newer** (the CI pin; `wasm-opt` 2.0.1 in the extension
  toolchain requires Node >= 24.14, and the site job uses the same Node line).
- npm (the lockfile is committed; use `npm ci` in CI).
- Rust stable with the `wasm32-unknown-unknown` target for `cargo doc` (the
  fallback target when a wasm-only crate refuses to document on the host).
  TypeDoc and sharp are site dev dependencies, installed by `npm ci`.
- The web runtime for the generated examples: `extension/runtime/dist/index.js`
  and `extension/runtime/wasm/rpt-runtime_bg.wasm`, built by
  `cd extension && npm run bootstrap && npm run build:wasm:web` (wasm-pack +
  the `wasm32-unknown-unknown` target). Without it a local build warns and
  skips the examples; CI sets `REQUIRE_RUNTIME=1` and fails instead.

## Build and preview

```sh
cd site
npm ci
npm run build      # i18n + content gates -> sync -> api -> examples -> playground -> og -> rss -> llms -> astro -> domain -> versions
npm run preview    # serves dist/ at http://localhost:4321/rpt-studio/
```

`npm run build` runs, in order:

1. `check:i18n` — validates `site/translations/` (locale codes, manifest slugs,
   an H1 and a real translated body, no frontmatter, no copy of the English
   source). Reports English-only when the directory has no translation files.
2. `check:content` — validates `src/data/manifest.mjs`, the private deny list,
   unique slugs/sources and the `public-paths.txt` allowlist (including the
   `site` entry).
3. `sync:assets` — copies the landing artwork from `assets/` into the generated
   `src/assets/`.
4. `sync:docs` — regenerates `src/content/docs/` from the manifest: frontmatter,
   title from the first H1 when needed, link rewriting, per-page OG/Twitter meta
   and `TechArticle` JSON-LD, copied public files. Real translations are
   generated into `src/content/docs/<locale>/<slug>.md` in the same pass.
5. `build:api` — `cargo doc --workspace --no-deps` into `public/api/rust/`
   (with a static crate index), TypeDoc for `extension/runtime/src` into
   `public/api/runtime/`, and the machine IR schema into
   `public/api/schema/ir-schema-v2.json`. Runs **before** Astro so Pagefind
   indexes the generated reference.
6. `build:examples` — renders the `.rpts` samples with the Node runtime into
   `public/examples/<id>/` (self-contained HTML, byte-direct PDF, template,
   data, diagnostics) and copies the legacy import fixtures as downloads.
   `REQUIRE_RUNTIME=1` makes a missing runtime fatal; otherwise it warns and
   skips.
7. `build:playground` — copies `extension/runtime/dist/index.js` and
   `dist/rpt-runtime.wasm` into `public/playground/runtime/` (generated,
   gitignored). The page imports the glue dynamically and passes the wasm bytes
   to `createRuntime({ wasm })`. A missing runtime warns and leaves the page
   with a build notice; `REQUIRE_RUNTIME=1` makes it fatal.
8. `build:og` — 1200×630 PNG Open Graph images for every route, including one
   per translated page (`guide-install-it.png`), from sharp + an SVG template
   (deterministic) into `public/og/`.
9. `build:rss` — `public/changelog.xml` from `extension/CHANGELOG.md`
   (Keep a Changelog; "Unreleased" excluded, dates from the release headings).
10. `build:llms` — `public/llms.txt` (annotated route index) and
    `public/llms-full.txt` (concatenated Markdown) from the manifest. Both are
    English-only: they are the canonical docs, not a translation index.
11. `astro build` — landing, docs (translated and fallback pages), examples,
    playground, API hub and schema page, license, 404, robots.txt, sitemap and
    Pagefind (which also indexes `public/api/`).
12. `build:domain` — optional custom domain: validates `CNAME` against
    `SITE_URL`/`BASE_PATH` and writes `dist/CNAME`. Without a domain it reports
    the project-Pages default and does nothing.
13. `build:versions` — merges declared version snapshots into `dist/<id>/`,
    writes the `/latest/` redirect and `dist/versions.json`. Before v1 the
    snapshot list is empty, so no `/v1/` is published.

For development:

```sh
npm run dev        # sync + api + examples + playground + og + rss + llms + astro dev
```

`build:api` shells out to `cargo doc`; a local `npm run dev` therefore needs a
Rust toolchain. If `extension/runtime/wasm/` (the generated wasm-bindgen glue,
gitignored) is absent, TypeDoc documents the exported TypeScript surface with
`--skipErrorChecking` and prints a warning, and `build:examples` skips the
previews with a notice on `/examples/`. `npm run dev` does not run
`build:domain` or `build:versions`, so `/latest/` and `/versions.json` exist
only after a real build.

## Routes and content

`src/data/manifest.mjs` is the single source of truth for docs routes and the
sidebar. Add a public Markdown document there (with a unique `slug` and an
`order`) and it is generated, linked and gated. A document that is not in the
manifest is not a page.

- `source` is relative to the repository root.
- `slug` becomes the route and the generated file name.
- `title` is the page/sidebar label; `order` controls the sidebar.
- Every source must exist, be public (deny list, plus the allowlist when
  `public-paths.txt` exists) and be covered by `public-paths.txt`.

Links are rewritten by `scripts/rewrite-links.mjs`: manifest docs become site
routes, other public files are copied to `public/files/`, external links are
left alone, and anything unresolvable fails the build with the file and link.
`LICENSE`/`NOTICE` links map to `/license/`, which renders both files. On a
translated page, manifest links become `/<locale>/...` (including Starlight's
fallback pages) while copied files and non-doc pages stay shared.

Generated surfaces outside the docs collection:

| Route | Source |
|---|---|
| `/api/` | `src/pages/api/index.astro` (three cards) |
| `/api/rust/` | `cargo doc --workspace --no-deps` + a generated crate index |
| `/api/runtime/` | TypeDoc over `extension/runtime/src/{index,pageTokens}.ts` |
| `/api/schema/ir/` | `docs/formats/ir-schema-v2.json`, rendered by `src/data/schema-view.mjs` |
| `/examples/` | `src/pages/examples/index.astro`, reading the catalog and build status |
| `/examples/<id>/` | `scripts/build-examples.mjs` (runtime HTML, PDF, template, data, meta) |
| `/playground/` | `src/pages/playground/index.astro` + `src/scripts/playground.ts`; runtime assets from `scripts/build-playground.mjs` |
| `/license/` | `LICENSE` + `NOTICE` |
| `/changelog.xml` | `extension/CHANGELOG.md` (RSS, dated releases only) |
| `/llms.txt`, `/llms-full.txt` | the manifest (English) |
| `/og/<slug>.png` | `scripts/build-og.mjs` |
| `/latest/` | `scripts/build-versions.mjs` (redirect to the current docs) |
| `/versions.json` | `scripts/build-versions.mjs` (current version and declared snapshots) |
| `/<locale>/` | `src/pages/[locale]/index.astro` (redirect to `/<locale>/guide/`) |
| `/<locale>/<slug>/` | `site/translations/<locale>/<slug>.md`, generated by `sync:docs` |

## Translations

English is the default and only committed locale. A locale is enabled **only**
when `site/translations/<locale>/` contains at least one real translation file
for an existing manifest slug. There is no `/it/` directory in this repository,
so `/it/` and the language selector entry do not exist today; nothing is
machine-translated.

To add a translation:

1. Create `site/translations/it/guide.md` (and more files as they are ready).
   Plain Markdown, translated `# ` H1 first, no frontmatter. See
   `site/translations/README.md` for the convention and a sample.
2. Run `npm run check:i18n` and `npm run build`. The locale activates
   automatically: the language selector lists it on docs pages, the sidebar
   label comes from the translated H1, `/it/<slug>/` is generated, and an OG
   card (`<slug>-it.png`) is rendered from the translated title.
3. Untranslated pages fall back to the English entry at `/it/<slug>/` and
   Starlight shows its explicit "not yet translated" notice. `/it/` redirects
   to `/it/guide/`. The landing, API, examples, playground and license pages
   are English-only, and the language selector is hidden there to avoid dead
   `/it/api/`-style links.

`check:i18n` rejects an invalid locale code, a slug outside the manifest, a
missing H1 or body, frontmatter in a translation, and a body identical to the
English source (a copy is not a translation). `test:a11y` adds
`/<locale>/guide/` to its default routes when a locale exists. Translation
files are under `site/`, so the existing `site` allowlist entry covers them.

## Versioning

The closed decision is **latest only until v1**. `src/data/versions.mjs` reads
the product version from `extension/package.json` (currently 0.2.0) and
declares the published snapshots; the list is empty, so the build publishes no
`/v1/` tree and no fake snapshot.

Every build writes:

- `/latest/` — a noindex redirect to the current docs, with a canonical URL.
  It is generated after Astro, so it is not in the sitemap and Pagefind does
  not index it.
- `/versions.json` — `{ current, latest, snapshots: [] }`, the machine-readable
  version index.

At v1:

1. From the `v1` tag, run `npm run snapshot:version -- v1`. It builds the tag's
   site with `BASE_PATH=/v1` (and `REQUIRE_RUNTIME=1` by default), stores the
   artifact in `site/.cache/versions/v1/` (gitignored) and writes a
   `snapshot.json` with the id, product version and base path. Use `--force` to
   replace an existing artifact.
2. Add `{ id: "v1", version: "1.0.0" }` to `snapshots` in
   `src/data/versions.mjs`.
3. The normal build copies the artifact to `dist/v1/`, keeps `/latest/` on the
   current site and lists the snapshot in `versions.json`.

A declared snapshot without an artifact, a duplicate id, the reserved
`latest` id, or an artifact that was not built with its own base path fails the
build: coverage or error, never a silently missing version. CI must build the
snapshot from the tag in a separate job (or a tag checkout) and place it in
`site/.cache/versions/<id>/` before the site build; the artifact is not
committed. `snapshot:version` link-checks the frozen tree against its own
base; the current-site `check:links` skips it. Snapshots are merged after Astro
and Pagefind, so the current site is what Pagefind indexes and the sitemap
lists current routes only; each snapshot keeps its own sitemap, robots.txt,
llms.txt, API docs and playground under `/<id>/`. A snapshot embeds `SITE_URL`
in its canonical and Open Graph URLs: rebuild it if the public origin changes.

## URL and base path

The default deployment is a GitHub project page:

```sh
SITE_URL=https://fatterdev.github.io BASE_PATH=/rpt-studio npm run build
```

The defaults in `src/data/site.mjs` are exactly those values. For a custom
domain use `SITE_URL=https://example.org BASE_PATH=/`. Internal links are
prefixed with the base path at sync time, so test both values before shipping:

```powershell
$env:BASE_PATH="/"; $env:SITE_URL="http://localhost:4321"; npm run build
```

### Custom domain

A custom domain is configuration, never a committed default. The repository
does not choose a domain. Set all three values consistently:

```sh
SITE_URL=https://example.org BASE_PATH=/ CNAME=example.org npm run build
```

`build:domain` writes `dist/CNAME` and validates that `CNAME` is a bare host
name, `BASE_PATH` is `/`, and `SITE_URL` matches the CNAME (a `www.` prefix on
either side is accepted). It fails with the corrected command on a mismatch.
A committed `site/public/CNAME` is also supported (Astro copies it, the script
validates it); do not set both to different values. In GitHub Actions set the
repository variables `SITE_URL`, `BASE_PATH` and `CNAME`; `site.yml` passes
`vars.CNAME` through.

GitHub Pages setup for the domain: Settings → Pages → Custom domain, configure
the DNS record GitHub shows, then enable **Enforce HTTPS**. The domain is not
part of the build until those variables are set.

## Gates

```sh
npm run check:i18n       # translations: locale codes, slugs, H1/body, no copies
npm run check:content    # manifest + allowlist + deny list
npm run check:links      # internal links and #anchors over dist/
npm run check:private    # private paths/links/content in dist/
npm run test:a11y        # Playwright + axe on /, /guide/install/, /playground/, /api/, /api/schema/ir/, /examples/, /license/ (+ /<locale>/guide/)
npm run test:budget      # HTML/JS byte budget against the recorded baseline
npm run test:playground  # E2E: sample render, PDF, diagnostics, no external requests
```

`test:a11y` uses an installed Chrome/Edge through `playwright-core`; set
`A11Y_CHANNEL` or `A11Y_EXECUTABLE` to override the browser.

The example gate is part of `build:examples`: it fails on a render error, a PDF
that does not start with `%PDF-`, a page count of zero, a mismatch between the
HTML and PDF diagnostics, or a network reference (`script`/`link`/remote image/
`@import`/`url(http…)`) in the generated HTML. `REQUIRE_RUNTIME=1` also makes a
missing runtime fatal. Byte determinism is checked by rebuilding and comparing
the HTML/PDF hashes.

### Private content

The content gate rejects private sources and any link to a private path. The
public docs reference internal planning documents by name (for example
`EXECUTIVE-PLAN.md` or `docs/production/`) and `docs/README.md` states that they
are not part of the public export; those prose mentions are allowed.

`check:private` scans `dist/` for:

- private files and directories (the deny list, `Report*` customer paths,
  `deck/`, `docs/production/`) — the file names, not the prose;
- `href`/`src`/`action`/`poster`/`url(...)` targets that resolve to a private
  path, including GitHub `blob/main/docs/...` links;
- the bodies of `public-paths.txt` and `opencode.jsonc` (so a renamed copy is
  still caught) and the customer report markers.

The repository-wide documentation gate stays independent:

```sh
node extension/scripts/test-docs.mjs
```

### Budget

`test:budget` records per-page gzip sizes and the total site JS in
`budget-baseline.json` (committed) and enforces
`size <= max(absolute cap, baseline * 1.15)`: 100 KiB per HTML page and
150 KiB of JS in total. Generated API docs (`dist/api/rust/`,
`dist/api/runtime/`, including a snapshot's `/v1/api/...`) and the Pagefind
index are excluded. The generated example pages are included:
they are small static documents, and a runaway preview should be caught. The
playground runtime is measured separately as raw bytes (glue + wasm) against a
3 MiB cap, and its page HTML/JS are covered by the normal budgets.

The final polish pass added the `/latest/` alias (a tiny redirect page) and,
when a locale exists, the locale root redirect; both are new pages that start
from the absolute cap, so the recorded baseline did not need to be regenerated. A
version snapshot adds its own pages to `dist/<id>/`: they are checked against
the per-page cap, while the snapshot's `_astro` JS is outside the aggregate JS
budget (the snapshot is a frozen artifact, not current site JS). Regenerate the
baseline only with a deliberate, reviewed size change.

## Deployment

`.github/workflows/site.yml` builds the site and runs every gate on pushes,
pull requests, the weekly schedule and manual dispatch. It installs the
extension dependencies, builds the web runtime (`npm run build:wasm:web`) and
sets `REQUIRE_RUNTIME=1` before `npm run build`, so a missing runtime fails the
job instead of publishing a site without examples or a working playground. The
job also runs `test:a11y` (which includes `/playground/`) and
`test:playground` (the client-side E2E). On `main` (and `workflow_dispatch`) the
`deploy` job publishes `site/dist` with `actions/deploy-pages@v4` to the
`github-pages` environment.

### Activating Pages

1. Make the repository public. GitHub Pages on a private repository requires a
   paid plan; until then the deploy job is correct but inert.
2. Settings → Pages → Source: **GitHub Actions**. The workflow does not enable
   Pages itself.
3. Set the repository variable `PAGES_ENABLED=true` (Settings → Secrets and
   variables → Actions → Variables). Until it is set, the `deploy` job is
   skipped and the build stays green.
4. Push to `main` (or run the Site workflow manually). The `build` job runs the
   full gate suite; the `deploy` job publishes the artifact.
5. Optional custom domain: set the repository variables `SITE_URL`,
   `BASE_PATH=/` and `CNAME`, configure DNS, enable Enforce HTTPS. The next
   deploy writes `dist/CNAME`.

The first deploy is the project page
`https://fatterdev.github.io/rpt-studio/` until a domain is configured.

## Known limits

- **Version snapshots are artifacts, not rebuilds.** A snapshot is built once
  from its release tag and must be provided to the site build; a main-branch
  build never rebuilds old versions. CI wiring for the first snapshot is part
  of the v1 release, documented above.
- **i18n is a scaffold, not a translated site.** Only English ships. A locale
  appears when a real translation file is committed; partial locales fall back
  to English with Starlight's explicit notice. The landing and generated pages
  are English-only.
- **The custom domain is configuration.** No domain is chosen or committed;
  the default remains the GitHub project page.
- The examples are not a fidelity benchmark against a vendor product: they pin
  the documented behavior of this IR and its importers on neutral fixtures.
- The playground accepts `.rpts` templates only; `.rptz` containers are unsealed
  in the extension first. It does not edit or save templates.
- Rustdoc and TypeDoc are generated for the current site. A version snapshot
  freezes its own API docs under `/<id>/api/`; the current `/api/` stays on
  `main` until the next snapshot.

## Constraints

- No runtime network: no CDN, remote fonts/images/scripts, analytics or server.
- No machine translation and no fake locale: a locale exists only with a real
  translation file, and `check:i18n` rejects an English body under another
  locale.
- No committed generated content: `src/content/docs/`, `src/assets/`,
  `public/favicon.svg`, `public/files/`, `public/api/`, `public/og/`,
  `public/changelog.xml`, `public/llms.txt`, `public/llms-full.txt`,
  `public/examples/`, `public/playground/runtime/`, `.cache/` and
  `dist/` are gitignored. Version snapshot artifacts live in `.cache/` and are
  never committed.
- No committed domain: `site/public/CNAME` is optional and validated; the
  default project page is the shipped configuration.
- Do not edit `docs/` to add site frontmatter or fix links; the sync does it.
