// Props panel chrome strings (D017 / WP31, U5). Field labels and help text are
// host-owned content (localized in the content pass); the panel chrome is here.
import { Catalog, Locale, resolveLocale, translator } from "../../../src/i18n";

export const PROPS_STRINGS = {
  empty: {
    en: "Select a block in the canvas to edit its properties.",
    it: "Seleziona un blocco nell'area di lavoro per modificarne le proprietà.",
  },
  fallbackType: { en: "Block", it: "Blocco" },
  on: { en: "on", it: "sì" },
  off: { en: "off", it: "no" },
  totalDisplay: { en: "Total display: {id}", it: "Visualizzazione totale: {id}" },
  noProps: {
    en: "This block has no editable properties.",
    it: "Questo blocco non ha proprietà modificabili.",
  },
  helpLabel: { en: "Help", it: "Aiuto" },
} satisfies Catalog;

export type PropsKey = keyof typeof PROPS_STRINGS;

let locale: Locale = resolveLocale(
  typeof navigator === "undefined" ? "en" : navigator.language
);

export function setPropsLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export function t(key: PropsKey, params?: Record<string, string | number>): string {
  return translator(PROPS_STRINGS, locale)(key, params);
}
