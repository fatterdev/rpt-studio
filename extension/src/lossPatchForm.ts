// Guided loss fixes (D017 / WP30). Each capability-backed patch kind gets a
// small form model (labels, options, help) plus a pure builder that validates
// the values before the host applies the patch. `style` stays JSON-only: its
// closed struct has no useful generic form. The JSON editor remains available
// for every kind (the raw fallback).
import { IrCrosstabAgg } from "./ir";
import {
  LossPatch,
  canonicalJson,
  checkFormatPattern,
  findNodeAnywhere,
} from "./lossLedger";
import type { ProjectIR } from "./ir";
import type { Locale } from "./i18n";

export type LossFormValue = string | boolean;

export interface LossFormField {
  key: string;
  label: string;
  type: "text" | "select" | "checkbox";
  options?: { label: string; value: string }[];
  help?: string;
  placeholder?: string;
}

export interface LossFormDef {
  kind: LossPatch["kind"];
  title: string;
  intro: string;
  fields: LossFormField[];
}

const AGG_OPTIONS = [
  { label: "Sum", value: "sum" },
  { label: "Count", value: "count" },
  { label: "Count distinct", value: "countDistinct" },
  { label: "Average", value: "avg" },
  { label: "Minimum", value: "min" },
  { label: "Maximum", value: "max" },
  { label: "Sample standard deviation", value: "stDev" },
  { label: "Population standard deviation", value: "stDevP" },
  { label: "Sample variance", value: "var" },
  { label: "Population variance", value: "varP" },
];

const AGGS = new Set(AGG_OPTIONS.map((option) => option.value));

const FORM_DEFS: Partial<Record<LossPatch["kind"], LossFormDef>> = {
  binding: {
    kind: "binding",
    title: "Bind the value",
    intro: "Write the expression that produces the value for this block.",
    fields: [
      {
        key: "expr",
        label: "Expression",
        type: "text",
        help: "A Rhai expression, for example row.Amount * 2.",
        placeholder: "row.Amount",
      },
    ],
  },
  filter: {
    kind: "filter",
    title: "Keep rows when",
    intro: "Rows are kept when this expression is true.",
    fields: [
      {
        key: "filter",
        label: "Expression",
        type: "text",
        help: "A Rhai expression over the current row, for example row.Status == \"open\".",
        placeholder: "row.Status == \"open\"",
      },
    ],
  },
  visibility: {
    kind: "visibility",
    title: "Hide when",
    intro: "The block is hidden when this expression is true.",
    fields: [
      {
        key: "expr",
        label: "Expression",
        type: "text",
        help: "A Rhai expression, for example row.Total == 0.",
        placeholder: "row.Total == 0",
      },
    ],
  },
  chart: {
    kind: "chart",
    title: "Describe the chart",
    intro: "Choose one category field, one value field and how the values are summarized.",
    fields: [
      {
        key: "kind",
        label: "Chart type",
        type: "select",
        options: [
          { label: "Bar", value: "bar" },
          { label: "Line", value: "line" },
          { label: "Pie", value: "pie" },
        ],
      },
      {
        key: "categoryPath",
        label: "Categories",
        type: "text",
        help: "Field whose values label the points.",
        placeholder: "row.Category",
      },
      {
        key: "seriesPath",
        label: "Values",
        type: "text",
        help: "The number plotted for each category.",
        placeholder: "row.Amount",
      },
      { key: "seriesAgg", label: "Summarize by", type: "select", options: AGG_OPTIONS },
    ],
  },
  crosstab: {
    kind: "crosstab",
    title: "Describe the crosstab",
    intro: "Choose the row key, the column key, the value and the aggregation.",
    fields: [
      { key: "rowKeyPath", label: "Rows", type: "text", placeholder: "row.Category" },
      { key: "colKeyPath", label: "Columns", type: "text", placeholder: "row.Region" },
      {
        key: "measurePath",
        label: "Value to aggregate",
        type: "text",
        help: "Not needed for Count / Count distinct.",
        placeholder: "row.Amount",
      },
      { key: "agg", label: "Summarize by", type: "select", options: AGG_OPTIONS },
    ],
  },
  barcode: {
    kind: "barcode",
    title: "Choose the barcode type",
    intro: "The value comes from the block's data field.",
    fields: [
      {
        key: "symbology",
        label: "Barcode type",
        type: "select",
        options: [
          { label: "Code 128", value: "code128" },
          { label: "Code 39", value: "code39" },
          { label: "EAN-13", value: "ean13" },
          { label: "QR code", value: "qr" },
        ],
      },
    ],
  },
  format: {
    kind: "format",
    title: "Set the display format",
    intro: "Choose the value type and a pattern from the supported grammar.",
    fields: [
      {
        key: "kind",
        label: "Value type",
        type: "select",
        options: [
          { label: "Number", value: "number" },
          { label: "Date", value: "date" },
          { label: "Yes / no", value: "boolean" },
        ],
      },
      {
        key: "pattern",
        label: "Pattern",
        type: "text",
        help: "Number: #,##0.00 · Date: dd/MM/yyyy · Yes/no: yesNo.",
        placeholder: "#,##0.00",
      },
    ],
  },
  param: {
    kind: "param",
    title: "Describe the parameter",
    intro: "Set the prompt shown when the host asks for a value.",
    fields: [
      { key: "prompt", label: "Prompt", type: "text", placeholder: "Choose a customer" },
      {
        key: "default",
        label: "Default value",
        type: "text",
        help: "Optional. Leave empty for no default.",
      },
      {
        key: "multi",
        label: "Accepts several values",
        type: "checkbox",
        help: "The value binds as a list.",
      },
    ],
  },
  groupKey: {
    kind: "groupKey",
    title: "Describe the group",
    intro: "Choose the key that starts a new group and how rows are ordered.",
    fields: [
      {
        key: "groupId",
        label: "Group id",
        type: "text",
        help: "Letters, digits, dashes and underscores only.",
        placeholder: "group1",
      },
      {
        key: "keyPath",
        label: "Group by",
        type: "text",
        help: "The field whose value starts a new group.",
        placeholder: "row.Category",
      },
      {
        key: "sortDir",
        label: "Row order",
        type: "select",
        options: [
          { label: "Ascending", value: "asc" },
          { label: "Descending", value: "desc" },
          { label: "No explicit order", value: "none" },
        ],
      },
    ],
  },
};

