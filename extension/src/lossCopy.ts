// Plain-language loss copy (D017 / WP30). The ledger ids stay technical in the
// file; the Losses panel shows a human title, a one-line explanation and a
// provenance line. The map is complete for the closed catalog in
// docs/LOSS-MAP.md (the copy test extracts every id from the doc and fails when
// a new catalog row has no copy).
import type { IrLossEntry } from "./ir";
import type { Locale } from "./i18n";

/** The loss catalog descriptions are content (English in WP31); the panel
 * chrome around them is localized through the Losses webview catalog. */
function pick(locale: Locale, en: string, it: string): string {
  return locale === "it" ? it : en;
}

export interface LossCatalogCopy {
  title: string;
  explanation: string;
}

export const LOSS_CATALOG_COPY: Record<string, LossCatalogCopy> = {
  "loss.band.detail-static": {
    title: "Static detail band",
    explanation: "The original report prints this band without repeating data; it becomes a plain block.",
  },
  "loss.band.last-page": {
    title: "Last-page-only footer",
    explanation: "A footer that prints only on the final page.",
  },
  "loss.band.nodata-background": {
    title: "No-data background",
    explanation: "The background printed when the report has no rows.",
  },
  "loss.band.page-drawings": {
    title: "Drawings on a page band",
    explanation: "Free-form drawing placed on a page band.",
  },
  "loss.band.page-joined": {
    title: "Joined page band",
    explanation: "Page bands drawn as one joined area.",
  },
  "loss.band.page-mixed": {
    title: "Mixed page bands",
    explanation: "A page mixes several band types.",
  },
  "loss.band.static": {
    title: "Static band",
    explanation: "A band with no data binding.",
  },
  "loss.band.unmapped": {
    title: "Unrecognized band",
    explanation: "The reader could not match this band to a page area.",
  },
  "loss.cond.other-operator": {
    title: "Custom condition operator",
    explanation: "The original report uses a comparison operator that rpt-studio does not know.",
  },
  "loss.cond.suppress": {
    title: "Conditional suppression",
    explanation: "Content hidden by a condition in the original report.",
  },
  "loss.data.connections": {
    title: "Database connection",
    explanation:
      "The report reads data from a database. rpt-studio renders the data your app supplies; it never connects to a database.",
  },
  "loss.data.inference": {
    title: "Inferred data shape",
    explanation: "The repeat binds a declared data source with a model; older files carry this note from an earlier import.",
  },
  "loss.data.relations": {
    title: "Related data tables",
    explanation: "The original report follows relations between tables; rpt-studio keeps the full relation path and nests it in the data model.",
  },
  "loss.data.resources": {
    title: "Embedded data resource",
    explanation: "A resource stored inside the original report.",
  },
  "loss.decode.fallback": {
    title: "Reader fallback",
    explanation: "The reader used a safe default for a value it could not read.",
  },
  "loss.decode.no-body": {
    title: "No report body",
    explanation: "The file has no printable body.",
  },
  "loss.decode.provenance": {
    title: "Nested report provenance",
    explanation: "Losses from a nested report keep their original source name.",
  },
  "loss.decode.stage": {
    title: "Reader note",
    explanation: "A note from the file reader about how the source was decoded.",
  },
  "loss.decode.validation": {
    title: "Reader validation",
    explanation: "The source failed a validation step and was not imported blindly.",
  },
  "loss.filter.expression": {
    title: "Record selection formula",
    explanation: "Rows are filtered by a formula in the original report.",
  },
  "loss.font.pdf": {
    title: "Embedded PDF font",
    explanation:
      "The original report embeds a font that cannot be redistributed; rpt-studio uses standard print fonts.",
  },
  "loss.format.dup-fields": {
    title: "Duplicate field names",
    explanation: "Two fields share a name; each source keeps its own namespace.",
  },
  "loss.format.field-types": {
    title: "Field value types",
    explanation: "The original report declares value types that rpt-studio normalizes.",
  },
  "loss.format.page-numbers": {
    title: "Page number format",
    explanation: "The original report formats page numbers in a specific way.",
  },
  "loss.format.page-numbers-bool": {
    title: "Page number toggle",
    explanation: "The original report only toggles page numbers on or off, losing the N-of-M format.",
  },
  "loss.format.patterns": {
    title: "Number or date format",
    explanation: "The original report formats values with a pattern rpt-studio does not support.",
  },
  "loss.formula.compound": {
    title: "Compound formula",
    explanation: "A formula that combines several values.",
  },
  "loss.formula.fieldless": {
    title: "Formula without a field",
    explanation: "A formula that computes a value without binding to a field.",
  },
  "loss.formula.print-state": {
    title: "Print-state formula",
    explanation: "A formula that reads page or print state.",
  },
  "loss.formula.text-first-field": {
    title: "Text with a leading field",
    explanation: "Text that starts with a field value.",
  },
  "loss.formula.variables": {
    title: "Report variables",
    explanation: "Variables used by formulas in the original report.",
  },
  "loss.geometry.extra-pages": {
    title: "Extra page sizes",
    explanation: "The original report defines more than one page size.",
  },
  "loss.geometry.multi-column": {
    title: "Multi-column page",
    explanation: "The page is split into columns.",
  },
  "loss.geometry.overlay": {
    title: "Page overlay",
    explanation: "Content layered over the page.",
  },
  "loss.geometry.page-breaks": {
    title: "Manual page break",
    explanation: "A fixed page break in the original layout.",
  },
  "loss.geometry.page-snap": {
    title: "Page size snapping",
    explanation: "The original page size was snapped to a standard preset.",
  },
  "loss.geometry.positions": {
    title: "Exact object position",
    explanation: "The original report places objects at exact coordinates.",
  },
  "loss.geometry.shapes": {
    title: "Lines and shapes",
    explanation: "The original report draws lines, boxes or ellipses.",
  },
  "loss.group.bands": {
    title: "Group bands",
    explanation: "Header or footer bands for a group of rows.",
  },
  "loss.group.key": {
    title: "Grouping key",
    explanation: "Rows are grouped by a key expression.",
  },
  "loss.group.options": {
    title: "Group pagination options",
    explanation: "Options that control how groups break across pages.",
  },
  "loss.group.sort": {
    title: "Group sort order",
    explanation: "The order of rows inside a group.",
  },
  "loss.kind.barcode": {
    title: "Barcode",
    explanation: "A barcode whose symbology or value could not be mapped.",
  },
  "loss.kind.chart": {
    title: "Chart",
    explanation: "A chart whose shape could not be mapped (stacked, 3-D, multi-series pie, and similar).",
  },
  "loss.kind.checkbox": {
    title: "Checkbox",
    explanation: "A checkbox whose value is not a simple field or formula.",
  },
  "loss.kind.crosstab": {
    title: "Crosstab",
    explanation: "A pivot table whose dimensions or measures could not be mapped.",
  },
  "loss.kind.foreign": {
    title: "Code from another runtime",
    explanation: "The report runs Java or .NET code; rpt-studio does not execute foreign code.",
  },
  "loss.kind.image": {
    title: "Image resource",
    explanation: "An image stored in a form rpt-studio cannot embed.",
  },
  "loss.kind.rich-text": {
    title: "Rich text",
    explanation: "Text with formatting outside the supported set.",
  },
  "loss.kind.subreport": {
    title: "Subreport",
    explanation: "A nested report that could not be inlined.",
  },
  "loss.kind.table": {
    title: "Table",
    explanation: "A table shape rpt-studio could not map.",
  },
  "loss.kind.table-cell": {
    title: "Table cell",
    explanation: "Cell content that could not be mapped.",
  },
  "loss.meta.designer-panel": {
    title: "Designer-only note",
    explanation: "A note the original designer stored but the printed report does not use.",
  },
  "loss.meta.empty-body": {
    title: "Empty body",
    explanation: "The report body has no content.",
  },
  "loss.meta.exotic-kind": {
    title: "Unusual object type",
    explanation: "An object type rpt-studio does not recognize.",
  },
  "loss.numeric.f64": {
    title: "Floating-point values",
    explanation: "The original report uses binary floating-point numbers; rpt-studio keeps exact decimals.",
  },
  "loss.param.builtin": {
    title: "Built-in parameter",
    explanation: "A parameter injected by the original report engine; it is declared like any other parameter.",
  },
  "loss.param.cascading": {
    title: "Cascading parameter",
    explanation: "A parameter whose choices depend on another parameter.",
  },
  "loss.param.defaults": {
    title: "Parameter defaults",
    explanation: "Default values or prompts for report parameters.",
  },
  "loss.param.inference": {
    title: "Inferred parameter",
    explanation: "A parameter declared from how the report uses it.",
  },
  "loss.param.types": {
    title: "Parameter types",
    explanation: "Parameter value types that rpt-studio normalizes.",
  },
  "loss.style.conditional": {
    title: "Conditional formatting",
    explanation: "Formatting that changes with a condition.",
  },
  "loss.style.map": {
    title: "Style attribute",
    explanation: "A style attribute outside the supported set.",
  },
  "loss.style.refs": {
    title: "Style reference",
    explanation: "A named style reference that could not be resolved.",
  },
  "loss.style.templates": {
    title: "Style template",
    explanation: "A named style template.",
  },
  "loss.total.definitions": {
    title: "Running total",
    explanation: "A total computed by the original report engine.",
  },
  "loss.total.fieldless": {
    title: "Row-count total",
    explanation: "A total that counts rows.",
  },
  "loss.total.summary": {
    title: "Summary total",
    explanation: "A summary value in a group or report footer.",
  },
};

