# Your first report

A reportset is one project: a page setup, a document tree of sections and
blocks, optional declared fields, repeats, conditions, totals and a loss ledger.
The designer canvas is the only place that mutates it.

## 1. Create the reportset

Run **rpt-studio: New Reportset** (Reportsets title bar, command palette, or the
walkthrough). Pick how to start:

| Start | What it does |
|---|---|
| **Blank report** | A blank A4 page (20 mm margins, 12-column grid). |
| **From sample JSON** | Infers the data model from a JSON file and generates a title, fields, repeats and tables. The sample becomes `sample-data.json`. |
| **From data model** | Same, from a JSON Schema, XSD/XML, CSV/TSV or dataset descriptor — or from the model of the open reportset. |
| **From starter template** | Invoice, statement or list, ready to bind. |

Then pick a name. The command writes `<name>/<name>.rpts` (a container with
`sample-data.json` when the starter has data), marks it as the current reportset
and opens the designer. The page defaults come from the nearest
[project configuration](../PROJECT-CONFIG.md) when one exists; the reportset
wins afterwards.

The generated layout is model-driven (D019): root objects become fields, arrays
become a heading + a repeat with a one-row table, and a static header table sits
outside the repeat. Nested arrays are listed as notes for the Data view; the
wizard never invents a value or a second inference.

## 2. Add content

Open the **Toolbox** and click a block (or use the hover **+** on the page):

| Block | Use it for |
|---|---|
| Text | Labels, titles, paragraphs; double-click to type on the page |
| Field | A value from the data model or a declared field |
| Table / Crosstab | Tabular data, including repeated rows |
| Image / Barcode / Chart / Gauge / Sparkline / Map | Visual kinds |
| Section | A grouping container for other blocks |
| Repeat | One rendered copy per item in a collection |
| Conditional | Content shown when a condition is true |

The insertion point follows the selection: a block inserted while a Section,
Repeat or Conditional is selected goes inside it; otherwise it goes at the end
of the page.

### Images

Insert an **Image** block and the picker opens immediately (or click
**Choose image…** on the empty box, or the same action in **Props**). The file is
copied into the reportset as `assets/<name>-<hash8>.<ext>`, so the report stays
self-contained and the same picture is never stored twice. **Replace**,
**Reveal** and **Delete** live next to the picker in Props. PNG, JPEG, GIF,
WebP, BMP and SVG are accepted; GIF, WebP and SVG render in HTML but not in
PDF, and the picker warns before you choose one. A file removed outside the
extension appears in **Problems** as `asset.missing` with a **Choose image…**
fix; the canvas keeps the block addressable.

## 3. Bind data

There are two paths, both first-class:

- **Data model** — import a JSON Schema, JSON sample, XSD, XML, CSV/TSV or
  dataset descriptor with **rpt-studio: Import Data Model**. The **Data model**
  view shows sources and fields; click a leaf to insert a bound Field block, or
  right-click to bind the selected Field block. See [Data model](data-model.md).
- **Declared fields** — the **Bindings** view lists the fields the report
  already declares. Click a field to insert a bound Field block; right-click to
  bind the selected Field, Checkbox or Barcode block.
- **Legacy report** — after importing a report whose bindings point at legacy
  tables, **rpt-studio: Map Report to Data Model…** rebinds it onto a target
  model (see [Data model](data-model.md)).

A Field block without a path renders as a placeholder in the preview and shows
a validation warning. Bind it before exporting.

## 4. Repeats and conditions

- **Repeat** — select a block (or a Section) and use **Wrap in Repeat** in the
  Outline context menu, or insert a Repeat block. Set its collection path
  (for example `orders.lines`) and the item alias. The repeat renders its
  children once per item.
- **Conditional** — wrap content in a Conditional and set its expression. The
  expression language is Rhai; the designer, exporters and runtime evaluate the
  same lowered script.
- **Groups** — a repeat can declare group keys with a period (day, week, month,
  quarter, year). Group headers and footers render around each bucket.

## 5. Edit precisely

- Select a block on the canvas; **Props** shows every field the block declares.
- **Ctrl+Z / Ctrl+Shift+Z** undo/redo. Every gesture is one undo step: a move,
  a resize, a text edit, a property edit.
- **Ctrl+S** saves (the custom editor owns the dirty dot and the save prompt).
- **Ctrl+Alt+D** switches Design ⇄ Data view. The data view evaluates the same
  report against `sample-data.json`.
- Rulers, grid and smart guides are in the precision menu (status bar or
  **rpt-studio: Canvas Precision Options**). **Ctrl+Alt+M** cycles the unit;
  **Ctrl+Alt+G** toggles Snap to Grid.

Keyboard path: `Tab` reaches the canvas and its controls, `Shift+F10` opens the
block menu, arrow keys move through the menu, `Enter` jumps to Props, `Esc`
cancels a drag/menu/pan. See the accessibility plan (internal) for the full
contract.

## 6. Preview

Run **rpt-studio: Preview (Paged.js)** (editor title eye button, command
palette, or **Preview** in the Reportsets title bar). The preview tab chunks the
report with Paged.js and shows real page sheets, updated live while you edit.
The toolbar navigates pages, **Print** opens the browser print dialog and
**Save PDF** writes a deterministic PDF. See [Print and PDF](print-pdf.md).

## 7. Export

Run **rpt-studio: Export As…** and pick Handlebars, Razor, Liquid or Vue. The
command writes the template project under `export/<exporter-id>/` and offers
**Open file** / **Open folder**. **Bundle Runtime** writes a deployable client
runtime under `export/runtime/`. See [Export](export.md).

## 8. Save the sample data

The data view and the preview read `sample-data.json` beside the report. Use
**rpt-studio: Edit Sample Data** to create or edit it. If the report has a data
model, **Generate Sample Data from Model** produces a deterministic sample. In a
project, the shared sample lives at `[data] sample_data` (default
`sample-data.json`) and the precedence is report override > project sample >
model-generated sample (see [Project configuration](../PROJECT-CONFIG.md)). The
file is preview data, not template content; it is never embedded in the `.rpts`
manifest.

## 9. Sidebar layouts

**rpt-studio: Choose Sidebar Layout** switches the rpt-studio sidebar between
four presets:

- **Author** (default) — Toolbox, Outline, Bindings (with a working reportset),
  Data model (when the report has a model), Props (with a selection) and Losses
  (when the report has losses).
- **Import-Migrate** — Losses, Problems, Batch runs and Actions for reviewing
  legacy conversions.
- **Data** — Data model, Bindings (with a working reportset) and Losses (when
  present).
- **All** — every view; VS Code's own view customization still applies.

`rpt-studio.toml` diagnostics also appear in VS Code's native **Problems**
panel. The rpt-studio **Problems** view is available in Import-Migrate/All;
when it is hidden (Author/Data), **Validate Bindings** opens the native Problems
panel.

## What next

- Import a legacy report: [Import](import.md).
- Understand the loss ledger: [Loss catalog](../LOSS-MAP.md).
- Ship the runtime: [Export](export.md) and [Runtime](../RUNTIME.md).
- Something failed: [Troubleshooting](troubleshooting.md).