/** Italian labels for the same aggregation values (the value set stays shared). */
const AGG_OPTIONS_IT = [
  { label: "Somma", value: "sum" },
  { label: "Conteggio", value: "count" },
  { label: "Conteggio distinti", value: "countDistinct" },
  { label: "Media", value: "avg" },
  { label: "Minimo", value: "min" },
  { label: "Massimo", value: "max" },
  { label: "Deviazione standard del campione", value: "stDev" },
  { label: "Deviazione standard della popolazione", value: "stDevP" },
  { label: "Varianza del campione", value: "var" },
  { label: "Varianza della popolazione", value: "varP" },
];

const FORM_DEFS_IT: Partial<Record<LossPatch["kind"], LossFormDef>> = {
  binding: {
    kind: "binding",
    title: "Collega il valore",
    intro: "Scrivi l'espressione che produce il valore per questo blocco.",
    fields: [
      {
        key: "expr",
        label: "Espressione",
        type: "text",
        help: "Un'espressione Rhai, ad esempio row.Amount * 2.",
        placeholder: "row.Amount",
      },
    ],
  },
  filter: {
    kind: "filter",
    title: "Mantieni le righe se",
    intro: "Le righe vengono mantenute quando questa espressione è vera.",
    fields: [
      {
        key: "filter",
        label: "Espressione",
        type: "text",
        help: "Un'espressione Rhai sulla riga corrente, ad esempio row.Status == \"open\".",
        placeholder: "row.Status == \"open\"",
      },
    ],
  },
  visibility: {
    kind: "visibility",
    title: "Nascondi se",
    intro: "Il blocco viene nascosto quando questa espressione è vera.",
    fields: [
      {
        key: "expr",
        label: "Espressione",
        type: "text",
        help: "Un'espressione Rhai, ad esempio row.Total == 0.",
        placeholder: "row.Total == 0",
      },
    ],
  },
  chart: {
    kind: "chart",
    title: "Descrivi il grafico",
    intro: "Scegli un campo per le categorie, uno per i valori e come riepilogare i valori.",
    fields: [
      {
        key: "kind",
        label: "Tipo di grafico",
        type: "select",
        options: [
          { label: "A barre", value: "bar" },
          { label: "A linee", value: "line" },
          { label: "A torta", value: "pie" },
        ],
      },
      {
        key: "categoryPath",
        label: "Categorie",
        type: "text",
        help: "Campo i cui valori etichettano i punti.",
        placeholder: "row.Category",
      },
      {
        key: "seriesPath",
        label: "Valori",
        type: "text",
        help: "Il numero rappresentato per ogni categoria.",
        placeholder: "row.Amount",
      },
      {
        key: "seriesAgg",
        label: "Riepiloga con",
        type: "select",
        options: AGG_OPTIONS_IT,
      },
    ],
  },
  crosstab: {
    kind: "crosstab",
    title: "Descrivi la tabella incrociata",
    intro: "Scegli la chiave di riga, la chiave di colonna, il valore e l'aggregazione.",
    fields: [
      { key: "rowKeyPath", label: "Righe", type: "text", placeholder: "row.Category" },
      { key: "colKeyPath", label: "Colonne", type: "text", placeholder: "row.Region" },
      {
        key: "measurePath",
        label: "Valore da aggregare",
        type: "text",
        help: "Non serve per Conteggio / Conteggio distinti.",
        placeholder: "row.Amount",
      },
      {
        key: "agg",
        label: "Riepiloga con",
        type: "select",
        options: AGG_OPTIONS_IT,
      },
    ],
  },
  barcode: {
    kind: "barcode",
    title: "Scegli il tipo di codice a barre",
    intro: "Il valore proviene dal campo dati del blocco.",
    fields: [
      {
        key: "symbology",
        label: "Tipo di codice a barre",
        type: "select",
        options: [
          { label: "Code 128", value: "code128" },
          { label: "Code 39", value: "code39" },
          { label: "EAN-13", value: "ean13" },
          { label: "Codice QR", value: "qr" },
        ],
      },
    ],
  },
  format: {
    kind: "format",
    title: "Imposta il formato di visualizzazione",
    intro: "Scegli il tipo di valore e un modello dalla sintassi supportata.",
    fields: [
      {
        key: "kind",
        label: "Tipo di valore",
        type: "select",
        options: [
          { label: "Numero", value: "number" },
          { label: "Data", value: "date" },
          { label: "Sì / no", value: "boolean" },
        ],
      },
      {
        key: "pattern",
        label: "Modello",
        type: "text",
        help: "Numero: #,##0.00 · Data: dd/MM/yyyy · Sì/no: yesNo.",
        placeholder: "#,##0.00",
      },
    ],
  },
  param: {
    kind: "param",
    title: "Descrivi il parametro",
    intro: "Imposta il messaggio mostrato quando l'host chiede un valore.",
    fields: [
      { key: "prompt", label: "Messaggio", type: "text", placeholder: "Scegli un cliente" },
      {
        key: "default",
        label: "Valore predefinito",
        type: "text",
        help: "Facoltativo. Lascia vuoto per nessun valore predefinito.",
      },
      {
        key: "multi",
        label: "Accetta più valori",
        type: "checkbox",
        help: "Il valore viene collegato come elenco.",
      },
    ],
  },
  groupKey: {
    kind: "groupKey",
    title: "Descrivi il gruppo",
    intro: "Scegli la chiave che apre un nuovo gruppo e come ordinare le righe.",
    fields: [
      {
        key: "groupId",
        label: "Id gruppo",
        type: "text",
        help: "Solo lettere, cifre, trattini e trattini bassi.",
        placeholder: "group1",
      },
      {
        key: "keyPath",
        label: "Raggruppa per",
        type: "text",
        help: "Il campo il cui valore apre un nuovo gruppo.",
        placeholder: "row.Category",
      },
      {
        key: "sortDir",
        label: "Ordine delle righe",
        type: "select",
        options: [
          { label: "Crescente", value: "asc" },
          { label: "Decrescente", value: "desc" },
          { label: "Nessun ordine esplicito", value: "none" },
        ],
      },
    ],
  },
};

