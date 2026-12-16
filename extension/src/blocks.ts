// Shared block catalog for the report designer. Pure data (no vscode/react deps) so
// it is importable from both the extension host (sidebar Toolbox) and the webviews
// (designer config + props panel editors). Field definitions are the single source
// of truth for what the Props panel renders.
//
// Field→IR mapping (v2, docs/formats/rpts-v2.md §5): Text→node.text ·
// Field/Checkbox/Barcode→node.data · Repeat→node.repeat ·
// Conditional→node.condition · Image→node.image · Section→node.role/styleHints ·
// Page→pageSetup/meta (root pseudo-block, not in the Toolbox).
//
// D017 / WP30 (Props IA): every field declares the section it belongs to and a
// human help line. Positioned-only fields carry `layout: "positioned"` so the
// host can hide them on flow documents (v2 invariant 11) through one pure
// filter (`propsModel.fieldsForBlock`).
export type BlockFieldType = "text" | "select" | "number" | "boolean" | "asset";

/** Props information architecture (D017 / WP30): Content → Data → Pagination →
 * Appearance → Advanced. A section with no visible field is never rendered. */
export type PropsSection = "content" | "data" | "pagination" | "appearance" | "advanced";

export const PROPS_SECTIONS: { id: PropsSection; label: string }[] = [
  { id: "content", label: "Content" },
  { id: "data", label: "Data" },
  { id: "pagination", label: "Pagination" },
  { id: "appearance", label: "Appearance" },
  { id: "advanced", label: "Advanced" },
];

export interface BlockFieldDef {
  type: BlockFieldType;
  label: string;
  /** Props section (WP30). */
  section: PropsSection;
  /** One-line human explanation, rendered as a help tooltip (WP30). */
  help: string;
  options?: { label: string; value: string }[];
  min?: number; // number fields
  max?: number;
  step?: number;
  /** Unit suffix. `"mm"` means the stored value is millimetres and the panel
   * converts it to the editor unit (D017 / WP30, `editorUnit`). */
  unit?: string;
  /** Only visible on a positioned document (v2 invariant 11). */
  layout?: "positioned";
}

export interface BlockDef {
  label: string;
  detail: string;
  icon: string; // codicon id
  fields: Record<string, BlockFieldDef>;
}

export type BlockType =
  | "Section"
  | "Text"
  | "Field"
  | "Repeat"
  | "Conditional"
  | "Image"
  | "Table"
  | "Checkbox"
  | "Barcode"
  | "Crosstab"
  | "Chart";

export const BLOCK_ORDER: BlockType[] = [
  "Section",
  "Text",
  "Field",
  "Repeat",
  "Conditional",
  "Image",
  "Table",
  "Checkbox",
  "Barcode",
  "Crosstab",
  "Chart",
];

