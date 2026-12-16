# Install

rpt-studio is a VS Code extension. It runs on the desktop (Windows, macOS,
Linux) inside VS Code or Cursor **1.140 or newer**.

## Requirements

- VS Code or Cursor 1.140+ (desktop; the web editor is not supported).
- No server, database or network connection. The designer, the preview and the
  client runtime run locally; the extension makes no network calls and sends no
  telemetry.
- A folder open in the workbench (the extension writes reportsets and exports
  under the workspace root).

## Install the VSIX

1. Download `rpt-studio-<version>.vsix` from the release page.
2. Install it from a terminal:

   ```sh
   code --install-extension rpt-studio-<version>.vsix
   ```

   or use **Extensions → … → Install from VSIX…** in the workbench.
3. Reload the window. The rpt-studio icon appears in the activity bar.

Cursor uses the same command (`cursor --install-extension …`) and the same
workbench extension view.

## Upgrade

Install the newer `.vsix` over the installed version:

```sh
code --install-extension rpt-studio-<newer>.vsix --force
```

The reportset format is versioned (`schemaVersion`), not the extension version.
A report saved by a newer extension is readable by an older extension only when
its `schemaVersion` is supported; readers refuse an unknown version loudly
instead of guessing. See [Migration notes](../MIGRATION.md).

## Uninstall

```sh
code --uninstall-extension fatterdev.rpt-studio
```

Uninstalling the extension does not delete your reportsets, sample data,
exports or `loss-ledger.md` files.

## First launch

1. Open a folder (**File → Open Folder…**). The Reportsets view explains the
   next step when the workspace is empty.
2. Click the rpt-studio icon in the activity bar, then **New reportset** in the
   Reportsets title bar (or run **rpt-studio: New Reportset** from the command
   palette).
3. The command creates a blank A4 page, marks it as the current reportset and
   opens the designer.

The **Get started with rpt-studio** walkthrough (Welcome → Walkthroughs) mirrors
the same path: create → import (optional) → add content → precision → preview →
export.

## Privacy

- No telemetry, no crash reporting, no account.
- No network calls from the extension or the runtime. The generated
  `export/runtime/` bundle ships Paged.js locally (`paged.polyfill.js`), so its
  sample runs offline; the WASM engine itself is pure and offline.
- The diagnostics command is local: it reads versions, paths and counts, redacts
  credentials and copies the result to the clipboard. It never reads report
  contents or sample data into the bundle.
- Logs are local. See [Log locations](logs.md).

## Clean-profile smoke test

To verify an install without touching your normal profile:

```sh
code --user-data-dir <tmp>/ud --extensions-dir <tmp>/ext \
  --install-extension rpt-studio-<version>.vsix
code --user-data-dir <tmp>/ud --extensions-dir <tmp>/ext --new-window <workspace>
```

The packaging checklist records the exact commands and the observed result in
[docs/PACKAGING.md §6](../PACKAGING.md#6-release-checklist).