export function lossFormDef(
  kind: LossPatch["kind"],
  locale: Locale = "en"
): LossFormDef | undefined {
  if (locale === "it") {
    const italian = FORM_DEFS_IT[kind];
    if (italian) {
      return italian;
    }
  }
  return FORM_DEFS[kind];
}

/** The current values of a patch, for the guided form. */
export function lossFormValues(patch: LossPatch): Record<string, LossFormValue> {
  switch (patch.kind) {
    case "binding":
    case "visibility":
      return { expr: patch.expr.source };
    case "filter":
      return { filter: patch.filter.source };
    case "chart":
      return {
        kind: patch.chart.kind,
        categoryPath: patch.chart.categoryPath,
        seriesPath: patch.chart.series[0]?.path ?? "",
        seriesAgg: patch.chart.series[0]?.agg ?? "sum",
      };
    case "crosstab":
      return {
        rowKeyPath: patch.crosstab.rowKeyPath,
        colKeyPath: patch.crosstab.colKeyPath,
        measurePath: patch.crosstab.measurePath,
        agg: patch.crosstab.agg,
      };
    case "barcode":
      return { symbology: patch.symbology };
    case "format":
      return { kind: patch.format.kind, pattern: patch.format.pattern };
    case "param":
      return {
        prompt: patch.prompt ?? "",
        default: patch.default === undefined ? "" : String(patch.default),
        multi: patch.multi === true,
      };
    case "groupKey":
      return {
        groupId: patch.groupId,
        keyPath: patch.keyPath,
        sortDir: patch.sortDir ?? "asc",
      };
    case "style":
    case "edit":
      return {};
  }
}

