// Italian copy for the block catalog and Props sections (D017 / WP31, U5).
// English stays the source of truth: `blocks.ts` supplies block labels,
// details and field definitions, and this module only carries the Italian
// side. Pure and vscode-free, so the host and both webviews can share it.
//
// Each per-block `fields` record mirrors the fields declared by `blocks.ts`
// (including the shared v2 metadata merged into every block). The positioned
// frame/grid fields that `propsModel.fieldsForBlock` adds are shared by every
// block, so they live once in `POSITIONED_FIELD_COPY` and
// `localizeFieldDefs` falls back to them. Option values never change; only
// their display labels are translated.
import { BLOCKS, PAGE_BLOCK, PROPS_SECTIONS } from "./blocks";
import type { BlockFieldDef, BlockType, PropsSection } from "./blocks";
import type { Locale } from "./i18n";

export interface BlockFieldCopy {
  label: string;
  help: string;
  /** Italian labels keyed by the English option value. */
  options?: Record<string, string>;
}

export interface BlockCopy {
  label: string;
  detail: string;
  fields: Record<string, BlockFieldCopy>;
}

/** Fields merged into every block by `blocks.ts` (v2 metadata). */
const SHARED_BLOCK_FIELD_COPY: Record<string, BlockFieldCopy> = {
  label: {
    label: "Nome nella struttura",
    help: "Un nome breve mostrato nella struttura e nei suggerimenti. Non cambia il testo stampato.",
  },
  notes: {
    label: "Note",
    help: "Una nota per te e per chi collabora. Non viene mai stampata.",
  },
  "behavior.overflow": {
    label: "Contenuto lungo",
    help: "Cosa succede quando il testo è più alto o più largo del blocco.",
    options: {
      default: "A capo sulla riga successiva",
      wrap: "Sempre a capo",
      truncate: "Taglia il testo",
    },
  },
  "behavior.anchor": {
    label: "Comportamento di posizione",
    help: "Flottante segue il contenuto circostante; fisso resta nella stessa posizione sulla pagina.",
    options: {
      default: "Segue la pagina",
      float: "Flottante",
      fixed: "Fisso alla pagina",
    },
  },
};

/** Positioned-only fields merged into block props by `propsModel.fieldsForBlock`. */
const POSITIONED_FIELD_COPY: Record<string, BlockFieldCopy> = {
  "frame.x": {
    label: "Sinistra",
    help: "Distanza dal bordo sinistro dell'area che contiene il blocco.",
  },
  "frame.y": {
    label: "Alto",
    help: "Distanza dal bordo superiore dell'area che contiene il blocco.",
  },
  "frame.width": {
    label: "Larghezza",
    help: "Quanto è largo il blocco.",
  },
  "frame.height": {
    label: "Altezza",
    help: "Quanto è alto il blocco.",
  },
  "grid.col": {
    label: "Colonna della griglia",
    help: "Colonna in cui inizia il blocco (0 è la prima colonna).",
  },
  "grid.span": {
    label: "Colonne occupate",
    help: "Quante colonne della griglia occupa il blocco.",
  },
};

const BREAK_OPTIONS: Record<string, string> = {
  auto: "Nessuna interruzione forzata",
  page: "Sempre",
  avoid: "Evita se possibile",
};

const AGGREGATION_OPTIONS: Record<string, string> = {
  sum: "Somma",
  count: "Conteggio",
  countDistinct: "Conteggio distinti",
  avg: "Media",
  min: "Minimo",
  max: "Massimo",
  stDev: "Deviazione standard campionaria",
  stDevP: "Deviazione standard della popolazione",
  var: "Varianza campionaria",
  varP: "Varianza della popolazione",
};

