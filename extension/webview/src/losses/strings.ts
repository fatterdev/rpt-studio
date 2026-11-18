// Losses panel chrome strings (D017 / WP31, U5). Catalog titles/explanations
// and guided-form copy are host-owned content (content-localization pass).
import { Catalog, Locale, resolveLocale, translator } from "../../../src/i18n";

export const LOSSES_STRINGS = {
  emptyOpen: {
    en: "Open the rpt-studio designer to inspect its loss ledger.",
    it: "Apri il designer di rpt-studio per esaminare il registro delle perdite.",
  },
  emptyLedger: { en: "No losses — the ledger is empty.", it: "Nessuna perdita — il registro è vuoto." },
  emptyFilter: { en: "No loss matches the filters.", it: "Nessuna perdita corrisponde ai filtri." },
  handWritten: { en: "hand-written", it: "scritto a mano" },
  needsAttention: { en: "{count} need attention", it: "{count} da controllare" },
  notPortable: { en: "{count} not portable", it: "{count} non trasferibili" },
  filterStatus: { en: "Status", it: "Stato" },
  filterKind: { en: "Kind", it: "Tipo" },
  filterImporter: { en: "Importer", it: "Importatore" },
  all: { en: "All", it: "Tutti" },
  statusOpen: { en: "Needs attention", it: "Da controllare" },
  statusOut: { en: "Not portable", it: "Non trasferibile" },
  fixed: { en: "Fixed — the row left the ledger.", it: "Corretto — la voce ha lasciato il registro." },
  noGuidedFix: {
    en: "This row has no guided fix — the capability is not in the product.",
    it: "Questa voce non ha una correzione guidata — la funzionalità non è nel prodotto.",
  },
  chooseFix: { en: "Choose a fix first.", it: "Scegli prima una correzione." },
  applyFailed: {
    en: "the fix could not be applied",
    it: "non è stato possibile applicare la correzione",
  },
  patchObject: { en: "The patch must be a JSON object.", it: "La modifica deve essere un oggetto JSON." },
  technicalDetails: { en: "Technical details", it: "Dettagli tecnici" },
  kindLabel: { en: "Kind", it: "Tipo" },
  sourceLabel: { en: "Source", it: "Origine" },
  readerNote: { en: "Reader note", it: "Nota del lettore" },
  goToBlock: { en: "Go to block", it: "Vai al blocco" },
  fix: { en: "Fix…", it: "Correggi…" },
  selectBlockTitle: { en: "Select {id}", it: "Seleziona {id}" },
  danglingHint: {
    en: "The block hint dangles (deleted node)",
    it: "Il riferimento al blocco è pendente (nodo eliminato)",
  },
  noFixTitle: {
    en: "This row has no capability-backed fix",
    it: "Questa voce non ha una correzione supportata",
  },
  fixThisTitle: { en: "Fix this {kind}", it: "Correggi questo {kind}" },
  editJsonTitle: { en: "Edit the fix as JSON", it: "Modifica la correzione come JSON" },
  guidedForm: { en: "Guided form", it: "Modulo guidato" },
  editAsJson: { en: "Edit as JSON", it: "Modifica come JSON" },
  applyFix: { en: "Apply fix", it: "Applica correzione" },
  applyJson: { en: "Apply JSON", it: "Applica JSON" },
  cancel: { en: "Cancel", it: "Annulla" },
  decisions: { en: "Decisions", it: "Decisioni" },
  patch: { en: "Patch", it: "Modifica" },
} satisfies Catalog;

export type LossesKey = keyof typeof LOSSES_STRINGS;

let locale: Locale = resolveLocale(
  typeof navigator === "undefined" ? "en" : navigator.language
);

export function setLossesLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export function t(key: LossesKey, params?: Record<string, string | number>): string {
  return translator(LOSSES_STRINGS, locale)(key, params);
}
