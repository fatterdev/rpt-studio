// Sidebar/tree user-facing copy (D017 / WP31, U5). The native views
// (Reportsets, Toolbox, Outline, Bindings, Problems, Actions) hardcode
// their labels in the providers, so they get their own catalog here. `en` is
// the fallback and keeps the original wording; the only deliberate copy change
// is replacing the old `node(s)`/`repeat(s)` shorthand with real plurals.
//
// Pure and `vscode`-free: the providers pass the workbench locale in through
// `setSidebarCopyLocale`, and `problems.ts` reuses `sidebarLocale()` for its
// own group/summary catalog. Block names/details come from the shared content
// dictionary (`src/blockCopy.ts`); the Toolbox resolves the workbench locale
// for them.
import type { BlockType } from "../blocks";
import { blockDetail, blockLabel } from "../blockCopy";
import { resolveLocale, translator } from "../i18n";
import type { Catalog, Locale } from "../i18n";

export const SIDEBAR_COPY = {
  // ── Reportsets tree ──────────────────────────────────────────────────────
  formAmbiguous: { en: "ambiguous", it: "ambiguo" },
  formError: { en: "form error", it: "errore di formato" },
  reportsetCurrent: {
    en: "current · {form} · {nodes}",
    it: "corrente · {form} · {nodes}",
  },
  reportsetPlain: { en: "{form} · {nodes}", it: "{form} · {nodes}" },
  nodeOne: { en: "{count} node", it: "{count} nodo" },
  nodeMany: { en: "{count} nodes", it: "{count} nodi" },
  workspaceRootSuffix: {
    en: " (workspace root)",
    it: " (radice dell'area di lavoro)",
  },
  ambiguousTooltip: {
    en: "**Ambiguous**: `{a}` and `{b}` are the same id.",
    it: "**Ambiguo**: `{a}` e `{b}` hanno lo stesso id.",
  },
  errorTooltip: { en: "**Error**: {error}", it: "**Errore**: {error}" },
  dataNodeOne: { en: "{count} data node", it: "{count} nodo dati" },
  dataNodeMany: { en: "{count} data nodes", it: "{count} nodi dati" },
  repeatNodeOne: { en: "{count} repeat", it: "{count} ripetizione" },
  repeatNodeMany: { en: "{count} repeats", it: "{count} ripetizioni" },
  statsLine: { en: "{data}, {repeats}", it: "{data}, {repeats}" },
  openReportset: { en: "Open Reportset", it: "Apri reportset" },

  // ── Toolbox ──────────────────────────────────────────────────────────────
  clickToInsert: {
    en: "Click to insert into the working reportset.",
    it: "Fai clic per inserire nel reportset di lavoro.",
  },
  insertBlockTitle: { en: "Insert {label}", it: "Inserisci {label}" },

  // ── Outline ──────────────────────────────────────────────────────────────
  pageLabel: { en: "Page", it: "Pagina" },
  emptyOutline: {
    en: "Open a reportset to see its structure.",
    it: "Apri un reportset per vederne la struttura.",
  },
  selectInCanvas: {
    en: "Select in Canvas",
    it: "Seleziona nell'area di lavoro",
  },
  emptyText: { en: "(empty)", it: "(vuoto)" },
  embeddedDataUri: { en: "embedded data URI", it: "URI dati incorporato" },
  noData: { en: "no data", it: "nessun dato" },
  unsetPath: { en: "unset", it: "non impostato" },
  kindSection: { en: "Section", it: "Sezione" },
  kindTable: { en: "Table", it: "Tabella" },
  textLabel: { en: "Text — {text}", it: "Testo — {text}" },
  fieldLabel: { en: "Field — {{ {path} }}", it: "Campo — {{ {path} }}" },
  checkboxLabel: {
    en: "Checkbox — {{ {path} }}",
    it: "Casella di controllo — {{ {path} }}",
  },
  barcodeLabel: {
    en: "Barcode ({symbology}) — {{ {path} }}",
    it: "Codice a barre ({symbology}) — {{ {path} }}",
  },
  imageLabel: { en: "Image — {source}", it: "Immagine — {source}" },
  crosstabLabel: {
    en: "Crosstab ({agg}) — {rows} × {cols}",
    it: "Tabella incrociata ({agg}) — {rows} × {cols}",
  },
  chartLabel: {
    en: "Chart ({kind}) — {category}",
    it: "Grafico ({kind}) — {category}",
  },
  repeatLabel: {
    en: "Repeat — {collection} as {alias}",
    it: "Ripetizione — {collection} come {alias}",
  },
  conditionalLabel: {
    en: "If — {path} {op}{value}",
    it: "Se — {path} {op}{value}",
  },
  opFalsy: { en: "is falsy", it: "è falso" },
  opTruthy: { en: "is truthy", it: "è vero" },
  rolePrefix: { en: "role: {role}", it: "ruolo: {role}" },
  notesPrefix: { en: "notes: {notes}", it: "note: {notes}" },

  // ── Bindings (fields, repeats, conditions, data sources) ─────────────────
  refsScope: {
    en: "fields · repeats · conditions · sources",
    it: "campi · ripetizioni · condizioni · origini",
  },
  emptyRefs: {
    en: "Open a reportset to inspect field bindings, repeats, conditions and data sources.",
    it: "Apri un reportset per esaminare associazioni di campo, ripetizioni, condizioni e origini dati.",
  },
  distinctBoundPaths: {
    en: "Distinct bound field paths",
    it: "Percorsi di campo associati distinti",
  },
  useOne: { en: "{count} use", it: "{count} uso" },
  useMany: { en: "{count} uses", it: "{count} usi" },
  fieldOne: { en: "{count} field", it: "{count} campo" },
  fieldMany: { en: "{count} fields", it: "{count} campi" },
  boundFieldTooltip: {
    en: "Bound field `{path}`\n\nClick to insert a Field block; right-click to bind the selected Field block.",
    it: "Campo associato `{path}`\n\nFai clic per inserire un blocco Campo; fai clic con il pulsante destro per associare il blocco Campo selezionato.",
  },
  insertFieldTitle: { en: "Insert Field", it: "Inserisci campo" },
  inContainer: { en: "in {container}", it: "in {container}" },
  selectInCanvasTooltip: {
    en: "Select this block in the designer canvas",
    it: "Seleziona questo blocco nell'area di lavoro del designer",
  },
  pathAsAlias: { en: "{path} as {alias}", it: "{path} come {alias}" },
  repeatContainer: {
    en: "repeat {path} as {alias}",
    it: "ripetizione {path} come {alias}",
  },
  ifContainer: { en: "if {path} {op}{value}", it: "se {path} {op}{value}" },
  declarativeSource: {
    en: "Declarative data source `{id}` ({kind})\n\n{description}",
    it: "Origine dati dichiarativa `{id}` ({kind})\n\n{description}",
  },
  inertDataSource: {
    en: "Declarative, inert data source (never executed)",
    it: "Origine dati dichiarativa e inerte (mai eseguita)",
  },
  sourceLabel: { en: "source: {source}", it: "origine: {source}" },
  declaredFieldTooltip: {
    en: "Declared field `{path}` (source `{source}`)\n\nClick to insert a Field block; right-click to bind the selected Field block.",
    it: "Campo dichiarato `{path}` (origine `{source}`)\n\nFai clic per inserire un blocco Campo; fai clic con il pulsante destro per associare il blocco Campo selezionato.",
  },
  declaredNeverBound: {
    en: "declared, never bound",
    it: "dichiarato, mai associato",
  },
  unboundFieldTooltip: {
    en: "Declared field `{path}` is never bound.\n\nClick to insert a Field block; right-click to bind the selected Field block.",
    it: "Il campo dichiarato `{path}` non è mai associato.\n\nFai clic per inserire un blocco Campo; fai clic con il pulsante destro per associare il blocco Campo selezionato.",
  },
  groupBindings: { en: "Field bindings", it: "Campi associati" },
  groupRepeats: { en: "Repeat collections", it: "Raccolte ripetute" },
  groupConditions: { en: "Conditions", it: "Condizioni" },
  groupDataSources: { en: "Data sources", it: "Origini dati" },
  groupUnused: { en: "Declared but unused", it: "Dichiarati ma non usati" },
  rootScope: { en: "root", it: "radice" },

  // ── Problems tree ────────────────────────────────────────────────────────
  noValidationProblems: {
    en: "No validation problems.",
    it: "Nessun problema di convalida.",
  },
  emptyProblems: {
    en: "Open a reportset to see validation problems.",
    it: "Apri un reportset per vedere i problemi di convalida.",
  },
  goToBlock: { en: "Go to Block", it: "Vai al blocco" },

  // ── Actions tree: workflow stages ────────────────────────────────────────
  groupDesign: { en: "Design", it: "Progettazione" },
  groupCanvas: { en: "Canvas", it: "Area di lavoro" },
  groupImport: { en: "Import", it: "Importazione" },
  groupExport: { en: "Export", it: "Esportazione" },
  groupForms: { en: "Forms", it: "Forme" },
  groupDeploy: { en: "Deploy", it: "Distribuzione" },

  // ── Actions tree: commands ───────────────────────────────────────────────
  actionOpenDesigner: { en: "Open Designer", it: "Apri designer" },
  actionOpenDesignerDetail: {
    en: "Edit the current reportset in the visual canvas",
    it: "Modifica il reportset corrente nell'area di lavoro visiva",
  },
  actionSaveReport: { en: "Save Report", it: "Salva report" },
  actionSaveReportDetail: {
    en: "Write the current reportset to disk (Ctrl+S in the canvas)",
    it: "Scrive il reportset corrente su disco (Ctrl+S nell'area di lavoro)",
  },
  actionRevertReport: {
    en: "Revert Report from Disk",
    it: "Ripristina report dal disco",
  },
  actionRevertReportDetail: {
    en: "Reload the open reportset from disk (workbench revert)",
    it: "Ricarica il reportset aperto dal disco (ripristino dell'area di lavoro)",
  },
  actionPreviewPaged: { en: "Preview (Paged.js)", it: "Anteprima (Paged.js)" },
  actionPreviewPagedDetail: {
    en: "Paginated preview of the current reportset",
    it: "Anteprima impaginata del reportset corrente",
  },
  actionEditSampleData: { en: "Edit Sample Data", it: "Modifica dati di esempio" },
  actionEditSampleDataDetail: {
    en: "Open or generate sample-data.json for the current reportset (folder form)",
    it: "Apre o genera sample-data.json per il reportset corrente (forma in cartella)",
  },
  actionToggleGrid: {
    en: "Toggle Grid (Snap to Grid)",
    it: "Attiva/disattiva griglia (aggancia alla griglia)",
  },
  actionToggleGridDetail: {
    en: "Show/hide the grid overlay in the canvas",
    it: "Mostra/nasconde la griglia nell'area di lavoro",
  },
  actionCycleUnit: { en: "Cycle Editor Unit", it: "Cambia unità dell'editor" },
  actionCycleUnitDetail: {
    en: "Switch rulers, guides and grid between mm / cm / in / pt / px",
    it: "Passa righelli, guide e griglia tra mm / cm / in / pt / px",
  },
  actionImportCrystal: {
    en: "Import Crystal Report (.rpt)…",
    it: "Importa report Crystal (.rpt)…",
  },
  actionImportRdl: {
    en: "Import SSRS Report (.rdl)…",
    it: "Importa report SSRS (.rdl)…",
  },
  actionImportJrxml: {
    en: "Import JasperReports Report (.jrxml)…",
    it: "Importa report JasperReports (.jrxml)…",
  },
  actionImportBirt: {
    en: "Import BIRT Report Design (.rptdesign)…",
    it: "Importa progetto di report BIRT (.rptdesign)…",
  },
  actionImportFrx: {
    en: "Import FastReport Report (.frx)…",
    it: "Importa report FastReport (.frx)…",
  },
  actionImportMrt: {
    en: "Import Stimulsoft Report (.mrt)…",
    it: "Importa report Stimulsoft (.mrt)…",
  },
  actionImportRepx: {
    en: "Import DevExpress Report (.repx)…",
    it: "Importa report DevExpress (.repx)…",
  },
  actionBatchImport: {
    en: "Batch Import Legacy Reports…",
    it: "Importa report legacy in batch…",
  },
  actionBatchConvert: {
    en: "Batch Convert Legacy Reports…",
    it: "Converti report legacy in batch…",
  },
  actionExportAs: { en: "Export As…", it: "Esporta come…" },
  actionExportAsDetail: {
    en: "Export the current reportset to a template language",
    it: "Esporta il reportset corrente in un linguaggio di modello",
  },
  actionBatchExport: {
    en: "Batch Export Projects…",
    it: "Esporta progetti in batch…",
  },
  actionConvertToRptz: { en: "Pack as .rptz", it: "Compatta come .rptz" },
  actionConvertToRptzDetail: {
    en: "Pack the current reportset and remove the .rpts form after confirmation",
    it: "Compatta il reportset corrente e rimuove la forma .rpts dopo conferma",
  },
  actionConvertToRpts: { en: "Unpack .rptz to .rpts", it: "Estrai .rptz in .rpts" },
  actionConvertToRptsDetail: {
    en: "Unpack a packed reportset and remove the .rptz after confirmation",
    it: "Estrae un reportset compattato e rimuove il file .rptz dopo conferma",
  },
  actionNormalizeToFiles: {
    en: "Normalize Images to Files",
    it: "Normalizza immagini su file",
  },
  actionNormalizeToFilesDetail: {
    en: "Externalize embedded data: images under assets/ (explicit)",
    it: "Esterna i dati incorporati: immagini in assets/ (esplicito)",
  },
  actionNormalizeToEmbedded: {
    en: "Normalize Images to Embedded",
    it: "Normalizza immagini incorporate",
  },
  actionNormalizeToEmbeddedDetail: {
    en: "Embed external images as data: URIs; missing files are reported",
    it: "Incorpora le immagini esterne come URI dati: i file mancanti vengono segnalati",
  },
  actionPackageReport: {
    en: "Package Report (.rptz runtime artifact)",
    it: "Impacchetta report (artefatto runtime .rptz)",
  },
  actionBundleRuntime: {
    en: "Bundle Runtime (deployable client HTML)",
    it: "Crea bundle runtime (HTML client distribuibile)",
  },
  actionVerifyRuntimeBundle: {
    en: "Verify Runtime Bundle",
    it: "Verifica il bundle runtime",
  },
  actionBuildAll: {
    en: "Build All Reportsets",
    it: "Compila tutti i reportset",
  },

  // ── Data model explorer (D019 / DM3) ────────────────────────────────────
  emptyDataModel: {
    en: "No data model yet. Import a JSON Schema, JSON sample, XSD/XML, CSV or dataset descriptor.",
    it: "Nessun modello dati. Importa un JSON Schema, un esempio JSON, un XSD/XML, un CSV o un descrittore di dataset.",
  },
  dataModelBadge: {
    en: "Data model sources",
    it: "Origini del modello dati",
  },
  modelSourceTooltip: {
    en: "**{id}** ({kind})\n\n{description}\n\nThe model is declarative: it describes the shape and never runs a query.",
    it: "**{id}** ({kind})\n\n{description}\n\nIl modello è dichiarativo: descrive la forma e non esegue mai una query.",
  },
  modelSourceInertTooltip: {
    en: "**{id}** ({kind})\n\nDeclarative model (inert: never executed).",
    it: "**{id}** ({kind})\n\nModello dichiarativo (inerte: mai eseguito).",
  },
  modelKindObject: { en: "object", it: "oggetto" },
  modelKindArray: { en: "array", it: "elenco" },
  modelKindString: { en: "string", it: "testo" },
  modelKindNumber: { en: "number", it: "numero" },
  modelKindDate: { en: "date", it: "data" },
  modelKindBoolean: { en: "boolean", it: "booleano" },
  modelKindMixed: { en: "mixed", it: "misto" },
  modelNullable: { en: "optional", it: "facoltativo" },
  modelInsertField: { en: "Insert field", it: "Inserisci campo" },
  modelInsertCollection: { en: "Insert repeat", it: "Inserisci ripetizione" },
  modelBindField: {
    en: "Bind to selected block",
    it: "Associa al blocco selezionato",
  },
  modelGenerateSample: {
    en: "Generate sample data",
    it: "Genera dati di esempio",
  },
  modelEditModel: { en: "Edit data model", it: "Modifica modello dati" },

  // ── Batch runs tree (W3) ────────────────────────────────────────────────
  emptyBatchRuns: { en: "No batch runs yet.", it: "Nessuna esecuzione batch." },
  emptyBatchRunsNoWorkspace: {
    en: "Open a folder to see batch runs.",
    it: "Apri una cartella per vedere le esecuzioni batch.",
  },
  batchRunCorruptWarning: {
    en: "run.json is unreadable; entries.jsonl was used instead.",
    it: "run.json non è leggibile; è stato usato entries.jsonl.",
  },
  batchRunLossCount: {
    en: "{count} loss(es)",
    it: "{count} perdita/e",
  },
  batchRunLossTooltip: {
    en: "{title}\n\n{explanation}\n\n{status} · {count}\n{catalogId}",
    it: "{title}\n\n{explanation}\n\n{status} · {count}\n{catalogId}",
  },
  batchRunKindImport: { en: "Import", it: "Importazione" },
  batchRunKindExport: { en: "Export", it: "Esportazione" },
  batchRunKindConvert: { en: "Convert", it: "Conversione" },
  batchRunStatusRunning: { en: "running", it: "in corso" },
  batchRunStatusCompleted: { en: "completed", it: "completata" },
  batchRunStatusCancelled: { en: "cancelled", it: "annullata" },
  batchRunStatusFailed: { en: "failed", it: "non riuscita" },
  batchRunSummary: { en: "Summary", it: "Riepilogo" },
  batchRunCounts: {
    en: "{files} file(s) · {succeeded} succeeded · {skipped} skipped · {failed} failed · {losses} loss(es)",
    it: "{files} file · {succeeded} riusciti · {skipped} saltati · {failed} non riusciti · {losses} perdite",
  },
  batchRunCountsShort: {
    en: "{succeeded} ok · {skipped} skipped · {failed} failed · {losses} losses",
    it: "{succeeded} ok · {skipped} saltati · {failed} non riusciti · {losses} perdite",
  },
  batchRunLosses: { en: "Losses by catalog", it: "Perdite per catalogo" },
  batchRunFailures: { en: "Failed entries", it: "Voci non riuscite" },
  batchRunEntries: { en: "Entries", it: "Voci" },
  batchRunLossItem: {
    en: "{catalogId} — {status} ({count})",
    it: "{catalogId} — {status} ({count})",
  },
  batchRunEntrySucceeded: { en: "succeeded", it: "riuscito" },
  batchRunEntrySkipped: { en: "skipped", it: "saltato" },
  batchRunEntryFailed: { en: "failed", it: "non riuscito" },
  batchRunOpenRun: { en: "Open run JSON", it: "Apri JSON esecuzione" },
  batchRunOpenEntry: { en: "Open target", it: "Apri destinazione" },
  batchRunTooltipStarted: { en: "Started: {time}", it: "Avvio: {time}" },
  batchRunTooltipFinished: { en: "Finished: {time}", it: "Fine: {time}" },
  batchRunFailedBadge: {
    en: "{count} failed file(s)",
    it: "{count} file non riusciti",
  },

  // ── Formulas tree ────────────────────────────────────────────────────────
  formulasScope: {
    en: "formulas · expressions · unresolved",
    it: "formule · espressioni · non risolte",
  },
  emptyFormulas: {
    en: "Open a reportset to inspect formulas and expression bindings.",
    it: "Apri un reportset per esaminare formule ed espressioni.",
  },
  noFormulas: {
    en: "No formulas or expression bindings in this reportset.",
    it: "Nessuna formula o espressione in questo reportset.",
  },
  formulasBadge: {
    en: "Formulas and expression bindings",
    it: "Formule ed espressioni",
  },
  groupNamedFormulas: { en: "Named formulas", it: "Formule con nome" },
  groupExpressionBindings: {
    en: "Expression bindings",
    it: "Espressioni associate",
  },
  groupUnresolvedFormulas: {
    en: "Unresolved formulas",
    it: "Formule non risolte",
  },
  formulaRunSuffix: { en: " · run {index}", it: " · esecuzione {index}" },
  formulaTooltip: {
    en: "**Named formula** `{path}`\n\nType: {type}{label}\n\nDirect bindings: {count}",
    it: "**Formula con nome** `{path}`\n\nTipo: {type}{label}\n\nAssociazioni dirette: {count}",
  },
  formulaExprTooltip: {
    en: "**Expression binding** `{node}` ({kind}){run}\n\n```rhai\n{source}\n```\n\nClick to select the block; right-click to edit the Rhai source.",
    it: "**Espressione associata** `{node}` ({kind}){run}\n\n```rhai\n{source}\n```\n\nFai clic per selezionare il blocco; fai clic con il pulsante destro per modificare il sorgente Rhai.",
  },
  unresolvedFormulaTooltip: {
    en: "**Unresolved formula** `{path}` on `{node}` ({kind}){run}\n\nThe Crystal formula did not lower to Rhai, so the block still binds the formula path. There is no script body to edit — see Losses and Problems for the import record.",
    it: "**Formula non risolta** `{path}` su `{node}` ({kind}){run}\n\nLa formula Crystal non è stata tradotta in Rhai, quindi il blocco associa ancora il percorso della formula. Non c'è uno script da modificare — vedi Perdite e Problemi per il record di importazione.",
  },
} satisfies Catalog;

export type SidebarKey = keyof typeof SIDEBAR_COPY;

let locale: Locale = "en";

/** The host calls this once at activation with `vscode.env.language`. */
export function setSidebarCopyLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

/** The locale currently used by the tree providers (Problems reuses it). */
export function sidebarLocale(): Locale {
  return locale;
}

export function tSidebar(
  key: SidebarKey,
  params?: Record<string, string | number>
): string {
  return translator(SIDEBAR_COPY, locale)(key, params);
}

/** Block names/details live in the shared content dictionary (blockCopy.ts). */
export function tBlockLabel(type: BlockType, blockLocale: Locale = locale): string {
  return blockLabel(type, blockLocale);
}

export function tBlockDetail(type: BlockType, blockLocale: Locale = locale): string {
  return blockDetail(type, blockLocale);
}
