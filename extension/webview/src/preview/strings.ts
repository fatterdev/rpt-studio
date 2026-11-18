// Print-preview chrome strings (D017 / WP31, U5).
import { Catalog, Locale, resolveLocale, translator } from "../../../src/i18n";

export const PREVIEW_STRINGS = {
  toolbar: { en: "Print preview", it: "Anteprima di stampa" },
  previousPage: { en: "Previous page", it: "Pagina precedente" },
  nextPage: { en: "Next page", it: "Pagina successiva" },
  pageOf: { en: "Page {page} of {pages}", it: "Pagina {page} di {pages}" },
  print: { en: "Print", it: "Stampa" },
  printTitle: { en: "Print the previewed pages", it: "Stampa le pagine visualizzate" },
  savePdf: { en: "Save PDF", it: "Salva PDF" },
  savePdfTitle: {
    en: "Write a PDF with the built-in runtime (base-14 fonts)",
    it: "Scrive un PDF con il runtime integrato (font base-14)",
  },
  statusPlaceholders: {
    en: "Previewing “{name}” — placeholders only, repeats render one sample iteration, conditionals show their children.",
    it: "Anteprima di «{name}» — solo segnaposto, le ripetizioni mostrano una sola iterazione di esempio, le condizioni mostrano i loro contenuti.",
  },
  statusData: {
    en: "Previewing “{name}” with sample data.",
    it: "Anteprima di «{name}» con i dati di esempio.",
  },
  warnings: { en: "{count} warning(s)", it: "{count} avviso/i" },
  warningsTitle: { en: "Runtime warnings", it: "Avvisi del runtime" },
  noPages: { en: "No pages to print.", it: "Nessuna pagina da stampare." },
  pdfSaved: { en: "Saved {path}", it: "Salvato {path}" },
  pdfError: { en: "Could not save the PDF: {message}", it: "Impossibile salvare il PDF: {message}" },
  pdfBusy: { en: "Writing the PDF…", it: "Scrittura del PDF…" },
  printBlocked: {
    en: "The host blocked the print dialog. Use Save PDF instead.",
    it: "L'host ha bloccato la finestra di stampa. Usa Salva PDF.",
  },
} satisfies Catalog;

export type PreviewKey = keyof typeof PREVIEW_STRINGS;

let locale: Locale = resolveLocale(
  typeof navigator === "undefined" ? "en" : navigator.language
);

export function setPreviewLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export function t(key: PreviewKey, params?: Record<string, string | number>): string {
  return translator(PREVIEW_STRINGS, locale)(key, params);
}