export const BLOCK_COPY_IT: Record<BlockType, BlockCopy> = {
  Section: {
    label: "Sezione",
    detail: "Raggruppa i blocchi figli in un'area della pagina.",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      role: {
        label: "Area della pagina",
        help: "Come questa sezione partecipa all'impaginazione. La maggior parte delle sezioni è un'area semplice.",
        options: {
          none: "Area semplice",
          pageHeader: "In cima a ogni pagina",
          pageFooter: "In fondo a ogni pagina",
          reportHeader: "Inizio del report",
          reportFooter: "Fine del report",
          groupHeader: "Inizio di ogni gruppo",
          groupFooter: "Fine di ogni gruppo",
          detail: "Dettaglio ripetuto",
        },
      },
      breakBefore: {
        label: "Nuova pagina prima",
        help: "Forza un'interruzione di pagina prima di questo blocco o chiedi di evitarla quando possibile.",
        options: { ...BREAK_OPTIONS },
      },
      breakAfter: {
        label: "Nuova pagina dopo",
        help: "Forza un'interruzione di pagina dopo questo blocco o chiedi di evitarla quando possibile.",
        options: { ...BREAK_OPTIONS },
      },
      keepWithNext: {
        label: "Mantieni con il blocco successivo",
        help: "Evita un'interruzione di pagina tra questo blocco e il successivo.",
      },
    },
  },
  Text: {
    label: "Testo",
    detail: "Paragrafo statico riprodotto così com'è nel documento.",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      text: {
        label: "Testo",
        help: "Il testo stampato. Usa {{ path }} per mostrare il valore di un campo.",
      },
    },
  },
  Field: {
    label: "Campo",
    detail: "Campo dati collegato, mostrato in linea come {{ path }}.",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      fieldPath: {
        label: "Campo dati",
        help: "Percorso del valore, ad esempio customer.name.",
      },
    },
  },
  Repeat: {
    label: "Ripetizione",
    detail: "Scorre una raccolta; i blocchi figli vengono mostrati una volta per elemento.",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      collectionPath: {
        label: "Dati ripetuti",
        help: "Percorso della lista su cui si ripete questo blocco, ad esempio items.",
      },
      alias: {
        label: "Nome dell'elemento",
        help: "Il nome usato dentro la ripetizione per indicare una riga, ad esempio item.Amount.",
      },
      keepWithNext: {
        label: "Mantieni con il blocco successivo",
        help: "Evita un'interruzione di pagina tra questo blocco e il successivo.",
      },
    },
  },
  Conditional: {
    label: "Condizione",
    detail: "Mostra i blocchi figli solo quando la condizione su un campo è soddisfatta.",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      fieldPath: {
        label: "Campo dati",
        help: "Il valore controllato dalla condizione.",
      },
      operator: {
        label: "Condizione",
        help: "Come viene verificato il valore.",
        options: {
          truthy: "ha un valore",
          falsy: "è vuoto o falso",
          equals: "è uguale a",
          notEquals: "è diverso da",
        },
      },
      value: {
        label: "Confronta con",
        help: "Il valore da confrontare quando la condizione è «è uguale a» o «è diverso da».",
      },
    },
  },
  Image: {
    label: "Immagine",
    detail:
      "Immagine: un percorso relativo al reportset o un URI data: incorporato; se vuoto, mostra un riquadro segnaposto esplicito (docs/formats/rpts-v2.md §5.6).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      "image.source": {
        label: "File immagine",
        help: "Un percorso nella cartella del report (ad esempio assets/logo.png) o un URI data: incorporato.",
      },
      "image.fit": {
        label: "Adattamento dell'immagine",
        help: "Cosa succede quando l'immagine e il riquadro hanno proporzioni diverse.",
        options: {
          contain: "Mostra tutta l'immagine",
          cover: "Riempi il riquadro (ritaglia i bordi)",
          fill: "Allunga per riempire il riquadro",
        },
      },
    },
  },
  Table: {
    label: "Tabella",
    detail: "Griglia con righe, celle e unioni di colonne o righe (docs/FORMAT.md §Tables).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
    },
  },
  Checkbox: {
    label: "Casella di controllo",
    detail:
      "Valore booleano: si collega tramite un percorso di campo o uno script (docs/FORMAT.md §Checkbox).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      fieldPath: {
        label: "Campo dati",
        help: "Un valore vero/falso; la casella è selezionata quando è vero.",
      },
    },
  },
  Barcode: {
    label: "Codice a barre",
    detail:
      "Simbolo: simbologie predefinite e un valore collegato come un campo (docs/FORMAT.md §Barcode).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      fieldPath: {
        label: "Campo valore",
        help: "Il valore codificato nel codice a barre.",
      },
      symbology: {
        label: "Tipo di codice a barre",
        help: "La simbologia usata per disegnare le barre o i punti.",
        options: {
          code128: "Code 128",
          code39: "Code 39",
          ean13: "EAN-13",
          qr: "Codice QR",
        },
      },
    },
  },
  Crosstab: {
    label: "Tabella incrociata",
    detail:
      "Tabella pivot: una chiave di riga, una chiave di colonna, una misura e un'aggregazione; la matrice viene calcolata durante la generazione del documento (docs/FORMAT.md §Crosstab).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      rowKeyPath: {
        label: "Righe",
        help: "Campo i cui valori diventano le righe della matrice.",
      },
      colKeyPath: {
        label: "Colonne",
        help: "Campo i cui valori diventano le colonne della matrice.",
      },
      measurePath: {
        label: "Valore da aggregare",
        help: "Il numero sommato (o contato) in ogni cella.",
      },
      agg: {
        label: "Aggrega per",
        help: "Come viene aggregato il valore in ogni cella.",
        options: { ...AGGREGATION_OPTIONS },
      },
    },
  },
  Chart: {
    label: "Grafico",
    detail:
      "Grafico: un tipo (barre/linee/torta), un percorso delle categorie e la serie di valori; i punti vengono aggregati durante la generazione del documento (docs/FORMAT.md §Chart).",
    fields: {
      ...SHARED_BLOCK_FIELD_COPY,
      kind: {
        label: "Tipo di grafico",
        help: "Come vengono disegnati i valori.",
        options: {
          bar: "Barre",
          line: "Linee",
          pie: "Torta",
        },
      },
      categoryPath: {
        label: "Categorie",
        help: "Campo i cui valori etichettano i punti, ad esempio product.category.",
      },
      seriesPath: {
        label: "Valori",
        help: "Il numero tracciato per ogni categoria, ad esempio order.total.",
      },
      seriesAgg: {
        label: "Aggrega per",
        help: "Come vengono aggregati i valori per categoria.",
        options: { ...AGGREGATION_OPTIONS },
      },
    },
  },
};