/** Italian copy for the same closed catalog (D017 / WP31 content pass). */
export const LOSS_CATALOG_COPY_IT: Record<string, LossCatalogCopy> = {
  "loss.band.detail-static": {
    title: "Banda di dettaglio statica",
    explanation:
      "Il report originale stampa questa banda senza ripetere i dati; diventa un blocco semplice.",
  },
  "loss.band.last-page": {
    title: "Piè di pagina solo sull'ultima pagina",
    explanation: "Un piè di pagina stampato solo sull'ultima pagina.",
  },
  "loss.band.nodata-background": {
    title: "Sfondo senza dati",
    explanation: "Lo sfondo stampato quando il report non ha righe.",
  },
  "loss.band.page-drawings": {
    title: "Disegni su una banda di pagina",
    explanation: "Disegno libero inserito su una banda di pagina.",
  },
  "loss.band.page-joined": {
    title: "Banda di pagina unita",
    explanation: "Bande di pagina disegnate come un'unica area unita.",
  },
  "loss.band.page-mixed": {
    title: "Bande di pagina miste",
    explanation: "Una pagina combina più tipi di banda.",
  },
  "loss.band.static": {
    title: "Banda statica",
    explanation: "Una banda senza collegamento ai dati.",
  },
  "loss.band.unmapped": {
    title: "Banda non riconosciuta",
    explanation: "Il lettore non è riuscito ad associare questa banda a un'area della pagina.",
  },
  "loss.cond.other-operator": {
    title: "Operatore di condizione personalizzato",
    explanation:
      "Il report originale usa un operatore di confronto che rpt-studio non conosce.",
  },
  "loss.cond.suppress": {
    title: "Soppressione condizionale",
    explanation: "Contenuto nascosto da una condizione nel report originale.",
  },
  "loss.data.connections": {
    title: "Connessione al database",
    explanation:
      "Il report legge i dati da un database. rpt-studio disegna i dati forniti dall'applicazione; non si collega mai a un database.",
  },
  "loss.data.inference": {
    title: "Struttura dei dati dedotta",
    explanation: "Il repeat si lega a una sorgente dati dichiarata con il suo modello; i file più vecchi portano questa nota da un import precedente.",
  },
  "loss.data.relations": {
    title: "Tabelle di dati correlate",
    explanation:
      "Il report originale segue le relazioni tra tabelle; rpt-studio conserva il percorso completo e lo annida nel modello dati.",
  },
  "loss.data.resources": {
    title: "Risorsa dati incorporata",
    explanation: "Una risorsa memorizzata nel report originale.",
  },
  "loss.decode.fallback": {
    title: "Valore predefinito del lettore",
    explanation:
      "Il lettore ha usato un valore predefinito sicuro per un dato che non è riuscito a leggere.",
  },
  "loss.decode.no-body": {
    title: "Report senza corpo",
    explanation: "Il file non ha un corpo stampabile.",
  },
  "loss.decode.provenance": {
    title: "Provenienza del report annidato",
    explanation: "Le perdite di un report annidato mantengono il nome della sorgente originale.",
  },
  "loss.decode.stage": {
    title: "Nota del lettore",
    explanation: "Una nota del lettore di file su come è stata decodificata la sorgente.",
  },
  "loss.decode.validation": {
    title: "Verifica del lettore",
    explanation:
      "La sorgente non ha superato una verifica e non è stata importata alla cieca.",
  },
  "loss.filter.expression": {
    title: "Formula di selezione dei record",
    explanation: "Le righe sono filtrate da una formula nel report originale.",
  },
  "loss.font.pdf": {
    title: "Font PDF incorporato",
    explanation:
      "Il report originale incorpora un font che non può essere ridistribuito; rpt-studio usa font di stampa standard.",
  },
  "loss.format.dup-fields": {
    title: "Nomi di campo duplicati",
    explanation: "Due campi hanno lo stesso nome; ogni sorgente mantiene il proprio namespace.",
  },
  "loss.format.field-types": {
    title: "Tipi di valore dei campi",
    explanation: "Il report originale dichiara tipi di valore che rpt-studio normalizza.",
  },
  "loss.format.page-numbers": {
    title: "Formato dei numeri di pagina",
    explanation: "Il report originale formatta i numeri di pagina in un modo specifico.",
  },
  "loss.format.page-numbers-bool": {
    title: "Attivazione dei numeri di pagina",
    explanation:
      "Il report originale attiva o disattiva soltanto i numeri di pagina, perdendo il formato N di M.",
  },
  "loss.format.patterns": {
    title: "Formato di numeri o date",
    explanation:
      "Il report originale formatta i valori con un modello non supportato da rpt-studio.",
  },
  "loss.formula.compound": {
    title: "Formula composta",
    explanation: "Una formula che combina più valori.",
  },
  "loss.formula.fieldless": {
    title: "Formula senza campo",
    explanation: "Una formula che calcola un valore senza collegarsi a un campo.",
  },
  "loss.formula.print-state": {
    title: "Formula sullo stato di stampa",
    explanation: "Una formula che legge lo stato della pagina o della stampa.",
  },
  "loss.formula.text-first-field": {
    title: "Testo che inizia con un campo",
    explanation: "Testo che inizia con il valore di un campo.",
  },
  "loss.formula.variables": {
    title: "Variabili del report",
    explanation: "Variabili usate dalle formule nel report originale.",
  },
  "loss.geometry.extra-pages": {
    title: "Formati pagina aggiuntivi",
    explanation: "Il report originale definisce più di un formato pagina.",
  },
  "loss.geometry.multi-column": {
    title: "Pagina a più colonne",
    explanation: "La pagina è suddivisa in colonne.",
  },
  "loss.geometry.overlay": {
    title: "Sovrapposizione di pagina",
    explanation: "Contenuto sovrapposto alla pagina.",
  },
  "loss.geometry.page-breaks": {
    title: "Interruzione di pagina manuale",
    explanation: "Un'interruzione di pagina fissa nel layout originale.",
  },
  "loss.geometry.page-snap": {
    title: "Adeguamento del formato pagina",
    explanation: "Il formato pagina originale è stato arrotondato a un formato standard predefinito.",
  },
  "loss.geometry.positions": {
    title: "Posizione esatta degli oggetti",
    explanation: "Il report originale posiziona gli oggetti a coordinate esatte.",
  },
  "loss.geometry.shapes": {
    title: "Linee e forme",
    explanation: "Il report originale disegna linee, rettangoli o ellissi.",
  },
  "loss.group.bands": {
    title: "Bande di gruppo",
    explanation: "Bande di intestazione o piè di pagina per un gruppo di righe.",
  },
  "loss.group.key": {
    title: "Chiave di raggruppamento",
    explanation: "Le righe sono raggruppate per un'espressione chiave.",
  },
  "loss.group.options": {
    title: "Opzioni di impaginazione dei gruppi",
    explanation: "Opzioni che regolano come i gruppi si dividono tra le pagine.",
  },
  "loss.group.sort": {
    title: "Ordinamento dei gruppi",
    explanation: "L'ordine delle righe all'interno di un gruppo.",
  },
  "loss.kind.barcode": {
    title: "Codice a barre",
    explanation:
      "Un codice a barre di cui non è stato possibile mappare la simbologia o il valore.",
  },
  "loss.kind.chart": {
    title: "Grafico",
    explanation:
      "Un grafico la cui forma non è stata mappata (a barre impilate, 3D, a torta con più serie e simili).",
  },
  "loss.kind.checkbox": {
    title: "Casella di controllo",
    explanation: "Una casella di controllo il cui valore non è un semplice campo o una formula.",
  },
  "loss.kind.crosstab": {
    title: "Tabella incrociata",
    explanation: "Una tabella pivot le cui dimensioni o misure non sono state mappate.",
  },
  "loss.kind.foreign": {
    title: "Codice di un altro runtime",
    explanation:
      "Il report esegue codice Java o .NET; rpt-studio non esegue codice esterno.",
  },
  "loss.kind.image": {
    title: "Risorsa immagine",
    explanation: "Un'immagine memorizzata in un formato che rpt-studio non può incorporare.",
  },
  "loss.kind.rich-text": {
    title: "Testo formattato",
    explanation: "Testo con formattazione non compresa tra quelle supportate.",
  },
  "loss.kind.subreport": {
    title: "Sottoreport",
    explanation: "Un report annidato che non è stato possibile incorporare.",
  },
  "loss.kind.table": {
    title: "Tabella",
    explanation: "Una struttura di tabella che rpt-studio non è riuscito a mappare.",
  },
  "loss.kind.table-cell": {
    title: "Cella di tabella",
    explanation: "Contenuto di una cella che non è stato possibile mappare.",
  },
  "loss.meta.designer-panel": {
    title: "Nota solo per il designer",
    explanation:
      "Una nota salvata dal designer originale ma non usata dal report stampato.",
  },
  "loss.meta.empty-body": {
    title: "Corpo vuoto",
    explanation: "Il corpo del report non contiene nulla.",
  },
  "loss.meta.exotic-kind": {
    title: "Tipo di oggetto insolito",
    explanation: "Un tipo di oggetto che rpt-studio non riconosce.",
  },
  "loss.numeric.f64": {
    title: "Valori in virgola mobile",
    explanation:
      "Il report originale usa numeri in virgola mobile binari; rpt-studio mantiene decimali esatti.",
  },
  "loss.param.builtin": {
    title: "Parametro integrato",
    explanation: "Un parametro inserito dal motore del report originale; viene dichiarato come gli altri parametri.",
  },
  "loss.param.cascading": {
    title: "Parametro a cascata",
    explanation: "Un parametro le cui scelte dipendono da un altro parametro.",
  },
  "loss.param.defaults": {
    title: "Valori predefiniti dei parametri",
    explanation: "Valori predefiniti o messaggi di richiesta per i parametri del report.",
  },
  "loss.param.inference": {
    title: "Parametro dedotto",
    explanation: "Un parametro dichiarato da come il report lo usa.",
  },
  "loss.param.types": {
    title: "Tipi di parametro",
    explanation: "Tipi di valore dei parametri che rpt-studio normalizza.",
  },
  "loss.style.conditional": {
    title: "Formattazione condizionale",
    explanation: "Formattazione che cambia in base a una condizione.",
  },
  "loss.style.map": {
    title: "Attributo di stile",
    explanation: "Un attributo di stile non compreso tra quelli supportati.",
  },
  "loss.style.refs": {
    title: "Riferimento di stile",
    explanation: "Un riferimento a uno stile con nome che non è stato risolto.",
  },
  "loss.style.templates": {
    title: "Modello di stile",
    explanation: "Un modello di stile con nome.",
  },
  "loss.total.definitions": {
    title: "Totale progressivo",
    explanation: "Un totale calcolato dal motore del report originale.",
  },
  "loss.total.fieldless": {
    title: "Totale del conteggio righe",
    explanation: "Un totale che conta le righe.",
  },
  "loss.total.summary": {
    title: "Totale di riepilogo",
    explanation: "Un valore di riepilogo in un piè di pagina di gruppo o del report.",
  },
};

