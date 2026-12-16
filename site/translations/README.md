# Translations

English is the default locale and lives in `docs/` at the site root. A
translation is a real, hand-written Markdown file in this directory:

```text
site/translations/<locale>/<slug>.md
```

`<locale>` is a language tag (`it`, `pt-BR`, …); `<slug>` is an existing slug
from `site/src/data/manifest.mjs` (`guide/install`, `reference/format`, …). One
file per translated page:

```text
site/translations/it/guide.md
site/translations/it/guide/install.md
```

Each file is plain Markdown, with the translated title as its first `# ` H1 and
the translated body below it. Do not add frontmatter: the build injects the
title, sidebar order, Open Graph image and JSON-LD. Do not translate code,
commands, file paths, product names or anchors.

```md
# Guida utente

Testo tradotto...
```

## What the build does

- A locale is enabled **only** when at least one translation file exists. With
  no files here the site is English-only: no `/it/` routes and no language
  selector entry. Never commit an empty locale directory to "reserve" it.
- `npm run check:i18n` rejects an invalid locale code, a slug that is not in
  the manifest, a missing H1/body, frontmatter, and a body identical to the
  English source (no fake translations).
- `npm run sync` generates `src/content/docs/<locale>/<slug>.md` (gitignored)
  from each file. Starlight serves it at `/<locale>/<slug>/`.
- The translated H1 becomes the sidebar label for that page. Untranslated
  pages fall back to the English entry and Starlight shows its "not yet
  translated" notice at `/<locale>/<slug>/`; that fallback is clearly marked,
  not a fake translation.
- `/it/` redirects to `/it/guide/`. The language selector appears on docs pages
  only; the landing, API, examples, playground and license page are English.
- Relative links are resolved as if the file were the English source (so you
  can copy the English body and translate the prose), and manifest links become
  `/<locale>/...`. Links to copied files, `/api/`, `/examples/`,
  `/playground/` and `/license/` stay shared.
- `build:og` renders one Open Graph card per translated page
  (`guide-install-it.png`) from the translated title. The section kicker and
  footer stay English.
- `llms.txt` / `llms-full.txt` stay English-only: they are the canonical
  documentation for agents, not a translation index.

## Adding a locale

1. Create `site/translations/it/guide.md` (and more files as they are ready).
2. Run `npm run check:i18n` and `npm run build`.
3. Verify `/<locale>/` redirects to `/<locale>/guide/`, the language selector
   lists the locale on docs pages, and untranslated pages show the fallback
   notice.
4. Commit the translation files with the code. `site` is already in
   `public-paths.txt`, so no allowlist change is needed.

Do not machine-translate content. A translation is reviewed content, and a
partial locale is acceptable (the fallback notice is explicit) while an
invented one is not.