function text(values: Record<string, LossFormValue>, key: string): string {
  const value = values[key];
  return typeof value === "string" ? value.trim() : "";
}

function bool(values: Record<string, LossFormValue>, key: string): boolean {
  return values[key] === true;
}

function fail(error: string): { ok: false; error: string } {
  return { ok: false, error };
}

/** Validates the guided values and builds the patch the host applies. */
export function buildLossPatch(
  base: LossPatch,
  values: Record<string, LossFormValue>
): { ok: true; patch: LossPatch } | { ok: false; error: string } {
  switch (base.kind) {
    case "binding": {
      const source = text(values, "expr");
      return source
        ? { ok: true, patch: { kind: "binding", nodeId: base.nodeId, expr: { lang: "rhai", source } } }
        : fail("Enter the expression that produces the value.");
    }
    case "filter": {
      const source = text(values, "filter");
      return source
        ? { ok: true, patch: { kind: "filter", nodeId: base.nodeId, filter: { lang: "rhai", source } } }
        : fail("Enter the row filter expression.");
    }
    case "visibility": {
      const source = text(values, "expr");
      return source
        ? { ok: true, patch: { kind: "visibility", nodeId: base.nodeId, expr: { lang: "rhai", source } } }
        : fail("Enter the expression that hides the block.");
    }
    case "chart": {
      const categoryPath = text(values, "categoryPath");
      const seriesPath = text(values, "seriesPath");
      const seriesAgg = text(values, "seriesAgg") as IrCrosstabAgg;
      const kind = text(values, "kind");
      if (!categoryPath) {
        return fail("Choose the field whose values label the points.");
      }
      if (!seriesPath) {
        return fail("Choose the value field plotted for each category.");
      }
      if (!["bar", "line", "pie"].includes(kind)) {
        return fail("Choose a chart type.");
      }
      if (!AGGS.has(seriesAgg)) {
        return fail("Choose how the values are summarized.");
      }
      return {
        ok: true,
        patch: {
          kind: "chart",
          nodeId: base.nodeId,
          chart: {
            kind: kind as "bar" | "line" | "pie",
            categoryPath,
            series: [{ path: seriesPath, agg: seriesAgg }],
          },
        },
      };
    }
    case "crosstab": {
      const rowKeyPath = text(values, "rowKeyPath");
      const colKeyPath = text(values, "colKeyPath");
      const measurePath = text(values, "measurePath");
      const agg = text(values, "agg") as IrCrosstabAgg;
      if (!rowKeyPath || !colKeyPath) {
        return fail("Choose the row and column fields.");
      }
      if (!AGGS.has(agg)) {
        return fail("Choose how the values are summarized.");
      }
      if (!measurePath && agg !== "count" && agg !== "countDistinct") {
        return fail("Choose the value to aggregate (or use Count / Count distinct).");
      }
      return {
        ok: true,
        patch: {
          kind: "crosstab",
          nodeId: base.nodeId,
          crosstab: { rowKeyPath, colKeyPath, measurePath, agg },
        },
      };
    }
    case "barcode": {
      const symbology = text(values, "symbology");
      if (!["code128", "code39", "ean13", "qr"].includes(symbology)) {
        return fail("Choose a supported barcode type.");
      }
      return {
        ok: true,
        patch: { kind: "barcode", nodeId: base.nodeId, symbology: symbology as "code128" | "code39" | "ean13" | "qr" },
      };
    }
    case "format": {
      const kind = text(values, "kind");
      const pattern = text(values, "pattern");
      if (!["number", "date", "boolean"].includes(kind)) {
        return fail("Choose the value type.");
      }
      if (!pattern) {
        return fail("Enter a format pattern.");
      }
      if (!checkFormatPattern(kind, pattern)) {
        return fail(`"${pattern}" is outside the supported ${kind} grammar.`);
      }
      return {
        ok: true,
        patch: {
          kind: "format",
          fieldPath: base.fieldPath,
          format: { kind: kind as "number" | "date" | "boolean", pattern },
        },
      };
    }
    case "param": {
      const prompt = text(values, "prompt");
      const defaultValue = text(values, "default");
      return {
        ok: true,
        patch: {
          kind: "param",
          fieldPath: base.fieldPath,
          ...(prompt ? { prompt } : {}),
          ...(defaultValue ? { default: defaultValue } : {}),
          multi: bool(values, "multi"),
        },
      };
    }
    case "groupKey": {
      const groupId = text(values, "groupId");
      const keyPath = text(values, "keyPath");
      const sortDir = text(values, "sortDir");
      if (!/^[A-Za-z0-9_-]+$/.test(groupId)) {
        return fail("The group id may only use letters, digits, dashes and underscores.");
      }
      if (!keyPath) {
        return fail("Choose the field that starts a new group.");
      }
      if (!["asc", "desc", "none"].includes(sortDir)) {
        return fail("Choose the row order.");
      }
      return {
        ok: true,
        patch: {
          kind: "groupKey",
          nodeId: base.nodeId,
          groupId,
          keyPath,
          sortDir: sortDir as "asc" | "desc" | "none",
        },
      };
    }
    case "style":
    case "edit":
      return fail("This fix has no guided form yet. Use the JSON editor.");
  }
}

/** A human target line for the guided form ("Chart · chart1"). */
export function lossPatchTarget(ir: ProjectIR, patch: LossPatch): string {
  if ("fieldPath" in patch) {
    return patch.fieldPath;
  }
  if (patch.kind === "edit") {
    return patch.summary;
  }
  const node = findNodeAnywhere(ir, patch.nodeId);
  const label = node?.label ? `${node.label} (${node.id})` : patch.nodeId;
  if (patch.kind === "groupKey") {
    return `${label} · group ${patch.groupId}`;
  }
  return label;
}

/** The canonical JSON the fallback editor shows. */
export function lossPatchJson(patch: LossPatch): string {
  return canonicalJson(patch);
}