function humanizeCatalogId(catalogId: string): string {
  const tail = catalogId.replace(/^loss\./, "").split(".").pop() ?? catalogId;
  const words = tail.replace(/[-_]+/g, " ").trim();
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : catalogId;
}

export function lossCatalogCopy(
  catalogId: string,
  locale: Locale = "en"
): LossCatalogCopy {
  if (locale === "it") {
    const italian = LOSS_CATALOG_COPY_IT[catalogId];
    if (italian) {
      return italian;
    }
  }
  return (
    LOSS_CATALOG_COPY[catalogId] ?? {
      title: humanizeCatalogId(catalogId),
      explanation: pick(
        locale,
        "A construct from the original report that rpt-studio could not map automatically.",
        "Un costrutto del report originale che rpt-studio non è riuscito a mappare automaticamente."
      ),
    }
  );
}

export function lossStatusLabel(
  status: IrLossEntry["status"],
  locale: Locale = "en"
): string {
  return status === "open"
    ? pick(locale, "Needs attention", "Da controllare")
    : pick(locale, "Not portable", "Non trasferibile");
}

export function lossStatusHelp(
  status: IrLossEntry["status"],
  locale: Locale = "en"
): string {
  return status === "open"
    ? pick(
        locale,
        "rpt-studio could not map this construct automatically. Fix it here, or leave it visible in the ledger.",
        "rpt-studio non ha potuto mappare automaticamente questo costrutto. Correggilo qui o lascialo visibile nel registro."
      )
    : pick(
        locale,
        "This construct depends on something the product deliberately does not execute.",
        "Questo costrutto dipende da qualcosa che il prodotto non esegue deliberatamente."
      );
}

