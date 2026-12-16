// Designer canvas chrome strings (D017 / WP31, U5). Both languages are
// required by the catalog type; the i18n gate pins completeness.
import { Catalog, Locale, resolveLocale, translator } from "../../../src/i18n";

export const DESIGNER_STRINGS = {
  loading: { en: "Loading designer…", it: "Caricamento designer…" },
  canvas: { en: "Report canvas", it: "Area di lavoro del report" },
  canvasHelp: {
    en: "Click a block to select it. Arrow keys navigate the report. Alt+Up or Alt+Down moves the selected block. Shift+F10 opens the block menu.",
    it: "Fai clic su un blocco per selezionarlo. I tasti freccia navigano il report. Alt+Su o Alt+Giù sposta il blocco selezionato. Shift+F10 apre il menu del blocco.",
  },
  zoomGroup: { en: "Canvas zoom", it: "Zoom area di lavoro" },
  zoomOut: { en: "Zoom out", it: "Riduci zoom" },
  zoomIn: { en: "Zoom in", it: "Aumenta zoom" },
  zoomFit: { en: "Fit to width", it: "Adatta alla larghezza" },
  zoomOutTitle: { en: "Zoom out (Ctrl+-)", it: "Riduci zoom (Ctrl+-)" },
  zoomInTitle: { en: "Zoom in (Ctrl+=)", it: "Aumenta zoom (Ctrl+=)" },
  zoomFitTitle: { en: "Fit to width (Ctrl+0)", it: "Adatta alla larghezza (Ctrl+0)" },
  chunking: { en: "chunking…", it: "impaginazione…" },
  chunkError: { en: "Chunking failed — {detail}", it: "Impaginazione non riuscita — {detail}" },
  hint: {
    en: "Click a block to select it · ↑↓ navigate · Alt+↑↓ move",
    it: "Fai clic su un blocco per selezionarlo · ↑↓ naviga · Alt+↑↓ sposta",
  },
  menuLabel: { en: "Block actions", it: "Azioni del blocco" },
  bringForward: { en: "Bring forward", it: "Porta avanti" },
  sendBackward: { en: "Send backward", it: "Porta indietro" },
  moveUp: { en: "Move up", it: "Sposta su" },
  moveDown: { en: "Move down", it: "Sposta giù" },
  duplicate: { en: "Duplicate", it: "Duplica" },
  delete: { en: "Delete", it: "Elimina" },
  breakBeforePage: { en: "Break before: page", it: "Interruzione prima: pagina" },
  breakBeforeOff: { en: "Break before: off", it: "Interruzione prima: no" },
  keepWithNextOn: { en: "Keep with next: on", it: "Mantieni con il successivo: sì" },
  keepWithNextOff: { en: "Keep with next: off", it: "Mantieni con il successivo: no" },
  selectionAnnouncement: {
    en: "Selected: {kind} “{label}”, page {page} of {pages}",
    it: "Selezionato: {kind} «{label}», pagina {page} di {pages}",
  },
  selectionCleared: { en: "Selection cleared", it: "Selezione rimossa" },
  chooseImage: { en: "Choose image…", it: "Scegli immagine…" },
  kindSection: { en: "Section", it: "Sezione" },
  kindText: { en: "Text", it: "Testo" },
  kindField: { en: "Field", it: "Campo" },
  kindRepeat: { en: "Repeat", it: "Ripetizione" },
  kindConditional: { en: "Conditional", it: "Condizione" },
  kindImage: { en: "Image", it: "Immagine" },
  kindTable: { en: "Table", it: "Tabella" },
  kindCheckbox: { en: "Checkbox", it: "Casella di controllo" },
  kindBarcode: { en: "Barcode", it: "Codice a barre" },
  kindCrosstab: { en: "Crosstab", it: "Tabella incrociata" },
  kindChart: { en: "Chart", it: "Grafico" },
  kindBlock: { en: "Block", it: "Blocco" },
  fieldsTitle: { en: "Data model", it: "Modello dati" },
  fieldsTree: { en: "Data model fields", it: "Campi del modello dati" },
  fieldsSearch: { en: "Search fields", it: "Cerca campi" },
  fieldsEmpty: {
    en: "No data model yet.",
    it: "Nessun modello dati.",
  },
  fieldsImport: { en: "Import data model", it: "Importa modello dati" },
  fieldsHint: {
    en: "Enter inserts · drag onto the page · double-click inserts",
    it: "Invio inserisce · trascina sulla pagina · doppio clic inserisce",
  },
  fieldsToggle: { en: "Toggle data model panel", it: "Attiva/disattiva il pannello del modello dati" },
} satisfies Catalog;

export type DesignerKey = keyof typeof DESIGNER_STRINGS;

let locale: Locale = resolveLocale(
  typeof navigator === "undefined" ? "en" : navigator.language
);

export function setDesignerLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export function t(
  key: DesignerKey,
  params?: Record<string, string | number>
): string {
  return translator(DESIGNER_STRINGS, locale)(key, params);
}

const KIND_KEYS: Record<string, DesignerKey> = {
  section: "kindSection",
  text: "kindText",
  field: "kindField",
  repeat: "kindRepeat",
  conditional: "kindConditional",
  image: "kindImage",
  table: "kindTable",
  checkbox: "kindCheckbox",
  barcode: "kindBarcode",
  crosstab: "kindCrosstab",
  chart: "kindChart",
};

/** A localized block-kind name for screen-reader announcements. */
export function kindName(kind: string | undefined): string {
  return t((kind && KIND_KEYS[kind]) || "kindBlock");
}
