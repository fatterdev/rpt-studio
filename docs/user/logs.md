# Log locations

rpt-studio writes no telemetry and makes no network calls. Everything below is
local to your machine.

## In the workbench

| Surface | What it contains |
|---|---|
| **Output → rpt-studio** | The structured host log: one line per operation, plus canvas and pagination failures |
| **Output → Extension Host** | Activation, command and host errors from every extension |
| **Problems** | Validation findings and model-binding errors for the open reportset |
| **Help → Toggle Developer Tools → Console** | Webview console messages (designer, preview, props, losses) |
| **rpt-studio: Diagnostics** | A redacted bundle with the exact log folder paths for your install |

The **rpt-studio** output channel is created at activation. It is the first
place to look when the canvas says pagination failed or the designer keeps the
last good pages.

### Structured lines

The host logger writes one line per event:

```text
2026-11-20T12:00:00.000Z info import.started importer="crystal" source="orders.rpt"
```

The event names are stable: `activation`, `import.started`, `import.finished`,
`import.failed`, `save`, `save.failed`, `export`, `export.failed`,
`runtime.render`, `runtime.render.failed`, `mcp.call`, `mcp.failed`,
`diagnostics.bundle`, `diagnostics.failed` and `crash.local`. The level is the
`rpt-studio.logLevel` setting (`off`, `error`, `warn`, `info`, `debug`; default
`info`). The MCP server uses `RPT_STUDIO_LOG_LEVEL` and writes to stderr.

## On disk

VS Code (stable):

| OS | Path |
|---|---|
| Windows | `%APPDATA%\Code\logs` |
| macOS | `~/Library/Application Support/Code/logs` |
| Linux | `~/.config/Code/logs` |

Cursor uses the same layout under `Cursor` instead of `Code`
(`%APPDATA%\Cursor\logs`, `~/Library/Application Support/Cursor/logs`,
`~/.config/Cursor/logs`).

The workbench groups logs by window and timestamp; the extension host log is in
the window folder (`exthost/…`). The diagnostics command prints the exact
per-extension log folder (`context.logUri`) and the extension storage folder
for the running install, and the notification offers **Open log folder**.

## Diagnostics bundle

**rpt-studio: Diagnostics** copies the Markdown summary and writes a folder
under the extension storage:

```text
<extension storage>/diagnostics/rpt-studio-diagnostics-<stamp>/
  README.txt
  diagnostics.md
  versions.json
  loss-summary.json
  binding-diagnostics.json
  host.log
  manifest.json
```

Every file is plain text and redacted. The folder contains versions, the active
reportset path (never its contents), the loss summary, the validation/binding
findings and the structured log. It does not contain the report, sample data,
image bytes or loss payloads. The notification offers **Open bundle folder**;
review the files before attaching them to an issue. Nothing is uploaded.

## Crash reporting (off by default)

`rpt-studio.crashReporting` is off by default. If you turn it on, an uncaught
error or an unhandled rejection writes one local file under
`<extension storage>/crashes/` with the error message and stack (known paths
replaced by `<path>`), the versions and the last log lines. It contains no
report, sample data or secrets, and nothing is sent automatically. Attaching
the file to an issue is your explicit action.

## What is never logged

- Report contents, sample data, image bytes or loss `payload` fields.
- Credentials: `Password=`, `Pwd=`, `User ID=`, connection-string values,
  bearer tokens, `scheme://user:password@host` and PEM private keys are
  redacted by the shared helper before a line is written.

## Reporting a problem

1. Run **rpt-studio: Diagnostics**.
2. Paste the block into the bug report, or attach the bundle folder after
   reviewing it.
3. Add the command you ran, the source format (if importing) and the reportset
   form (file, folder or packed).
4. Do not attach proprietary reports or customer data. A neutral reproduction
   with generic field names is enough.

See [Troubleshooting](troubleshooting.md) and the repository issue template.