export const PROPS_SECTION_COPY_IT: Record<PropsSection, string> = {
  content: "Contenuto",
  data: "Dati",
  pagination: "Impaginazione",
  appearance: "Aspetto",
  advanced: "Avanzate",
};

function pick(locale: Locale, english: string, italian: string): string {
  return locale === "it" ? italian : english;
}

export function blockLabel(type: BlockType, locale: Locale): string {
  const english = BLOCKS[type]?.label ?? type;
  return pick(locale, english, BLOCK_COPY_IT[type]?.label ?? english);
}

export function blockDetail(type: BlockType, locale: Locale): string {
  const english = BLOCKS[type]?.detail ?? "";
  return pick(locale, english, BLOCK_COPY_IT[type]?.detail ?? english);
}

export function propsSectionLabel(section: PropsSection, locale: Locale): string {
  const english = PROPS_SECTIONS.find((entry) => entry.id === section)?.label ?? section;
  return pick(locale, english, PROPS_SECTION_COPY_IT[section] ?? english);
}

/** Clone the English field defs with Italian labels/help/options. Unknown keys fall back to English. */
export function localizeFieldDefs(
  type: BlockType,
  fields: Record<string, BlockFieldDef>,
  locale: Locale
): Record<string, BlockFieldDef> {
  const copy = locale === "it" ? BLOCK_COPY_IT[type]?.fields : undefined;
  const positioned = locale === "it" ? POSITIONED_FIELD_COPY : undefined;
  const out: Record<string, BlockFieldDef> = {};
  for (const [key, field] of Object.entries(fields)) {
    const italian = copy?.[key] ?? positioned?.[key];
    const options = field.options?.map((option) => ({
      ...option,
      label: italian?.options?.[option.value] ?? option.label,
    }));
    out[key] = {
      ...field,
      ...(italian ? { label: italian.label, help: italian.help } : {}),
      ...(options ? { options } : {}),
    };
  }
  return out;
}