export const BLOCKS: Record<BlockType, BlockDef> = {
  Section: {
    label: "Section",
    detail: "Container that groups child blocks into a page area.",
    icon: "layout",
    fields: {
      role: {
        type: "select",
        label: "Page area",
        section: "pagination",
        layout: "positioned",
        help: "How this section participates in pagination. Most sections are plain containers.",
        options: [
          { label: "Plain container", value: "none" },
          { label: "Top of every page", value: "pageHeader" },
          { label: "Bottom of every page", value: "pageFooter" },
          { label: "Start of the report", value: "reportHeader" },
          { label: "End of the report", value: "reportFooter" },
          { label: "Start of each group", value: "groupHeader" },
          { label: "End of each group", value: "groupFooter" },
          { label: "Repeating detail", value: "detail" },
        ],
      },
      breakBefore: {
        type: "select",
        label: "Start a new page before",
        section: "pagination",
        help: "Force a page break before this block, or ask the paginator to avoid one.",
        options: [
          { label: "No forced break", value: "auto" },
          { label: "Always", value: "page" },
          { label: "Avoid if possible", value: "avoid" },
        ],
      },
      breakAfter: {
        type: "select",
        label: "Start a new page after",
        section: "pagination",
        help: "Force a page break after this block, or ask the paginator to avoid one.",
        options: [
          { label: "No forced break", value: "auto" },
          { label: "Always", value: "page" },
          { label: "Avoid if possible", value: "avoid" },
        ],
      },
      keepWithNext: {
        type: "boolean",
        label: "Keep with next block",
        section: "pagination",
        help: "Avoid a page break between this block and the next one.",
      },
    },
  },
  Text: {
    label: "Text",
    detail: "Static paragraph rendered as-is in the document.",
    icon: "text-size",
    fields: {
      text: {
        type: "text",
        label: "Text",
        section: "content",
        help: "The printed text. Use {{ path }} to show a field value.",
      },
    },
  },
  Field: {
    label: "Field",
    detail: "Bound data field rendered inline as {{ path }}.",
    icon: "tag",
    fields: {
      fieldPath: {
        type: "text",
        label: "Data field",
        section: "data",
        help: "Path of the value, for example customer.name.",
      },
    },
  },
  Repeat: {
    label: "Repeat",
    detail: "Iterates a collection; children render once per item.",
    icon: "repeat",
    fields: {
      collectionPath: {
        type: "text",
        label: "Repeating data",
        section: "data",
        help: "Path of the list this block repeats over, for example items.",
      },
      alias: {
        type: "text",
        label: "Item name",
        section: "data",
        help: "The name used inside the repeat to refer to one row, for example item.Amount.",
      },
      keepWithNext: {
        type: "boolean",
        label: "Keep with next block",
        section: "pagination",
        help: "Avoid a page break between this block and the next one.",
      },
    },
  },
  Conditional: {
    label: "Conditional",
    detail: "Renders children only when the condition on a field matches.",
    icon: "filter",
    fields: {
      fieldPath: {
        type: "text",
        label: "Data field",
        section: "data",
        help: "The value the condition checks.",
      },
      operator: {
        type: "select",
        label: "Condition",
        section: "data",
        help: "How the value is tested.",
        options: [
          { label: "has a value", value: "truthy" },
          { label: "is empty or false", value: "falsy" },
          { label: "equals", value: "equals" },
          { label: "is different from", value: "notEquals" },
        ],
      },
      value: {
        type: "text",
        label: "Compare with",
        section: "data",
        help: "The value to compare against when the condition is equals / is different from.",
      },
    },
  },
  Image: {
    label: "Image",
    detail:
      "Image leaf: a reportset-relative path or a data: URI (empty = empty box, docs/formats/rpts-v2.md §5.6).",
    icon: "file-media",
    fields: {
      "image.source": {
        type: "asset",
        label: "Image file",
        section: "content",
        help: "A path inside the report folder (for example assets/logo.png) or an embedded data: URI.",
      },
      "image.fit": {
        type: "select",
        label: "How the image fits",
        section: "appearance",
        help: "What happens when the image and the box have different proportions.",
        options: [
          { label: "Show the whole image", value: "contain" },
          { label: "Fill the box (crop edges)", value: "cover" },
          { label: "Stretch to the box", value: "fill" },
        ],
      },
    },
  },
  Table: {
    label: "Table",
    detail: "Grid leaf with rows, cells and col/row spans (docs/FORMAT.md §Tables).",
    icon: "table",
    fields: {},
  },
  Checkbox: {
    label: "Checkbox",
    detail: "Boolean leaf: the value binds through a field path or script (docs/FORMAT.md §Checkbox).",
    icon: "checkbox",
    fields: {
      fieldPath: {
        type: "text",
        label: "Data field",
        section: "data",
        help: "A true/false value; the box is checked when it is true.",
      },
    },
  },
  Barcode: {
    label: "Barcode",
    detail: "Symbol leaf: the closed symbology set + a value bound like a field (docs/FORMAT.md §Barcode).",
    icon: "barcode",
    fields: {
      fieldPath: {
        type: "text",
        label: "Value field",
        section: "data",
        help: "The value encoded in the barcode.",
      },
      symbology: {
        type: "select",
        label: "Barcode type",
        section: "data",
        help: "The symbology used to draw the bars or dots.",
        options: [
          { label: "Code 128", value: "code128" },
          { label: "Code 39", value: "code39" },
          { label: "EAN-13", value: "ean13" },
          { label: "QR code", value: "qr" },
        ],
      },
    },
  },
  Crosstab: {
    label: "Crosstab",
    detail:
      "Pivot leaf: one row key, one column key, one measure, one aggregation — the matrix aggregates at render time (docs/FORMAT.md §Crosstab).",
    icon: "table",
    fields: {
      rowKeyPath: {
        type: "text",
        label: "Rows",
        section: "data",
        help: "Field whose values become the rows of the matrix.",
      },
      colKeyPath: {
        type: "text",
        label: "Columns",
        section: "data",
        help: "Field whose values become the columns of the matrix.",
      },
      measurePath: {
        type: "text",
        label: "Value to aggregate",
        section: "data",
        help: "The number summed (or counted) in each cell.",
      },
      agg: {
        type: "select",
        label: "Summarize by",
        section: "data",
        help: "How the measure is aggregated in each cell.",
        options: [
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
        ],
      },
    },
  },
  Chart: {
    label: "Chart",
    detail:
      "Chart leaf: one kind (bar/line/pie), one category path, the value series — the points aggregate at render time (docs/FORMAT.md §Chart).",
    icon: "graph",
    fields: {
      kind: {
        type: "select",
        label: "Chart type",
        section: "data",
        help: "How the values are drawn.",
        options: [
          { label: "Bar", value: "bar" },
          { label: "Line", value: "line" },
          { label: "Pie", value: "pie" },
        ],
      },
      categoryPath: {
        type: "text",
        label: "Categories",
        section: "data",
        help: "Field whose values label the points, for example product.category.",
      },
      seriesPath: {
        type: "text",
        label: "Values",
        section: "data",
        help: "The number plotted for each category, for example order.total.",
      },
      seriesAgg: {
        type: "select",
        label: "Summarize by",
        section: "data",
        help: "How the values are aggregated per category.",
        options: [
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
        ],
      },
    },
  },
};

