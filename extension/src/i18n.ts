// Lightweight message catalog shared by the extension host and the webview
// bundles (D017 / WP31, U5). No dependency, no `vscode` import: the same module
// runs in Node tests, the host and the webviews.
//
// Policy (U5): every UI string lives in a per-app catalog with both languages
// present. `en` is the fallback; an unknown locale resolves to English. Content
// dictionaries owned by the host (block field labels/help, loss catalog
// descriptions, guided-form copy) are localized in a separate content pass -
// see docs/UX-ROADMAP.md WP31.

export type Locale = "en" | "it";

export interface Message {
  en: string;
  it: string;
}

export type Catalog = Record<string, Message>;

export type MessageKey<T extends Catalog> = keyof T & string;

export type Translate<T extends Catalog> = (
  key: MessageKey<T>,
  params?: Record<string, string | number>
) => string;

/** `it`, `it-IT`, `it_CH` -> `it`; everything else -> `en`. */
export function resolveLocale(tag: string | null | undefined): Locale {
  const base = (tag ?? "").trim().toLowerCase().split(/[-_]/)[0];
  return base === "it" ? "it" : "en";
}

/** `{name}` placeholders; unknown placeholders stay visible (never silent). */
export function interpolate(
  template: string,
  params?: Record<string, string | number>
): string {
  if (!params) {
    return template;
  }
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    return value === undefined ? match : String(value);
  });
}

export function translator<T extends Catalog>(catalog: T, locale: Locale): Translate<T> {
  return (key, params) => {
    const message = catalog[key] as Message | undefined;
    const template = message?.[locale] ?? message?.en ?? String(key);
    return interpolate(template, params);
  };
}

/** Keys whose `en` or `it` side is missing/blank (the catalog gate). */
export function catalogGaps<T extends Catalog>(catalog: T): string[] {
  const gaps: string[] = [];
  for (const [key, message] of Object.entries(catalog)) {
    if (!message || typeof message.en !== "string" || message.en.trim() === "") {
      gaps.push(`${key}:en`);
    }
    if (!message || typeof message.it !== "string" || message.it.trim() === "") {
      gaps.push(`${key}:it`);
    }
  }
  return gaps;
}