/** The page pseudo-block (not a BlockType) shares the same field shape. */
export const PAGE_COPY_IT: BlockCopy = {
  label: "Pagina",
  detail:
    "Geometria della pagina per l'intero reportset: formato, margini, intestazione e piè di pagina.",
  fields: {
    size: {
      label: "Formato pagina",
      help: "Il formato carta usato per anteprima e stampa.",
      options: {
        A4: "A4",
        A5: "A5",
        Letter: "Letter",
        Legal: "Legal",
        Custom: "Personalizzato",
      },
    },
    width: { label: "Larghezza pagina", help: "Larghezza personalizzata della pagina." },
    height: { label: "Altezza pagina", help: "Altezza personalizzata della pagina." },
    "margin.top": {
      label: "Margine superiore",
      help: "Spazio tra il bordo superiore della pagina e il contenuto.",
    },
    "margin.right": {
      label: "Margine destro",
      help: "Spazio tra il bordo destro della pagina e il contenuto.",
    },
    "margin.bottom": {
      label: "Margine inferiore",
      help: "Spazio tra il bordo inferiore della pagina e il contenuto.",
    },
    "margin.left": {
      label: "Margine sinistro",
      help: "Spazio tra il bordo sinistro della pagina e il contenuto.",
    },
    runningHeader: {
      label: "Intestazione su ogni pagina",
      help: "Testo stampato in cima a ogni pagina. Sono disponibili {{ page }} e {{ pages }}.",
    },
    runningFooter: {
      label: "Piè di pagina su ogni pagina",
      help: "Testo stampato in fondo a ogni pagina. Sono disponibili {{ page }} e {{ pages }}.",
    },
    showPageNumbers: {
      label: "Mostra i numeri di pagina",
      help: "Stampa il numero della pagina corrente nel piè di pagina.",
    },
    columns: {
      label: "Colonne della pagina",
      help: "Dividi la pagina in colonne in stile giornale.",
    },
    "grid.columns": {
      label: "Colonne della griglia",
      help: "Numero di colonne della griglia di impaginazione. Rimuovere la griglia toglie anche l'allineamento alla griglia dai blocchi.",
    },
  },
};

export function pageLabel(locale: Locale): string {
  return pick(locale, PAGE_BLOCK.label, PAGE_COPY_IT.label);
}

export function pageDetail(locale: Locale): string {
  return pick(locale, PAGE_BLOCK.detail, PAGE_COPY_IT.detail);
}

/** The root Page pseudo-block fields, localized. */
export function localizePageFields(
  fields: Record<string, BlockFieldDef>,
  locale: Locale
): Record<string, BlockFieldDef> {
  const copy = locale === "it" ? PAGE_COPY_IT.fields : undefined;
  const out: Record<string, BlockFieldDef> = {};
  for (const [key, field] of Object.entries(fields)) {
    const italian = copy?.[key];
    const options = field.options?.map((option) => ({
      ...option,
      label: italian?.options?.[option.value] ?? option.label,
    }));
    out[key] = {
      ...field,
      ...(italian ? { label: italian.label, help: italian.help } : {}),
      ...(options ? { options } : {}),
    };
  }
  return out;
}