// v2 metadata (rpts-v2 §5/§8): every block carries a display label, the
// agent-to-agent notes channel and the explicit positioned behavior. The host
// ignores behavior/role on flow documents (invariant 11).
const V2_METADATA_FIELDS: Record<string, BlockFieldDef> = {
  label: {
    type: "text",
    label: "Name in outline",
    section: "content",
    help: "A short name shown in the outline and tooltips. It does not change the printed text.",
  },
  notes: {
    type: "text",
    label: "Notes",
    section: "advanced",
    help: "A note for you and collaborators. It never prints.",
  },
  "behavior.overflow": {
    type: "select",
    label: "Long content",
    section: "appearance",
    layout: "positioned",
    help: "What happens when the text is taller or wider than the block.",
    options: [
      { label: "Wrap to the next line", value: "default" },
      { label: "Wrap", value: "wrap" },
      { label: "Cut off", value: "truncate" },
    ],
  },
  "behavior.anchor": {
    type: "select",
    label: "Position behavior",
    section: "pagination",
    layout: "positioned",
    help: "Float moves with the surrounding content; fixed stays at the same page position.",
    options: [
      { label: "Float with the page", value: "default" },
      { label: "Float", value: "float" },
      { label: "Fixed to the page", value: "fixed" },
    ],
  },
};
for (const block of Object.values(BLOCKS)) {
  block.fields = { ...block.fields, ...V2_METADATA_FIELDS };
}

// Positioned props (docs/FORMAT.md §Positioned layout, rpts-v2 §7): the frame
// is the rendering truth; grid.col/grid.span are the checked authoring intent.
export const FRAME_FIELDS: Record<string, BlockFieldDef> = {
  "frame.x": {
    type: "number",
    label: "Left",
    section: "advanced",
    layout: "positioned",
    step: 0.5,
    unit: "mm",
    help: "Distance from the left edge of the containing area.",
  },
  "frame.y": {
    type: "number",
    label: "Top",
    section: "advanced",
    layout: "positioned",
    step: 0.5,
    unit: "mm",
    help: "Distance from the top edge of the containing area.",
  },
  "frame.width": {
    type: "number",
    label: "Width",
    section: "advanced",
    layout: "positioned",
    min: 0,
    step: 0.5,
    unit: "mm",
    help: "How wide the block is.",
  },
  "frame.height": {
    type: "number",
    label: "Height",
    section: "advanced",
    layout: "positioned",
    min: 0,
    step: 0.5,
    unit: "mm",
    help: "How tall the block is.",
  },
};

