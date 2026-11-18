# VS Code extension (rpt-studio)

Extension host + shell-native editing surfaces (D012) + custom paginated WYSIWYG designer (D013) + Paged.js print preview with PDF export.

![rpt-studio designer](https://raw.githubusercontent.com/fatterdev/rpt-studio/main/assets/screenshots/designer.png)

![rpt-studio print preview](https://raw.githubusercontent.com/fatterdev/rpt-studio/main/assets/screenshots/preview.png)

| Props | Losses |
|---|---|
| ![rpt-studio Props](https://raw.githubusercontent.com/fatterdev/rpt-studio/main/assets/screenshots/props.png) | ![rpt-studio Losses](https://raw.githubusercontent.com/fatterdev/rpt-studio/main/assets/screenshots/losses.png) |

## Workbench surface

All editing chrome lives in one place — the rpt-studio activity bar (D012, amended 2026-11-09: editing surfaces never split across bars):

- **Activity bar** — dedicated icon opens the rpt-studio sidebar.
- **Reportsets** — every `**/report.rpts` in the workspace (legacy `report.rptstudio.json` readable). Click opens the reportset in the designer and marks it **working** (badge + description); context menu: set working, preview, export, reveal. Title bar: new reportset, open designer, preview, refresh.
- **Toolbox** — block catalog shared with the designer (`src/blocks.ts`). Click inserts the block into the selected Section/Repeat/Conditional zone, or at the end of the root zone. Drag placement stays on the canvas (tree→webview drag is a platform limitation).
- **Outline** — the document structure of the working reportset (Page, sections and blocks in document order); click selects the block in the canvas.
- **Data & bindings** — the data side, not the structure: field bindings with usage sites, repeat collections, conditions, declarative data sources, and declared-but-unused fields. Click a field to insert a bound Field block (WP25 placement); right-click to bind it to the selected Field block. Click a usage to select that block in the canvas. Live-updates from the canvas; falls back to the saved IR.
- **Props** — edits the selected block's properties; the form is generated from the same field definitions the canvas uses. Updates whenever the canvas selection changes.
- **Losses** — the D014 loss ledger of the open reportset: filters, jump to the node, and resolve patches.
- **Actions** — import/export/deploy commands grouped by workflow stage.
- **Editor area** — the custom paginated canvas (D013) renders the report on real page sheets (IR → HTML → Paged.js); the canvas is the single mutator of the design state. `.rpts`/`.rptz` resources open in the rpt-studio **custom editor** (`rptStudio.designerEditor`): VS Code owns the dirty dot, save prompt, hot exit and undo/redo, and multiple views of one document stay in sync. **Ctrl+S** in the canvas saves (also `rpt-studio: Save Report` in the palette/Actions), **Ctrl+Z / Ctrl+Shift+Z** undo/redo the canvas. **Ctrl+Alt+D** (or the editor-title eye button / status-bar chip) switches **Design ⇄ Data** view — the data view evaluates the sample data through the runtime engine. The canvas viewport **is the report page** (`pageSetup` drives its width) with a canvas-native precision layer: unit-aware rulers with a page-size chip, page-margin guides, Snap-to-Grid overlay, cursor position readout, and smart guides with margin distances for the selected block. Preview stays an editor tab and follows the designer live.

### Canvas interactions (pointer · keyboard · menu)

- **Move a block (positioned documents)** — drag it: the move previews live (no re-chunk), snaps to the Snap-to-Grid step when grid is on, and to page/content-margin and sibling alignments (with guide lines) when smart guides are on; the drop commits as **one** `frame.x`/`frame.y` edit (one undo step). `Esc` cancels mid-drag; the view auto-scrolls near the edges. Moving a block horizontally clears its `gridRef` (rpts-v2 §7 precedence: frame is truth). Flow documents reorder by dragging (below) or with `Alt+↑/↓`.
- **Drag a block into a gap (flow documents)** — drag any block: a 2 px drop line marks the gap under the pointer. The top/bottom half of a block inserts before/after it; the middle band of a **section/repeat/conditional** inserts inside it at the end (the line sits on the last child's bottom edge). Nothing reflows during the drag — the drop commits **one** `move` edit (one undo step) and the host re-chunks. `Esc`, dropping back into the block's own slot, or releasing with no valid gap posts nothing; the insertion `+` stays hidden while dragging.
- **Resize a block (positioned documents)** — a selected block shows **8 resize handles** on its corners and edge midpoints. Drag a handle to resize live (no re-chunk), with the same grid/guide snapping on the moving edge; the frame stays inside its parent content box (2 mm minimum). The release commits **one** `setProps` edit with all four frame values (one undo step), `Esc` cancels without an edit, and the handles re-appear after the re-chunk. Flow blocks have no handles; inline text editing hides them.
- **Block context menu** — right-click any block: **Bring forward / Send backward** (z-order and stacking on positioned documents) or **Move up / Move down** (flow order), **Duplicate**, **Delete**; flow documents additionally get **Break before** and **Keep with next** toggles. The menu routes through the same host ops as every other edit.
- **Insert exactly where you look** — hover a block and a thin insertion line with a **+** button appears on the gap edge; click it and a QuickPick offers **Blocks** (the Toolbox catalog) and **Fields** (the reportset's declared fields, inserted already bound). Flow documents insert before/after the hovered block (top/bottom edge band); positioned documents insert right below the hovered block at its own x, never stacked at `{0,0}`. The edge band owns the affordance — the middle of a block stays drag space, even for short blocks at low zoom. One gesture = one op = one undo step, and the new block is selected and scrolled into view.
- **Edit text on the page** — double-click a **Text** block and type directly on the sheet (the block becomes an editor, its badge hidden). `Enter` adds a line, `Esc` cancels and restores the block, and clicking away (or `Tab`) commits the whole gesture as **one** `setProps` edit — one undo step, no re-chunk per keystroke. While the editor owns the keyboard the canvas shortcuts are suspended, `Ctrl+S` included: commit with `Tab`/click, then save. Text with rich runs stays in the **Props** panel; inline editing never rewrites runs.
- **Zoom and pan** — the zoom chip at the bottom-left shows the current scale: **−** / **+** step 10% (25–300%), **Fit** fits the page width to the viewport (also `Ctrl+0`), `Ctrl+=` / `Ctrl+-` step, and `Ctrl+wheel` zooms around the pointer. A page wider than the canvas opens **fitted**; a manual zoom is never overridden (a resize re-fits only while the canvas is in fit mode). **Middle-button drag** or **Space + left drag** pans (`Esc` ends a pan). Zoom is presentation only — frames stay in millimetres, and a gesture of the same on-screen length commits the same `frame` values at any scale (every measured pixel is divided by the zoom before the mm math).

### Canvas precision (units · rulers · snapping)

Configuration lives on native surfaces — no in-canvas chrome:

- **Status bar** — `$(symbol-ruler) mm` opens the **precision menu** (unit cycle, grid on/off, grid step, rulers, smart guides); the item next to it shows/toggles **Snap to Grid** state. Both refresh live with the settings.
- **Editor title buttons** — while the designer tab is active (`activeWebviewPanelId == rptStudio.designer`): Save `$(save)`, Toggle Grid `$(layout-panel)`, Cycle Unit `$(symbol-ruler)`.
- **Keybindings** (designer focused) — `Ctrl+Alt+G` toggle grid, `Ctrl+Alt+M` cycle unit; mirrored inside the canvas so they work while the webview owns the keyboard.
- **Units** — `rpt-studio.editorUnit`: mm (default) / cm / in / pt / px; all rulers, guides, and measurements follow the unit (96dpi basis).
- **Rulers** — rulers around every page sheet with minor/major ticks + cursor markers and the page-format size chip, e.g. `210.0 × 297.0 mm` (`rpt-studio.showRulers`; also gates the margin guides and the cursor readout).
- **Snap to Grid** — grid overlay at `rpt-studio.gridSize` steps in the active unit (`rpt-studio.showGrid`) over the page box of every sheet; drags snap to the same step. In `px` the grid quantizes to whole pixels (**Snap to Pixel**).
- **Snap to Objects** — blocks align edge-to-edge in the flow model; on positioned documents frames are the geometry. Smart guides (`rpt-studio.showSmartGuides`) draw the selected block's edges, the content-box center line and live distances to the page margins in the active unit — and snap drags to page/content edges and centers plus every sibling block's edges and center (6 px tolerance, guide line while snapped).
- **Precise editing (keyboard)** — with a block selected: `Enter` focuses the Props view and its first field, `Alt+↑/↓` moves it one sibling slot at a time, `Shift+Alt+↑/↓` jumps to first/last slot, `Ctrl/Cmd+D` duplicates, `Delete/Backspace` removes, `Esc` deselects (or cancels a drag/menu/pan). `Ctrl+=` / `Ctrl+-` / `Ctrl+0` control the canvas zoom.

The canvas is the single mutator of design state; the host relays `insertBlock` / `selectBlock` / `applyProps` in and `selectionChanged` out.

### Accessibility and localization (D017 / WP31)

- The canvas is a labelled `application` region: selection is announced through a polite live region (kind, label, page), clicking a page moves keyboard focus to the canvas, and `Shift+F10` / the ContextMenu key opens the block menu with arrow / Home / End navigation and focus return.
- Every webview follows the workbench font size (rem-based chrome), honours reduced motion and forced colors, and ships a visible focus ring. The axe gate runs the real bundles (WCAG A/AA) and requires zero critical violations.
- The workbench manifest, notifications/QuickPicks, sidebar trees, block labels, field labels/help/options, loss catalog, guided fix forms and all webview chrome ship in **English and Italian** (`package.nls.it.json` + the per-area catalogs). Lower-layer technical diagnostics remain English by design.

## Commands

- `rpt-studio.openDesigner` — opens the working reportset in the custom editor; if none exists, asks for a name and creates one. **Ctrl+S** in the canvas (or `rpt-studio: Save Report`) writes the IR back to disk.
- `rpt-studio.toggleDataView` — **Design ⇄ Data** view (`Ctrl+Alt+D`, editor-title button, status-bar chip). Data view evaluates the reportset's sample data.
- `rpt-studio.editSampleData` — open/create the container's `sample-data.json` (the file form promotes after confirmation; sealed reports point at the unpack command). The data view follows the file when it changes on disk.
- `rpt-studio.insertField` / `rpt-studio.bindField` — the Data & bindings field picker: insert a bound Field block at the current placement, or bind the selected Field block; both open a declared-field QuickPick when invoked without an argument.
- `rpt-studio.saveReport` — save the active custom-editor document (the canvas Ctrl+S path). Autosave follows VS Code's `files.autoSave`; every save validates through the v2 core and the container writes assets/sample data before the manifest.
- `rpt-studio.revertReport` — reload the active document from disk (editor title, palette, Actions); the workbench file-change prompt uses the same `revertCustomDocument` path.
- `rpt-studio.previewPaged` — the **print surface**: paginated HTML (Paged.js) of the working reportset / latest editor state, rendered with the sample data and updated live with the designer. The toolbar navigates pages, **Print** opens the browser print dialog, and **Save PDF** writes the byte-direct PDF through the same runtime engine (`renderToPdf`).
- `rpt-studio.exportAs` — pick a target (Handlebars, Razor, Liquid, Vue) → files under `export/<id>/`; the result offers **Open file** and **Open folder**.
- `rpt-studio.newReportset` — create a folder + blank `<id>.rpts`, set it working, open the designer.

On first use, VS Code offers the **Get started with rpt-studio** walkthrough (create → add content → precision → preview → export); empty Reportsets views link to the same actions.

## MCP server

The extension contributes the `rpt-studio.mcp` server definition provider and
registers it on activation (`vscode.lm.registerMcpServerDefinitionProvider`,
guarded for older hosts). The server is the bundled stdio process
`dist/mcp-server.cjs`; it exposes six tools (`create_report`,
`modify_report_layout`, `declare_data_source`, `validate_report`,
`render_preview`, `package_report`) and the `reports://` resources, and it
treats file, container and sealed reportsets as one id. `rpt-studio: MCP
Server Info` shows the server path, the launch command and the workspace root
for manual clients:

```bash
node <extension>/dist/mcp-server.cjs --workspace <workspace-folder>
```

See [docs/MCP.md](../docs/MCP.md) for the protocol, the tool/argument shapes,
the semantic view and the honest boundaries.

## Development

The compiled wasm packages and the webview/runtime bundles are generated build
artifacts — they are not tracked in git. A fresh clone builds them in this
order:

```bash
cd extension
npm install
npm run build:wasm        # node-target wasm the extension host loads
npm run build:wasm:web    # web runtime + @rpt-studio/runtime bundle
npm run compile
```

- `npm run compile` — bundles host (`esbuild.mjs`) + webview apps (`webview/build.mjs`), then typechecks both.
- `npm run test` — full suite: IR round-trip + reportset forms, outline tree, canvas ops/loss ledger/panels, canvas chunker + happy-dom E2E + Chromium browser E2E (incl. the precision layer over flow and positioned sheets), importers, exporters, batch, runtime, MCP.
- F5 (`.vscode/launch.json` at repo root, "Run rpt-studio extension") — extension development host. On Windows, F5 can abort the dev host's extension host right after launch (exit code 134, before any extension code runs — upstream js-debug attach bug, [microsoft/vscode#336233](https://github.com/microsoft/vscode/issues/336233), intermittent on 1.145). When it does: retry, use **Ctrl+F5** (Run Without Debugging), or launch from the CLI with `--inspect-extensions=9333` and the attach configuration in `launch.json`.

The IR mapping (project IR ⇄ canvas ops, `pageSetup` → `@page` CSS) lives in `src/ir.ts` — pure, shared with the webview bundle. The block catalog shared by designer config, Toolbox, and Props lives in `src/blocks.ts`; the English/Italian content layer lives in `src/blockCopy.ts`. Sidebar providers live in `src/sidebar/`, the Props webviewView in `src/propsPanel.ts` (+ `webview/src/props/`). See [docs/IMPLEMENTATION.md](../docs/IMPLEMENTATION.md), [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md), [docs/DECISIONS.md](../docs/DECISIONS.md) (D012) and [docs/ir-schema.json](../docs/ir-schema.json).