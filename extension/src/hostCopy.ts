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
  actionDeleteOtherForm: {
    en: "Delete the other form",
    it: "Elimina l'altro formato",
  },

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
    en: "rpt-studio: batch {action} finished{cancelled} — {succeeded} succeeded, {skipped} skipped, {failed} failed.",
    it: "rpt-studio: {action} batch terminata{cancelled} — {succeeded} riusciti, {skipped} saltati, {failed} non riusciti.",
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
  batchProgress: { en: "{name} ({index}/{total})", it: "{name} ({index}/{total})" },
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
    en: "{label} → {exporter} ({index}/{total})",
    it: "{label} → {exporter} ({index}/{total})",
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
  previewTitleWithName: {
    en: "rpt-studio Preview — {name}",
    it: "Anteprima rpt-studio — {name}",
  },
  previewSavePdf: { en: "Save PDF", it: "Salva PDF" },
} satisfies Catalog;

let locale: Locale = "en";

/** The host calls this once at activation with `vscode.env.language`. */
export function setHostCopyLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

export function tHost(
  key: keyof typeof HOST_COPY,
  params?: Record<string, string | number>
): string {
  return translator(HOST_COPY, locale)(key, params);
}