export const GRID_FIELDS: Record<string, BlockFieldDef> = {
  "grid.col": {
    type: "number",
    label: "Grid column",
    section: "advanced",
    layout: "positioned",
    min: 0,
    step: 1,
    help: "Column where the block starts (0 is the first column).",
  },
  "grid.span": {
    type: "number",
    label: "Grid columns wide",
    section: "advanced",
    layout: "positioned",
    min: 1,
    step: 1,
    help: "How many grid columns the block spans.",
  },
};

// Root pseudo-block: the page model. Editable in Props (from Outline or by clicking
// the sheet margin) but never offered in the Toolbox — pages are output geometry,
// not authoring containers (REWRITE-PLAN F3).
export const ROOT_BLOCK_ID = "root";

export const PAGE_BLOCK: BlockDef = {
  label: "Page",
  detail: "Page geometry for the whole reportset: size, margins, running header/footer.",
  icon: "layout",
  fields: {
    size: {
      type: "select",
      label: "Page size",
      section: "pagination",
      help: "The paper size used for preview and print.",
      options: [
        { label: "A4", value: "A4" },
        { label: "A5", value: "A5" },
        { label: "Letter", value: "Letter" },
        { label: "Legal", value: "Legal" },
        { label: "Custom", value: "Custom" },
      ],
    },
    width: {
      type: "number",
      label: "Page width",
      section: "pagination",
      min: 10,
      max: 2000,
      step: 1,
      unit: "mm",
      help: "Custom page width.",
    },
    height: {
      type: "number",
      label: "Page height",
      section: "pagination",
      min: 10,
      max: 2000,
      step: 1,
      unit: "mm",
      help: "Custom page height.",
    },
    "margin.top": {
      type: "number",
      label: "Top margin",
      section: "pagination",
      min: 0,
      max: 500,
      step: 1,
      unit: "mm",
      help: "Space between the top page edge and the content.",
    },
    "margin.right": {
      type: "number",
      label: "Right margin",
      section: "pagination",
      min: 0,
      max: 500,
      step: 1,
      unit: "mm",
      help: "Space between the right page edge and the content.",
    },
    "margin.bottom": {
      type: "number",
      label: "Bottom margin",
      section: "pagination",
      min: 0,
      max: 500,
      step: 1,
      unit: "mm",
      help: "Space between the bottom page edge and the content.",
    },
    "margin.left": {
      type: "number",
      label: "Left margin",
      section: "pagination",
      min: 0,
      max: 500,
      step: 1,
      unit: "mm",
      help: "Space between the left page edge and the content.",
    },
    runningHeader: {
      type: "text",
      label: "Header on every page",
      section: "content",
      help: "Text printed at the top of every page. {{ page }} and {{ pages }} are available.",
    },
    runningFooter: {
      type: "text",
      label: "Footer on every page",
      section: "content",
      help: "Text printed at the bottom of every page. {{ page }} and {{ pages }} are available.",
    },
    showPageNumbers: {
      type: "boolean",
      label: "Show page numbers",
      section: "pagination",
      help: "Prints the current page number in the footer.",
    },
    columns: {
      type: "number",
      label: "Page columns",
      section: "pagination",
      layout: "positioned",
      min: 1,
      max: 8,
      step: 1,
      help: "Split the page into newspaper-style columns.",
    },
    "grid.columns": {
      type: "number",
      label: "Grid columns",
      section: "advanced",
      layout: "positioned",
      min: 1,
      max: 64,
      step: 1,
      help: "Number of columns in the authoring grid. Removing the grid also removes grid alignment from blocks.",
    },
  },
};
