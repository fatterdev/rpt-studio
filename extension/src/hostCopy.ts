// Extension-host user-facing copy (D017 / WP31, U5): notifications, prompts,
// status bar chrome and QuickPick chrome authored by the host commands. Both
// languages live here; `en` is the fallback and stays byte-identical to the
// pre-i18n text so the existing gates keep pinning the same copy.
//
// Scope: strings authored in the host command layer (extension.ts, batch.ts,
// designerPanel.ts, designerEditor.ts, previewPanel.ts, runtimeBundle.ts).
// Content dictionaries owned elsewhere (block labels/help, loss descriptions,
// guided forms) are localized in a separate content pass; lower-layer exception
// messages may stay English.
import { Catalog, Locale, resolveLocale, translator } from "./i18n";

export const HOST_COPY = {
  // ── shared prefixes, workspace gates and actions ─────────────────────────
  errorPrefixed: { en: "rpt-studio: {message}", it: "rpt-studio: {message}" },
  openFolderFirst: {
    en: "rpt-studio: open a folder first.",
    it: "rpt-studio: apri prima una cartella.",
  },
  noReportsetPublish: {
    en: "rpt-studio: no reportset found. Publish from the designer first.",
    it: "rpt-studio: nessun reportset trovato. Pubblica prima dal designer.",
  },
  noReportset: {
    en: "rpt-studio: no reportset found.",
    it: "rpt-studio: nessun reportset trovato.",
  },
  actionImport: { en: "Import", it: "Importa" },
  actionOverwrite: { en: "Overwrite", it: "Sovrascrivi" },
  actionReplace: { en: "Replace", it: "Sostituisci" },
  actionRemove: { en: "Remove", it: "Rimuovi" },
  actionUnpack: { en: "Unpack", it: "Estrai" },
  actionUnpackEllipsis: { en: "Unpack…", it: "Estrai…" },
  actionPromote: { en: "Promote", it: "Promuovi" },
  actionSkip: { en: "Skip", it: "Salta" },
  actionResolve: { en: "Resolve…", it: "Risolvi…" },
  actionOpenDesigner: { en: "Open Designer", it: "Apri designer" },
  actionNewReportset: { en: "New Reportset", it: "Nuovo reportset" },
  actionRevert: { en: "Revert", it: "Ripristina" },
  actionKeepMyChanges: { en: "Keep My Changes", it: "Mantieni le mie modifiche" },
  actionShowDetails: { en: "Show details", it: "Mostra dettagli" },
  actionOpenLosses: { en: "Show Losses", it: "Mostra perdite" },
  actionCopyDiagnostics: { en: "Copy diagnostics", it: "Copia diagnostica" },
  actionOpenLogFolder: { en: "Open log folder", it: "Apri cartella dei log" },
  actionDeleteOtherForm: {
    en: "Delete the other form",
    it: "Elimina l'altro formato",
  },

  // ── sidebar layout presets (W6) ──────────────────────────────────────────
  layoutPickPlaceholder: {
    en: "rpt-studio: choose sidebar layout",
    it: "rpt-studio: scegli il layout della barra laterale",
  },
  layoutCurrent: { en: "current", it: "corrente" },
  layoutAuthorLabel: { en: "Author", it: "Autore" },
  layoutAuthorDescription: {
    en: "Design reports: Toolbox, Outline, Bindings, Props and the data model when present",
    it: "Progetta report: Strumenti, Struttura, Associazioni, Proprietà e modello dati quando presente",
  },
  layoutImportLabel: { en: "Import-Migrate", it: "Importa e migra" },
  layoutImportDescription: {
    en: "Import legacy reports and review losses, problems, actions and batch runs",
    it: "Importa report legacy e controlla perdite, problemi, azioni ed esecuzioni batch",
  },
  layoutDataLabel: { en: "Data", it: "Dati" },
  layoutDataDescription: {
    en: "Work on the data model, bindings and losses",
    it: "Lavora su modello dati, associazioni e perdite",
  },
  layoutAllLabel: { en: "All", it: "Tutto" },
  layoutAllDescription: {
    en: "Show every view (VS Code view customization still applies)",
    it: "Mostra tutte le viste (la personalizzazione delle viste di VS Code resta attiva)",
  },

  // ── image assets (D020 / WP33) ───────────────────────────────────────────
  assetChooseTitle: { en: "Choose an image", it: "Scegli un'immagine" },
  assetFilterImages: { en: "Images", it: "Immagini" },
  assetFilterAll: { en: "All files", it: "Tutti i file" },
  assetNoDesigner: {
    en: "rpt-studio: open a reportset in the designer first.",
    it: "rpt-studio: apri prima un reportset nel designer.",
  },
  assetSelectImage: {
    en: "rpt-studio: select an Image block first.",
    it: "rpt-studio: seleziona prima un blocco Immagine.",
  },
  assetAddFailed: {
    en: "rpt-studio: could not add the image — {message}",
    it: "rpt-studio: impossibile aggiungere l'immagine — {message}",
  },
  assetAdded: {
    en: "rpt-studio: added {path}.",
    it: "rpt-studio: aggiunta {path}.",
  },
  assetReused: {
    en: "rpt-studio: this image is already in the reportset as {path}.",
    it: "rpt-studio: questa immagine è già nel reportset come {path}.",
  },
  assetDeletePrompt: {
    en: "Delete {path} from the reportset?",
    it: "Eliminare {path} dal reportset?",
  },
  assetDeleteReferenced: {
    en: "{count} block(s) use this image. Delete it anyway? They will show a missing-image problem.",
    it: "{count} blocco/i usano questa immagine. Eliminarla comunque? Mostreranno un problema di immagine mancante.",
  },
  assetDeleted: {
    en: "rpt-studio: deleted {path}.",
    it: "rpt-studio: eliminata {path}.",
  },
  assetNoSource: {
    en: "rpt-studio: this Image block has no file yet.",
    it: "rpt-studio: questo blocco Immagine non ha ancora un file.",
  },
  assetRevealSealed: {
    en: "rpt-studio: the sealed reportset has no files to reveal; unpack it first.",
    it: "rpt-studio: il reportset sigillato non ha file da mostrare; estrailo prima.",
  },
  undoSetImageSource: { en: "Set image", it: "Imposta immagine" },
  assetPdfUnsafe: {
    en: "rpt-studio: {format} images render in HTML but not in PDF. Use PNG, JPEG or BMP for PDF output.",
    it: "rpt-studio: le immagini {format} vengono visualizzate in HTML ma non nel PDF. Usa PNG, JPEG o BMP per il PDF.",
  },

  // ── project models and shared sample (D021 / W5) ────────────────────────
  modelRefProblems: {
    en: "rpt-studio: {reportset} has {count} project model reference problem(s) — {message}",
    it: "rpt-studio: {reportset} ha {count} problema/i di riferimento al modello del progetto — {message}",
  },
  modelRefProblemsShort: {
    en: "{count} project model reference problem(s): {message}",
    it: "{count} problema/i di riferimento al modello del progetto: {message}",
  },
  projectSampleInvalid: {
    en: "rpt-studio: the project shared sample data is invalid — {message}",
    it: "rpt-studio: i dati di esempio condivisi del progetto non sono validi — {message}",
  },
  batchProjectCreated: {
    en: "rpt-studio: created the project manifest in {path} (models/ and shared sample-data.json).",
    it: "rpt-studio: creato il manifest di progetto in {path} (models/ e sample-data.json condiviso).",
  },

  // ── project configuration (D020 / WP34) ─────────────────────────────────
  configOverwritePrompt: {
    en: "rpt-studio: {path} already exists. Overwrite it?",
    it: "rpt-studio: {path} esiste già. Sovrascriverlo?",
  },
  configCreated: {
    en: "rpt-studio: wrote {path}.",
    it: "rpt-studio: scritto {path}.",
  },

  // ── starter wizard (D020 / WP35) ────────────────────────────────────────
  starterPick: { en: "Choose how to start", it: "Scegli come iniziare" },
  starterBlank: { en: "Blank report", it: "Report vuoto" },
  starterBlankDescription: {
    en: "A blank A4 page (the current behaviour)",
    it: "Una pagina A4 vuota (il comportamento attuale)",
  },
  starterSample: { en: "From sample JSON", it: "Da un sample JSON" },
  starterSampleDescription: {
    en: "Infer the data model from a JSON sample and generate fields, repeats and tables",
    it: "Deduce il modello dati da un sample JSON e genera campi, ripetizioni e tabelle",
  },
  starterModel: { en: "From data model", it: "Da un modello dati" },
  starterModelDescription: {
    en: "Import a JSON Schema, XSD/XML, CSV/TSV or dataset descriptor (or reuse the open reportset's model)",
    it: "Importa un JSON Schema, XSD/XML, CSV/TSV o descrittore dataset (o riusa il modello del reportset aperto)",
  },
  starterTemplate: { en: "From starter template", it: "Da un modello di partenza" },
  starterTemplateDescription: {
    en: "Invoice, statement or list",
    it: "Fattura, estratto conto o elenco",
  },
  starterPickModel: { en: "Choose the model source", it: "Scegli la sorgente del modello" },
  starterUseOpenModel: {
    en: "Use the model from the open reportset ({id})",
    it: "Usa il modello del reportset aperto ({id})",
  },
  starterImportModel: { en: "Import a model file…", it: "Importa un file di modello…" },
  starterModelFilter: { en: "Data model files", it: "File di modello dati" },
  starterSampleFilter: { en: "JSON sample", it: "Sample JSON" },
  starterPickTemplate: { en: "Choose a starter template", it: "Scegli un modello di partenza" },
  starterNoTemplates: {
    en: "rpt-studio: no starter templates are installed.",
    it: "rpt-studio: nessun modello di partenza installato.",
  },
  starterImportFailed: {
    en: "rpt-studio: could not read the data model — {message}",
    it: "rpt-studio: impossibile leggere il modello dati — {message}",
  },
  starterInvalid: {
    en: "rpt-studio: the generated starter is invalid ({count} error(s)) — {message}",
    it: "rpt-studio: il modello generato non è valido ({count} errore/i) — {message}",
  },
  starterNotes: {
    en: "rpt-studio: the starter has {count} note(s); see the rpt-studio output channel.",
    it: "rpt-studio: il modello di partenza ha {count} nota/e; vedi il canale di output rpt-studio.",
  },

  // ── CodeLens (D020 / WP36) ──────────────────────────────────────────────
  lensNewReportset: { en: "New reportset here", it: "Nuovo reportset qui" },
  lensOpenBundle: { en: "Open bundle folder", it: "Apri la cartella del bundle" },
  lensOpenDesigner: { en: "Open Designer", it: "Apri designer" },
  lensPreview: { en: "Preview", it: "Anteprima" },
  lensExport: { en: "Export", it: "Esporta" },
  lensBundle: { en: "Bundle Runtime", it: "Crea bundle runtime" },

  // ── runtime bundle verification (D020 / WP37) ───────────────────────────
  actionOpenBundleFolder: { en: "Open bundle folder", it: "Apri la cartella del bundle" },
  runtimeVerifyMissing: {
    en: "rpt-studio: no runtime bundle at {path}; run Bundle Runtime first.",
    it: "rpt-studio: nessun bundle runtime in {path}; esegui prima Crea bundle runtime.",
  },
  runtimeVerifyOk: {
    en: "rpt-studio: runtime bundle OK — {pages} page(s), {bytes} PDF bytes, {warnings} warning(s).",
    it: "rpt-studio: bundle runtime OK — {pages} pagina/e, {bytes} byte PDF, {warnings} avviso/i.",
  },
  runtimeVerifyFailed: {
    en: "rpt-studio: runtime verification failed ({count} error(s)) — {message}",
    it: "rpt-studio: verifica del bundle non riuscita ({count} errore/i) — {message}",
  },
  runtimeVerifyWarnings: {
    en: "rpt-studio: the runtime bundle rendered with {count} warning(s); see the rpt-studio output channel.",
    it: "rpt-studio: il bundle runtime ha generato {count} avviso/i; vedi il canale di output rpt-studio.",
  },
  runtimeVerifyRemote: {
    en: "rpt-studio: index.html still loads a remote script; the default bundle is offline.",
    it: "rpt-studio: index.html carica ancora uno script remoto; il bundle predefinito è offline.",
  },
  runtimeVerifySealedMismatch: {
    en: "rpt-studio: template.rptz does not carry the same manifest as template.rpts.",
    it: "rpt-studio: template.rptz non contiene lo stesso manifest di template.rpts.",
  },
  runtimeVerifySealedFailed: {
    en: "rpt-studio: template.rptz does not render ({count} error(s)): {message}",
    it: "rpt-studio: template.rptz non si renderizza ({count} errore/i): {message}",
  },

  // ── build all (D020 / WP38) ─────────────────────────────────────────────
  buildAllDirtyTitle: { en: "Unsaved changes", it: "Modifiche non salvate" },
  buildAllDirtyPrompt: {
    en: "Some editors under the build root have unsaved changes ({count}). Save all and build?",
    it: "Alcuni editor nella radice di build hanno modifiche non salvate ({count}). Salvare tutto e compilare?",
  },
  actionSaveAndBuild: { en: "Save and Build", it: "Salva e compila" },
  actionCancel: { en: "Cancel", it: "Annulla" },
  buildAllSaveFailed: {
    en: "rpt-studio: could not save {paths}; build cancelled.",
    it: "rpt-studio: impossibile salvare {paths}; compilazione annullata.",
  },
  buildAllPickTarget: {
    en: "Build target — {count} reportsets found",
    it: "Target di compilazione — {count} reportset trovati",
  },
  buildAllHtml: { en: "HTML", it: "HTML" },
  buildAllHtmlDescription: {
    en: "Static HTML site with the runtime bundle",
    it: "Sito HTML statico con il bundle runtime",
  },
  buildAllHtmlPdf: { en: "HTML + PDF", it: "HTML + PDF" },
  buildAllPdfDescription: {
    en: "Also write each report's byte-direct PDF",
    it: "Scrive anche il PDF byte-direct di ogni report",
  },
  buildAllProgress: { en: "Building reportsets", it: "Compilazione dei reportset" },
  buildAllNothing: {
    en: "rpt-studio: no reportsets found under the build root.",
    it: "rpt-studio: nessun reportset trovato nella radice di build.",
  },
  buildAllAmbiguous: {
    en: "the same id exists in two forms; resolve the ambiguity first",
    it: "lo stesso id esiste in due formati; risolvi prima l'ambiguità",
  },
  buildAllCollision: {
    en: "rpt-studio: two reportsets produce the same output folder: {ids}. Rename one meta.name.",
    it: "rpt-studio: due reportset producono la stessa cartella di output: {ids}. Rinomina un meta.name.",
  },
  buildAllInvalidIr: {
    en: "invalid IR: {message}",
    it: "IR non valido: {message}",
  },
  buildAllMissingAssets: {
    en: "missing assets: {paths}",
    it: "asset mancanti: {paths}",
  },
  buildAllPdfFailed: {
    en: "HTML built; PDF failed: {message}",
    it: "HTML compilato; PDF non riuscito: {message}",
  },
  buildAllDone: {
    en: "rpt-studio: build-all — {built} built, {failed} failed, {skipped} skipped.",
    it: "rpt-studio: build-all — {built} compilati, {failed} falliti, {skipped} saltati.",
  },
  buildAllCancelled: {
    en: "rpt-studio: build cancelled — {built} built, {remaining} not built.",
    it: "rpt-studio: compilazione annullata — {built} compilati, {remaining} non compilati.",
  },
  buildAllFailed: {
    en: "rpt-studio: build-all failed — {message}",
    it: "rpt-studio: build-all non riuscito — {message}",
  },
  actionOpenSiteFolder: { en: "Open site folder", it: "Apri la cartella del sito" },
  actionShowLog: { en: "Show log", it: "Mostra log" },

  // ── export ───────────────────────────────────────────────────────────────
  exportChooseTarget: {
    en: "rpt-studio: choose export target",
    it: "rpt-studio: scegli il target di esportazione",
  },
  exportFailed: {
    en: "rpt-studio: export failed — {message}",
    it: "rpt-studio: esportazione non riuscita — {message}",
  },
  exportUnsafePath: {
    en: "exporter returned an unsafe path: {path}",
    it: "l'esportatore ha restituito un percorso non sicuro: {path}",
  },

  // ── import ───────────────────────────────────────────────────────────────
  importFailed: {
    en: "rpt-studio: import failed — {message}",
    it: "rpt-studio: importazione non riuscita — {message}",
  },
  importReservedStem: {
    en: 'rpt-studio: imported as "report-import" — "report" is reserved for the legacy report.rpts layout.',
    it: 'rpt-studio: importato come "report-import" — "report" è riservato al layout legacy report.rpts.',
  },
  importOverwritePrompt: {
    en: "rpt-studio: {path} already exists. Overwrite with the import?",
    it: "rpt-studio: {path} esiste già. Sovrascrivere con l'importazione?",
  },
  importDoneClean: {
    en: "rpt-studio: imported {source} cleanly.",
    it: "rpt-studio: {source} importato senza perdite.",
  },
  aiImportProgress: {
    en: "rpt-studio: AI-assisted import of {source}…",
    it: "rpt-studio: importazione assistita AI di {source}…",
  },
  aiImportDone: {
    en: "rpt-studio: AI-assisted import of {source} finished - {rounds} round(s), {resolved} loss(es) resolved, {open} open loss(es) left.",
    it: "rpt-studio: importazione assistita AI di {source} completata - {rounds} ciclo/i, {resolved} perdita/e risolta/e, {open} perdita/e aperta/e rimasta/e.",
  },
  aiImportFailed: {
    en: "rpt-studio: AI-assisted import failed - {message}",
    it: "rpt-studio: importazione assistita AI non riuscita - {message}",
  },
  aiImportOpenReport: {
    en: "Open AI import report",
    it: "Apri report importazione AI",
  },
  importDoneWithLosses: {
    en: "rpt-studio: imported {source} with {count} loss note(s). See import-report.json for the full list.",
    it: "rpt-studio: {source} importato con {count} nota/e di perdita. Vedi import-report.json per l'elenco completo.",
  },
  importNotRecognized: {
    en: "not a {importer} — {reason}",
    it: "non è un file {importer} — {reason}",
  },
  importUnrecognizedInput: {
    en: "unrecognized input",
    it: "input non riconosciuto",
  },
  importFilterCrystal: { en: "Crystal Reports", it: "Report Crystal" },
  importFilterRdl: { en: "SSRS Reports", it: "Report SSRS" },
  importFilterJrxml: { en: "JasperReports", it: "JasperReports" },
  importFilterBirt: { en: "Eclipse BIRT", it: "Eclipse BIRT" },
  importFilterFrx: { en: "FastReport", it: "FastReport" },
  importFilterMrt: { en: "Stimulsoft", it: "Stimulsoft" },
  importFilterRepx: { en: "DevExpress", it: "DevExpress" },

  // ── runtime bundle ───────────────────────────────────────────────────────
  runtimeNotBuilt: {
    en: 'rpt-studio: runtime package is not built ({message}). Run "npm run build:runtime" in the repository.',
    it: 'rpt-studio: il pacchetto runtime non è compilato ({message}). Esegui "npm run build:runtime" nel repository.',
  },
  runtimeBundleFailed: {
    en: "rpt-studio: cannot bundle the report — {message}",
    it: "rpt-studio: impossibile creare il bundle del report — {message}",
  },
  runtimeBundleDone: {
    en: "rpt-studio: runtime bundle written to export/runtime/ (template.rpts + template.rptz; serve over HTTP and open index.html).",
    it: "rpt-studio: bundle runtime scritto in export/runtime/ (template.rpts + template.rptz; servilo via HTTP e apri index.html).",
  },

  // ── reportset lifecycle ──────────────────────────────────────────────────
  reportsetOpenFailed: {
    en: "rpt-studio: cannot open the reportset — {message}",
    it: "rpt-studio: impossibile aprire il reportset — {message}",
  },
  reportsetPackageFailed: {
    en: "rpt-studio: cannot package the report — {message}",
    it: "rpt-studio: impossibile compattare il report — {message}",
  },
  reportsetNothingToConvert: {
    en: "rpt-studio: no reportset to convert.",
    it: "rpt-studio: nessun reportset da convertire.",
  },
  reportsetReplaceSealedPrompt: {
    en: "Replace {path} and remove the {form}?",
    it: "Sostituire {path} e rimuovere {form}?",
  },
  reportsetPackFailed: {
    en: 'rpt-studio: cannot pack "{id}" — {message}',
    it: 'rpt-studio: impossibile compattare "{id}" — {message}',
  },
  reportsetNotPacked: {
    en: "rpt-studio: the current reportset is not a packed .rptz file.",
    it: "rpt-studio: il reportset corrente non è un file .rptz compattato.",
  },
  reportsetUnpackFailed: {
    en: 'rpt-studio: cannot unpack "{id}" — {message}',
    it: 'rpt-studio: impossibile estrarre "{id}" — {message}',
  },
  reportsetNothingToNormalize: {
    en: "rpt-studio: no reportset to normalize.",
    it: "rpt-studio: nessun reportset da normalizzare.",
  },
  reportsetNormalizeFilesFailed: {
    en: "rpt-studio: normalize to files failed — {message}",
    it: "rpt-studio: normalizzazione su file non riuscita — {message}",
  },
  reportsetNormalizeEmbeddedFailed: {
    en: "rpt-studio: normalize to embedded failed — {message}",
    it: "rpt-studio: normalizzazione incorporata non riuscita — {message}",
  },
  reportsetNothingForSampleData: {
    en: "rpt-studio: no reportset to edit sample data for.",
    it: "rpt-studio: nessun reportset di cui modificare i dati di esempio.",
  },
  reportsetSampleDataInvalid: {
    en: "rpt-studio: {file} is not valid JSON — opening it for repair ({message}).",
    it: "rpt-studio: {file} non è JSON valido — lo apro per la correzione ({message}).",
  },
  reportsetSampleDataGenerated: {
    en: "rpt-studio: generated sample-data.json from the declared fields and repeats.",
    it: "rpt-studio: generato sample-data.json dai campi e dalle ripetizioni dichiarati.",
  },
  reportsetEditSampleDataFailed: {
    en: "rpt-studio: cannot edit sample data — {message}",
    it: "rpt-studio: impossibile modificare i dati di esempio — {message}",
  },
  reportsetNamePrompt: {
    en: "rpt-studio: new reportset name",
    it: "rpt-studio: nome del nuovo reportset",
  },
  reportsetNamePlaceholder: { en: "my-report", it: "mio-report" },
  reportsetReservedName: {
    en: 'rpt-studio: "report" is reserved for the legacy report.rpts layout — choose another name.',
    it: 'rpt-studio: "report" è riservato al layout legacy report.rpts — scegli un altro nome.',
  },
  reportsetExists: {
    en: "rpt-studio: {path} already exists.",
    it: "rpt-studio: {path} esiste già.",
  },
  reportsetSealedExists: {
    en: "rpt-studio: {id}.rptz already exists beside the new manifest; choose another name or resolve the forms first.",
    it: "rpt-studio: {id}.rptz esiste già accanto al nuovo manifest; scegli un altro nome o risolvi prima i formati.",
  },
  reportsetNoAmbiguity: {
    en: "rpt-studio: no reportset exists in two forms.",
    it: "rpt-studio: nessun reportset esiste in due formati.",
  },

  // ── designer commands and panel ──────────────────────────────────────────
  designerNeedsReportset: {
    en: "rpt-studio: the designer edits a reportset. Create one first.",
    it: "rpt-studio: il designer modifica un reportset. Creane prima uno.",
  },
  designerOpenToInsertField: {
    en: "rpt-studio: open the designer to insert a field.",
    it: "rpt-studio: apri il designer per inserire un campo.",
  },
  designerOpenToBindField: {
    en: "rpt-studio: open the designer to bind a field.",
    it: "rpt-studio: apri il designer per associare un campo.",
  },
  designerOpenToInsertModel: {
    en: "rpt-studio: open the designer to insert data model content.",
    it: "rpt-studio: apri il designer per inserire contenuto dal modello dati.",
  },
  designerOpenToSwitchView: {
    en: "rpt-studio: open the designer to switch design/data view.",
    it: "rpt-studio: apri il designer per passare dalla vista di progettazione a quella dati.",
  },
  designerOpenToSave: {
    en: "rpt-studio: open the designer to save the report.",
    it: "rpt-studio: apri il designer per salvare il report.",
  },
  designerOpenToRevert: {
    en: "rpt-studio: open the designer to revert the report.",
    it: "rpt-studio: apri il designer per ripristinare il report.",
  },
  designerOpenToInsertBlocks: {
    en: "rpt-studio: open the designer to insert blocks.",
    it: "rpt-studio: apri il designer per inserire blocchi.",
  },
  designerClosedReason: {
    en: "the designer is closed",
    it: "il designer è chiuso",
  },
  designerExpressionUnavailable: {
    en: "expression engine unavailable: {message}",
    it: "motore delle espressioni non disponibile: {message}",
  },
  designerScriptNoCompile: {
    en: "script does not compile: {message}",
    it: "lo script non viene compilato: {message}",
  },
  designerUnknownPaginationError: {
    en: "unknown pagination error",
    it: "errore di impaginazione sconosciuto",
  },
  designerPaginationFailed: {
    en: "rpt-studio: pagination failed — the canvas keeps the last good pages.",
    it: "rpt-studio: impaginazione non riuscita — l'area di lavoro mantiene le ultime pagine valide.",
  },
  designerChunkFailedLog: {
    en: "[canvas] chunk failed: {message}",
    it: "[canvas] impaginazione non riuscita: {message}",
  },

  // ── field picking and binding ────────────────────────────────────────────
  fieldNoneDeclared: {
    en: "rpt-studio: no declared fields yet — declare fields in the data view first.",
    it: "rpt-studio: nessun campo dichiarato — dichiara prima i campi nella vista dati.",
  },
  fieldInsertPlaceholder: {
    en: "Insert a Field block bound to…",
    it: "Inserisci un blocco Campo associato a…",
  },
  fieldBindPlaceholder: {
    en: "Bind the selected block to…",
    it: "Associa il blocco selezionato a…",
  },
  fieldSelectBindable: {
    en: "rpt-studio: select a Field, Checkbox or Barcode block to bind a data field.",
    it: "rpt-studio: seleziona un blocco Campo, Casella di controllo o Codice a barre per associare un campo dati.",
  },

  // ── block editing (Outline) and undo labels ──────────────────────────────
  blockRenamePrompt: {
    en: "Name shown in the outline",
    it: "Nome mostrato nella struttura",
  },
  blockRenamePlaceholder: {
    en: "Leave empty to use the automatic name",
    it: "Lascia vuoto per usare il nome automatico",
  },
  undoInsert: { en: "Insert {block}", it: "Inserisci {block}" },
  undoEditProperties: { en: "Edit properties", it: "Modifica proprietà" },
  undoMoveBlock: { en: "Move block", it: "Sposta blocco" },
  undoDeleteBlock: { en: "Delete block", it: "Elimina blocco" },
  undoDuplicateBlock: { en: "Duplicate block", it: "Duplica blocco" },
  undoWrap: { en: "Wrap in {block}", it: "Racchiudi in {block}" },
  undoResolveLoss: { en: "Resolve loss", it: "Risolvi perdita" },
  undoEdit: { en: "Edit", it: "Modifica" },
  undoBindField: { en: "Bind field", it: "Associa campo" },
  undoRenameBlock: { en: "Rename block", it: "Rinomina blocco" },
  undoWrapInRepeat: { en: "Wrap in Repeat", it: "Racchiudi in Ripetizione" },

  // ── repeat wrapping ──────────────────────────────────────────────────────
  repeatExistingCollection: {
    en: "existing collection",
    it: "raccolta esistente",
  },
  repeatEnterPath: { en: "Enter a path…", it: "Inserisci un percorso…" },
  repeatNewCollection: {
    en: "a collection not used yet",
    it: "una raccolta non ancora usata",
  },
  repeatCollectionPrompt: {
    en: "Which collection should the new repeat iterate?",
    it: "Quale raccolta deve iterare la nuova ripetizione?",
  },
  repeatCollectionPathPrompt: {
    en: "Collection path",
    it: "Percorso della raccolta",
  },
  repeatCollectionPathPlaceholder: { en: "items", it: "items" },
  repeatAliasPrompt: {
    en: "Item name inside the repeat",
    it: "Nome dell'elemento nella ripetizione",
  },

  // ── canvas insert QuickPick ──────────────────────────────────────────────
  insertBlocksSeparator: { en: "Blocks", it: "Blocchi" },
  insertFieldsSeparator: { en: "Fields", it: "Campi" },
  insertNoFields: {
    en: "No declared fields yet",
    it: "Nessun campo dichiarato",
  },
  insertNoFieldsDescription: {
    en: "declare fields in the data view",
    it: "dichiara i campi nella vista dati",
  },
  insertPlaceholder: {
    en: "Insert a block or a field",
    it: "Inserisci un blocco o un campo",
  },

  // ── ambiguity resolution ─────────────────────────────────────────────────
  ambiguityKeepRpts: {
    en: "Keep .rpts (delete .rptz)",
    it: "Mantieni .rpts (elimina .rptz)",
  },
  ambiguityKeepSealed: {
    en: "Keep .rptz (delete .rpts)",
    it: "Mantieni .rptz (elimina .rpts)",
  },
  ambiguityPickPlaceholder: {
    en: 'rpt-studio: "{id}" exists in two forms',
    it: 'rpt-studio: "{id}" esiste in due formati',
  },
  ambiguityConfirm: {
    en: "Keep {a} or {b}? The other form is deleted.",
    it: "Conservare {a} o {b}? L'altro formato viene eliminato.",
  },
  ambiguityKeptSealed: {
    en: 'rpt-studio: kept the packed "{id}.rptz".',
    it: 'rpt-studio: mantenuto il file compattato "{id}.rptz".',
  },
  ambiguityKeptRpts: {
    en: 'rpt-studio: kept "{id}.rpts".',
    it: 'rpt-studio: mantenuto "{id}.rpts".',
  },

  // ── batch workflows ──────────────────────────────────────────────────────
  batchOverwritePolicyPrompt: {
    en: "rpt-studio: {label} already exists. How should existing batch outputs be handled?",
    it: "rpt-studio: {label} esiste già. Come gestire gli output batch esistenti?",
  },
  batchOverwriteAll: { en: "Overwrite all", it: "Sovrascrivi tutto" },
  batchSkipAll: { en: "Skip all", it: "Salta tutto" },
  batchAskEach: { en: "Ask each", it: "Chiedi ogni volta" },
  batchOverwritePrompt: {
    en: "rpt-studio: overwrite {label}?",
    it: "rpt-studio: sovrascrivere {label}?",
  },
  batchCancelledSuffix: {
    en: " (cancelled — partial report written)",
    it: " (annullato — report parziale scritto)",
  },
  batchSummary: {
    en: "rpt-studio: batch {action} finished{cancelled} — {files} file(s): {succeeded} succeeded, {skipped} skipped, {failed} failed, {losses} loss(es).",
    it: "rpt-studio: {action} batch terminata{cancelled} — {files} file: {succeeded} riusciti, {skipped} saltati, {failed} non riusciti, {losses} perdite.",
  },
  batchOpenReport: { en: "Open batch report", it: "Apri report batch" },
  batchActionImport: { en: "import", it: "importazione" },
  batchActionExport: { en: "export", it: "esportazione" },
  batchActionConvert: { en: "convert", it: "conversione" },
  batchChooseTargets: {
    en: "rpt-studio: choose export targets",
    it: "rpt-studio: scegli i target di esportazione",
  },
  batchAddToBatch: { en: "Add to batch", it: "Aggiungi al batch" },
  batchImportTitle: {
    en: "rpt-studio: batch import legacy reports",
    it: "rpt-studio: importazione batch di report legacy",
  },
  batchImportProgress: {
    en: "rpt-studio: batch import",
    it: "rpt-studio: importazione batch",
  },
  batchProgress: {
    en: "{name} ({index}/{total}) — {succeeded} ok, {failed} failed",
    it: "{name} ({index}/{total}) — {succeeded} ok, {failed} non riusciti",
  },
  batchSourcePickerTitle: {
    en: "rpt-studio: choose batch sources",
    it: "rpt-studio: scegli le sorgenti del batch",
  },
  batchSelectFiles: { en: "Select files…", it: "Seleziona file…" },
  batchSelectFilesDescription: {
    en: "Pick one or more legacy report files",
    it: "Scegli uno o più file di report legacy",
  },
  batchSelectFolder: { en: "Select folder…", it: "Seleziona cartella…" },
  batchSelectFolderDescription: {
    en: "Recursively include every supported report in the folder",
    it: "Includi ricorsivamente ogni report supportato nella cartella",
  },
  batchFolderPickTitle: {
    en: "rpt-studio: choose a folder of legacy reports",
    it: "rpt-studio: scegli una cartella di report legacy",
  },
  batchNoSources: {
    en: "rpt-studio: no supported legacy reports found in the selected folder.",
    it: "rpt-studio: nessun report legacy supportato trovato nella cartella selezionata.",
  },
  batchResumeAction: {
    en: "Resume previous run",
    it: "Riprendi esecuzione precedente",
  },
  batchStartNewAction: { en: "Start a new run", it: "Avvia una nuova esecuzione" },
  batchResumeOffer: {
    en: "{action} — {count} completed file(s) will be skipped",
    it: "{action} — {count} file già completati verranno saltati",
  },
  batchResumePlaceholder: {
    en: "rpt-studio: resume the interrupted batch run?",
    it: "rpt-studio: riprendere l'esecuzione batch interrotta?",
  },
  batchResumeIrMissing: {
    en: "rpt-studio: cannot resume — the existing project IR is missing: {path}",
    it: "rpt-studio: impossibile riprendere — manca l'IR del progetto esistente: {path}",
  },
  batchNoImporter: {
    en: "no importer recognized this file",
    it: "nessun importatore ha riconosciuto questo file",
  },
  batchNoReportsets: {
    en: "rpt-studio: no reportsets found (workspace root or {dir}/*/<stem>.rpts, {dir}/*.rptz). Import reports first.",
    it: "rpt-studio: nessun reportset trovato (radice del workspace o {dir}/*/<stem>.rpts, {dir}/*.rptz). Importa prima dei report.",
  },
  batchChooseProjects: {
    en: "rpt-studio: choose projects to export",
    it: "rpt-studio: scegli i progetti da esportare",
  },
  batchExportProgress: {
    en: "rpt-studio: batch export",
    it: "rpt-studio: esportazione batch",
  },
  batchProgressArrow: {
    en: "{label} → {exporter} ({index}/{total}) — {succeeded} ok, {failed} failed",
    it: "{label} → {exporter} ({index}/{total}) — {succeeded} ok, {failed} non riusciti",
  },
  batchConvertTitle: {
    en: "rpt-studio: batch convert legacy reports → templates",
    it: "rpt-studio: conversione batch di report legacy → template",
  },
  batchConvertProgress: {
    en: "rpt-studio: batch convert",
    it: "rpt-studio: conversione batch",
  },

  // ── status bar and precision menu ────────────────────────────────────────
  statusModeData: { en: "$(eye) Data", it: "$(eye) Dati" },
  statusModeDesign: { en: "$(pencil) Design", it: "$(pencil) Progettazione" },
  statusDataTooltip: {
    en: "rpt-studio: data view — click for design view (Ctrl+Alt+D)",
    it: "rpt-studio: vista dati — fai clic per la vista di progettazione (Ctrl+Alt+D)",
  },
  statusDesignTooltip: {
    en: "rpt-studio: design view — click for data view (Ctrl+Alt+D)",
    it: "rpt-studio: vista di progettazione — fai clic per la vista dati (Ctrl+Alt+D)",
  },
  statusPrecisionTooltip: {
    en: "rpt-studio: canvas precision — unit, grid, rulers, smart guides",
    it: "rpt-studio: precisione dell'area di lavoro — unità, griglia, righelli, guide intelligenti",
  },
  statusGridOn: {
    en: "$(layout-panel) {size} {unit}",
    it: "$(layout-panel) {size} {unit}",
  },
  statusGridOff: { en: "$(layout-panel) Grid off", it: "$(layout-panel) Griglia disattivata" },
  statusGridTooltip: {
    en: "**Snap to Grid**: {state} — step {size} {unit}\n\nClick to toggle (also `Ctrl+Alt+G` in the canvas).",
    it: "**Aggancia alla griglia**: {state} — passo {size} {unit}\n\nFai clic per attivare o disattivare (anche `Ctrl+Alt+G` nell'area di lavoro).",
  },
  statusOn: { en: "on", it: "sì" },
  statusOff: { en: "off", it: "no" },
  statusUnitSet: {
    en: "rpt-studio: editor unit set to {unit}.",
    it: "rpt-studio: unità dell'editor impostata su {unit}.",
  },
  sampleDataInvalidKeepsLast: {
    en: "rpt-studio: sample-data.json is not valid JSON — the data view keeps the last good data ({message}).",
    it: "rpt-studio: sample-data.json non è JSON valido — la vista dati mantiene gli ultimi dati validi ({message}).",
  },
  gridStepPrompt: {
    en: "rpt-studio: grid step in {unit}",
    it: "rpt-studio: passo della griglia in {unit}",
  },
  gridPositiveNumber: {
    en: "Enter a positive number",
    it: "Inserisci un numero positivo",
  },
  precisionUnitLabel: {
    en: "$(symbol-ruler) Unit: {unit}",
    it: "$(symbol-ruler) Unità: {unit}",
  },
  precisionUnitDescription: {
    en: "Cycle mm → cm → in → pt → px (Ctrl+Alt+M)",
    it: "Cicla mm → cm → in → pt → px (Ctrl+Alt+M)",
  },
  precisionGridLabel: {
    en: "$(layout-panel) Snap to Grid: {state}",
    it: "$(layout-panel) Aggancia alla griglia: {state}",
  },
  precisionGridDescription: {
    en: "Step {size} {unit} (Ctrl+Alt+G)",
    it: "Passo {size} {unit} (Ctrl+Alt+G)",
  },
  precisionSetGridStep: {
    en: "$(pencil) Set Grid Step…",
    it: "$(pencil) Imposta passo griglia…",
  },
  precisionSetGridStepDescription: {
    en: "Grid step in the editor unit",
    it: "Passo della griglia nell'unità dell'editor",
  },
  precisionRulersLabel: {
    en: "$(layout) Rulers: {state}",
    it: "$(layout) Righelli: {state}",
  },
  precisionGuidesLabel: {
    en: "$(target) Smart Guides: {state}",
    it: "$(target) Guide intelligenti: {state}",
  },
  precisionGuidesDescription: {
    en: "Alignment lines and distances for the selected block",
    it: "Linee di allineamento e distanze per il blocco selezionato",
  },
  precisionPlaceholder: {
    en: "rpt-studio: canvas precision options",
    it: "rpt-studio: opzioni di precisione dell'area di lavoro",
  },

  // ── diagnostics (PR10 support surface) ───────────────────────────────────
  diagnosticsCopied: {
    en: "rpt-studio: diagnostics copied to the clipboard. It contains versions, paths and counts only — no report contents, sample data or secrets.",
    it: "rpt-studio: diagnostica copiata negli appunti. Contiene solo versioni, percorsi e conteggi — nessun contenuto del report, dato di esempio o segreto.",
  },
  actionOpenDiagnosticsFolder: {
    en: "Open bundle folder",
    it: "Apri cartella del bundle",
  },
  diagnosticsBundleWritten: {
    en: "rpt-studio: diagnostics bundle written to {path}. Review every file before sharing — it contains no report contents, sample data or secrets, and nothing was sent.",
    it: "rpt-studio: bundle di diagnostica scritto in {path}. Controlla ogni file prima di condividerlo — non contiene il report, dati di esempio o segreti, e nulla è stato inviato.",
  },
  diagnosticsBundleFailed: {
    en: "rpt-studio: cannot write the diagnostics bundle — {message}",
    it: "rpt-studio: impossibile scrivere il bundle di diagnostica — {message}",
  },

  // ── opt-in crash file (PR12) ─────────────────────────────────────────────
  actionOpenCrashFile: { en: "Open crash file", it: "Apri file di crash" },
  actionRunDiagnostics: { en: "Run Diagnostics", it: "Esegui diagnostica" },
  crashFileWritten: {
    en: "rpt-studio: a local crash file was written ({file}). Nothing was sent; review it before attaching it to an issue.",
    it: "rpt-studio: è stato scritto un file di crash locale ({file}). Nulla è stato inviato; controllalo prima di allegarlo a una segnalazione.",
  },

  // ── MCP info ─────────────────────────────────────────────────────────────
  mcpInfo: {
    en: 'rpt-studio MCP server (stdio, JSON-RPC 2.0)\n\nServer: {server}\nLaunch: {launch}\nWorkspace root: {workspace}\n\nVS Code registers the server through the "rpt-studio.mcp" provider;\nmanual clients use the launch command above. See docs/MCP.md.',
    it: 'Server MCP rpt-studio (stdio, JSON-RPC 2.0)\n\nServer: {server}\nAvvio: {launch}\nRadice del workspace: {workspace}\n\nVS Code registra il server tramite il provider "rpt-studio.mcp";\ni client manuali usano il comando di avvio qui sopra. Vedi docs/MCP.md.',
  },
  mcpNoFolder: { en: "(no folder open)", it: "(nessuna cartella aperta)" },

  // ── designer editor (custom document) ────────────────────────────────────
  editorNotReportset: {
    en: "not a reportset resource: {path}",
    it: "non è una risorsa reportset: {path}",
  },
  editorBothFormsKeep: {
    en: 'both the .rpts and .rptz forms exist for "{id}"; keep one of them first',
    it: 'esistono sia il formato .rpts sia .rptz per "{id}"; conservane prima uno',
  },
  editorLegacyShadowed: {
    en: 'the legacy report.rpts is shadowed by another form of "{id}"; open that file instead',
    it: 'il report.rpts legacy è oscurato da un altro formato di "{id}"; apri invece quel file',
  },
  editorBothFormsResolve: {
    en: 'both the .rpts and .rptz forms exist for "{id}"; resolve the ambiguity first',
    it: 'esistono sia il formato .rpts sia .rptz per "{id}"; risolvi prima l\'ambiguità',
  },
  editorSaveAsUnsupported: {
    en: "Save As supports .rpts or .rptz only; use the convert commands for the other forms.",
    it: "Salva con nome supporta solo .rpts o .rptz; usa i comandi di conversione per gli altri formati.",
  },
  editorValidationFailed: {
    en: "rpt-studio: report not saved — {count} validation error(s).",
    it: "rpt-studio: report non salvato — {count} errore/i di validazione.",
  },
  editorUnknownProperties: {
    en: "rpt-studio: this file has {count} unknown propert(ies) written by a newer version. Saving rewrites the document and drops them. Save anyway?",
    it: "rpt-studio: questo file ha {count} proprietà sconosciute scritte da una versione più recente. Il salvataggio riscrive il documento e le elimina. Salvare comunque?",
  },
  actionSaveAnyway: { en: "Save anyway", it: "Salva comunque" },
  editorValidationThrown: {
    en: "report not saved: validation failed",
    it: "report non salvato: validazione non riuscita",
  },
  editorChangedOnDisk: {
    en: "rpt-studio: {path} changed on disk and has unsaved edits.",
    it: "rpt-studio: {path} è cambiato su disco e ha modifiche non salvate.",
  },
  editorReloadFailed: {
    en: "rpt-studio: cannot reload {path} — {message}",
    it: "rpt-studio: impossibile ricaricare {path} — {message}",
  },

  // ── preview panel ────────────────────────────────────────────────────────
  previewNoReport: {
    en: "rpt-studio: no report found. Publish from the designer first — previewing a blank project.",
    it: "rpt-studio: nessun report trovato. Pubblica prima dal designer — anteprima di un progetto vuoto.",
  },
  previewTitle: { en: "rpt-studio Preview", it: "Anteprima rpt-studio" },
  previewLogCopied: {
    en: "rpt-studio: render diagnostics copied.",
    it: "rpt-studio: diagnostica del render copiata.",
  },
  previewTitleWithName: {
    en: "rpt-studio Preview — {name}",
    it: "Anteprima rpt-studio — {name}",
  },
  previewSavePdf: { en: "Save PDF", it: "Salva PDF" },

  // ── data model (D019 / DM3) ──────────────────────────────────────────────
  insertCollectionsSeparator: {
    en: "Collections",
    it: "Elenchi",
  },
  undoInsertModel: { en: "Insert data model field", it: "Inserisci campo del modello dati" },
  undoSetDataSource: { en: "Update data source", it: "Aggiorna origine dati" },
  designerModelSampleFailed: {
    en: "model sample generation failed: {message}",
    it: "generazione dei dati di esempio dal modello non riuscita: {message}",
  },
  modelInsertRefused: {
    en: "rpt-studio: {message}",
    it: "rpt-studio: {message}",
  },
  modelBindOutOfScope: {
    en: "The field is not in the selected block's scope. Select a Repeat over its collection first.",
    it: "Il campo non è nello scope del blocco selezionato. Seleziona prima una ripetizione sulla sua raccolta.",
  },
  modelImportNoDesigner: {
    en: "Open the designer to import a data model.",
    it: "Apri il designer per importare un modello dati.",
  },
  actionGenerateSample: {
    en: "Generate sample",
    it: "Genera esempio",
  },
  modelImportFilter: { en: "Data model", it: "Modello dati" },
  modelInsertPickField: {
    en: "Choose a model field",
    it: "Scegli un campo del modello",
  },
  modelInsertPickCollection: {
    en: "Choose a model collection",
    it: "Scegli un elenco del modello",
  },
  modelNoPaths: {
    en: "rpt-studio: the data model has no {kind} to insert.",
    it: "rpt-studio: il modello dati non ha {kind} da inserire.",
  },
  modelImportUnsupported: {
    en: "rpt-studio: unsupported data model file {name}. Use JSON Schema, JSON, XSD, XML, CSV or TSV.",
    it: "rpt-studio: file del modello dati non supportato {name}. Usa JSON Schema, JSON, XSD, XML, CSV o TSV.",
  },
  modelImportSourcePlaceholder: {
    en: "Choose the data source that receives the model",
    it: "Scegli l'origine dati che riceve il modello",
  },
  modelImportNewSource: {
    en: "New data source…",
    it: "Nuova origine dati…",
  },
  modelImportSourcePrompt: {
    en: "Data source id",
    it: "Id dell'origine dati",
  },
  modelImportSourceInvalid: {
    en: "Use letters, digits, underscores or dashes.",
    it: "Usa lettere, cifre, underscore o trattini.",
  },
  modelImportSourceExists: {
    en: "A data source with this id already exists.",
    it: "Esiste già un'origine dati con questo id.",
  },
  modelImportDone: {
    en: "rpt-studio: data model imported into source {source}.",
    it: "rpt-studio: modello dati importato nell'origine {source}.",
  },
  modelImportDoneWithProblems: {
    en: "rpt-studio: the data model was applied with {count} validation problem(s). See Problems.",
    it: "rpt-studio: il modello dati è stato applicato con {count} problema/i di convalida. Vedi Problemi.",
  },
  modelImportFailed: {
    en: "rpt-studio: data model import failed — {message}",
    it: "rpt-studio: importazione del modello dati non riuscita — {message}",
  },
  modelSampleNoModel: {
    en: "rpt-studio: this reportset has no data model to generate a sample from.",
    it: "rpt-studio: questo reportset non ha un modello dati da cui generare un esempio.",
  },
  modelSampleNoDesigner: {
    en: "Open the designer to generate the model sample.",
    it: "Apri il designer per generare i dati di esempio dal modello.",
  },
  modelSampleDone: {
    en: "rpt-studio: sample-data.json generated from the data model.",
    it: "rpt-studio: sample-data.json generato dal modello dati.",
  },
  modelSampleOverwritePrompt: {
    en: "sample-data.json already exists. Replace it with the model-generated sample?",
    it: "sample-data.json esiste già. Sostituirlo con l'esempio generato dal modello?",
  },
  modelSampleSealed: {
    en: "The data model lives inside the packed reportset. Unpack it to generate the sample.",
    it: "Il modello dati è dentro il reportset compattato. Estrailo per generare l'esempio.",
  },
  modelSampleFailed: {
    en: "rpt-studio: could not generate the model sample — {message}",
    it: "rpt-studio: impossibile generare l'esempio dal modello — {message}",
  },
  validateBindingsNoDocument: {
    en: "rpt-studio: open a reportset to validate its bindings.",
    it: "rpt-studio: apri un reportset per convalidarne le associazioni.",
  },
  validateBindingsClean: {
    en: "rpt-studio: no validation problems.",
    it: "rpt-studio: nessun problema di convalida.",
  },
  validateBindingsSummary: {
    en: "rpt-studio: {errors} error(s) and {warnings} warning(s).",
    it: "rpt-studio: {errors} errore/i e {warnings} avviso/i.",
  },
  actionShowProblems: { en: "Show Problems", it: "Mostra problemi" },
  dataModelNoModel: {
    en: "rpt-studio: this reportset has no data model yet. Import one first.",
    it: "rpt-studio: questo reportset non ha ancora un modello dati. Importane uno prima.",
  },
  dataModelNoDocument: {
    en: "Open the designer to edit the data model.",
    it: "Apri il designer per modificare il modello dati.",
  },
  dataModelEditDone: {
    en: "data-model.json holds the current model. Saving it re-applies the model.",
    it: "data-model.json contiene il modello corrente. Salvandolo il modello viene riapplicato.",
  },
  dataModelEditInvalid: {
    en: "rpt-studio: data-model.json is not a valid model file — {message}. The previous model is kept.",
    it: "rpt-studio: data-model.json non è un file di modello valido — {message}. Il modello precedente viene mantenuto.",
  },
  dataModelEditApplied: {
    en: "rpt-studio: the data model was re-applied from data-model.json. Save the report to keep it.",
    it: "rpt-studio: il modello dati è stato riapplicato da data-model.json. Salva il report per conservarlo.",
  },
  dataModelEditAppliedWithProblems: {
    en: "rpt-studio: the data model was re-applied with {count} validation problem(s). See Problems.",
    it: "rpt-studio: il modello dati è stato riapplicato con {count} problema/i di convalida. Vedi Problemi.",
  },
  dataModelEditFailed: {
    en: "rpt-studio: could not apply data-model.json — {message}",
    it: "rpt-studio: impossibile applicare data-model.json — {message}",
  },

  // ── report → data model mapping (W4) ─────────────────────────────────────
  mapToDataModelNoDesigner: {
    en: "rpt-studio: open a reportset in the designer first.",
    it: "rpt-studio: apri prima un reportset nel designer.",
  },
  mapToDataModelPickTarget: {
    en: "rpt-studio: choose the target data model",
    it: "rpt-studio: scegli il modello dati di destinazione",
  },
  mapToDataModelImportOption: {
    en: "Import model file…",
    it: "Importa file di modello…",
  },
  mapToDataModelImportDescription: {
    en: "JSON Schema, JSON, XSD, XML, CSV or TSV",
    it: "JSON Schema, JSON, XSD, XML, CSV o TSV",
  },
  mapToDataModelInvalidSource: {
    en: 'rpt-studio: the target data source id "{id}" is not valid. Use letters, digits, underscores or dashes.',
    it: 'rpt-studio: l\'id dell\'origine dati di destinazione "{id}" non è valido. Usa lettere, cifre, underscore o trattini.',
  },
  mapToDataModelSummaryComplete: {
    en: "rpt-studio: mapping complete — {mappedTables} table(s) and {mappedFields} field(s) mapped, {warnings} warning(s). Apply the mapping?",
    it: "rpt-studio: mappatura completa — {mappedTables} tabella/e e {mappedFields} campo/i mappati, {warnings} avviso/i. Applicare la mappatura?",
  },
  mapToDataModelSummaryPartial: {
    en: "rpt-studio: mapping is partial — {mappedTables} table(s) and {mappedFields} field(s) mapped, {unmappedSources} unmapped table(s), {unmappedFields} unmapped field(s), {ambiguous} ambiguous, {warnings} warning(s). Unmapped references keep their legacy sources. Apply the partial mapping?",
    it: "rpt-studio: mappatura parziale — {mappedTables} tabella/e e {mappedFields} campo/i mappati, {unmappedSources} tabella/e non mappate, {unmappedFields} campo/i non mappati, {ambiguous} ambiguità, {warnings} avviso/i. I riferimenti non mappati mantengono le origini legacy. Applicare la mappatura parziale?",
  },
  mapToDataModelSummaryBlocked: {
    en: "rpt-studio: mapping blocked by {errors} error(s) — {mappedTables} table(s) and {mappedFields} field(s) mapped, {unmappedSources} unmapped table(s), {unmappedFields} unmapped field(s), {ambiguous} ambiguous, {warnings} warning(s). {detail}",
    it: "rpt-studio: mappatura bloccata da {errors} errore/i — {mappedTables} tabella/e e {mappedFields} campo/i mappati, {unmappedSources} tabella/e non mappate, {unmappedFields} campo/i non mappati, {ambiguous} ambiguità, {warnings} avviso/i. {detail}",
  },
  actionApplyMapping: { en: "Apply mapping", it: "Applica mappatura" },
  actionApplyPartialMapping: {
    en: "Apply partial mapping",
    it: "Applica mappatura parziale",
  },
  undoMapToDataModel: {
    en: "Map report to data model",
    it: "Mappa report su modello dati",
  },
  mapToDataModelDone: {
    en: "rpt-studio: report mapped to data model {source} — {mappedTables} table(s) and {mappedFields} field(s) mapped, {unmappedSources} table(s) and {unmappedFields} field(s) left unmapped, {ambiguous} ambiguous, {warnings} warning(s).",
    it: "rpt-studio: report mappato al modello dati {source} — {mappedTables} tabella/e e {mappedFields} campo/i mappati, {unmappedSources} tabella/e e {unmappedFields} campo/i non mappati, {ambiguous} ambiguità, {warnings} avviso/i.",
  },
  mapToDataModelFailed: {
    en: "rpt-studio: could not map the report to the data model — {message}",
    it: "rpt-studio: impossibile mappare il report al modello dati — {message}",
  },
  mapToDataModelSaveFailed: {
    en: "rpt-studio: the mapping was applied, but {file} could not be written — {message}",
    it: "rpt-studio: la mappatura è stata applicata, ma non è stato possibile scrivere {file} — {message}",
  },
  mapToDataModelModelDirInvalid: {
    en: "the project [data] model_dir is invalid",
    it: "la model_dir del progetto [data] non è valida",
  },

  // ── formulas section and editor ─────────────────────────────────────────
  formulaNoDesigner: {
    en: "rpt-studio: open a reportset in the designer to edit formulas.",
    it: "rpt-studio: apri un reportset nel designer per modificare le formule.",
  },
  formulaNoExpressions: {
    en: "rpt-studio: this reportset has no expression bindings to edit.",
    it: "rpt-studio: questo reportset non ha espressioni da modificare.",
  },
  formulaPickPlaceholder: {
    en: "rpt-studio: choose an expression binding to edit",
    it: "rpt-studio: scegli un'espressione da modificare",
  },
  formulaRunSuffix: { en: " · run {index}", it: " · esecuzione {index}" },
  formulaEditPrompt: {
    en: "Rhai source for {node}",
    it: "Sorgente Rhai per {node}",
  },
  formulaEditPlaceholder: {
    en: "field(\"row.Amount\") * 2",
    it: "field(\"riga.Importo\") * 2",
  },
  formulaEmptyError: {
    en: "Enter a Rhai expression.",
    it: "Inserisci un'espressione Rhai.",
  },
  formulaLangError: {
    en: "Only Rhai formulas are supported.",
    it: "Sono supportate solo formule Rhai.",
  },
  formulaCompileError: {
    en: "The script does not compile: {message}",
    it: "Lo script non viene compilato: {message}",
  },
  formulaInvalidSource: {
    en: "rpt-studio: invalid formula — {message}",
    it: "rpt-studio: formula non valida — {message}",
  },
  formulaUnresolvedWarning: {
    en: "rpt-studio: formula `{path}` did not lower to Rhai, so there is no body to edit. See Losses and Problems for the import record.",
    it: "rpt-studio: la formula `{path}` non è stata tradotta in Rhai, quindi non c'è un corpo da modificare. Vedi Perdite e Problemi per il record di importazione.",
  },
  formulaNoBinding: {
    en: "rpt-studio: the selected block has no formula or expression binding.",
    it: "rpt-studio: il blocco selezionato non ha formule o espressioni associate.",
  },
  formulaNodeNotFound: {
    en: "rpt-studio: block {nodeId} was not found in the current report.",
    it: "rpt-studio: il blocco {nodeId} non è stato trovato nel report corrente.",
  },
  formulaLangUnsupported: {
    en: "rpt-studio: this binding uses language {lang}; only Rhai formulas can be edited here.",
    it: "rpt-studio: questa associazione usa il linguaggio {lang}; qui è possibile modificare solo formule Rhai.",
  },
  undoEditFormula: { en: "Edit formula", it: "Modifica formula" },
} satisfies Catalog;

let locale: Locale = "en";

/** The host calls this once at activation with `vscode.env.language`. */
export function setHostCopyLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export type HostCopyKey = keyof typeof HOST_COPY;

export function tHost(
  key: HostCopyKey,
  params?: Record<string, string | number>
): string {
  return translator(HOST_COPY, locale)(key, params);
}