const OUT_OF_SCOPE_REASON_PREFIXES = [
  "hostdata",
  "fontlicense",
  "foreignruntime",
  "nativelibrary",
];

/**
 * Picks the field that carries the closed OutOfScope reason prefix. New
 * importers put `<reason>: <detail>` in `message`; legacy entries may carry the
 * bare reason in `payload`. A blank or unrelated payload must not hide a
 * valid message.
 */
export function lossOutOfScopeReasonSource(entry: {
  payload?: string;
  message?: string;
}): string | undefined {
  for (const candidate of [entry.message, entry.payload]) {
    const text = (candidate ?? "").trim();
    const lower = text.toLowerCase();
    if (text && OUT_OF_SCOPE_REASON_PREFIXES.some((prefix) => lower.startsWith(prefix))) {
      return text;
    }
  }
  return entry.payload ?? entry.message;
}

/** The closed OutOfScope reasons (D014) in plain language. */
export function lossOutOfScopeReason(
  payload: string | undefined,
  locale: Locale = "en"
): string {
  const text = (payload ?? "").trim().toLowerCase();
  if (text.startsWith("hostdata")) {
    return pick(
      locale,
      "The data, query and connection stay with your host application. rpt-studio maps the declared shape to the neutral data model and renders the data supplied at runtime; it never connects to a database.",
      "I dati, la query e la connessione restano nell'applicazione host. rpt-studio mappa la struttura dichiarata sul modello dati neutro e disegna i dati forniti a runtime; non si collega mai a un database."
    );
  }
  if (text.startsWith("fontlicense")) {
    return pick(
      locale,
      "The original font cannot be embedded for licensing reasons. Printing uses standard fonts.",
      "Il font originale non può essere incorporato per motivi di licenza. La stampa usa font standard."
    );
  }
  if (text.startsWith("foreignruntime")) {
    return pick(
      locale,
      "The original report runs Java or .NET code. rpt-studio does not execute foreign code.",
      "Il report originale esegue codice Java o .NET. rpt-studio non esegue codice esterno."
    );
  }
  if (text.startsWith("nativelibrary")) {
    return pick(
      locale,
      "It needs a native library (DLL or UFL) that is not available here.",
      "Richiede una libreria nativa (DLL o UFL) non disponibile qui."
    );
  }
  return pick(
    locale,
    "This construct cannot be represented in the rpt-studio format.",
    "Questo costrutto non può essere rappresentato nel formato rpt-studio."
  );
}

export function lossProvenance(
  entry: IrLossEntry,
  importer: string | undefined,
  locale: Locale = "en"
): string {
  const source = entry.sourceRef?.trim();
  if (locale === "it") {
    const origin = importer ? `report ${importer}` : "report importato";
    return source ? `Da "${source}" nel ${origin}` : `Dal ${origin}`;
  }
  const origin = importer ? `${importer} report` : "imported report";
  return source ? `From "${source}" in the ${origin}` : `From the ${origin}`;
}

export type DecisionState = "pending" | "applied" | "orphan";

export function decisionStateLabel(
  state: DecisionState,
  locale: Locale = "en"
): string {
  switch (state) {
    case "pending":
      return pick(locale, "Waiting for the next import", "In attesa della prossima importazione");
    case "applied":
      return pick(locale, "Applied", "Applicata");
    case "orphan":
      return pick(locale, "No longer matches", "Non corrisponde più");
  }
}
