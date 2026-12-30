# Observability and reproducible releases

Status: **PR12 complete**. This is the policy of record for the structured host
log, the diagnostics bundle, opt-in crash reporting and the reproducible release
manifest. The user-facing pages are [Log locations](user/logs.md) and
[Troubleshooting](user/troubleshooting.md); release engineering is
[RELEASING.md](RELEASING.md).

## 1. Structured host log

`extension/src/hostLog.ts` is the one logger for the extension host and the MCP
stdio server. It is pure (`vscode`-free) so the gate can pin it without an
editor host.

### Levels

| Level | Rank | Meaning |
|---|---:|---|
| `off` | 0 | No structured line is emitted. |
| `error` | 1 | A failure that needs attention (a crash file, a failed bundle). |
| `warn` | 2 | A refused or failed operation (import/export/save/render). |
| `info` | 3 | The default: one line per user-visible operation. |
| `debug` | 4 | Verbose detail for a development build. |

The host level is the `rpt-studio.logLevel` setting (default `info`). The MCP
server reads `RPT_STUDIO_LOG_LEVEL` (default `info`) and writes to stderr;
stdout stays protocol-only.

### Format and event names

One line per event:

```text
2026-11-20T12:00:00.000Z info import.started importer="crystal" source="orders.rpt"
```

`<ISO-8601> <level> <event> key=value ...`; field keys are sorted, string values
are JSON-quoted, and the whole line is bounded. The event names are a closed
union in `hostLog.ts`:

| Event | Level | Fields | When |
|---|---|---|---|
| `activation` | info | `extension`, `vscode`, `locale`; MCP: `server`, `version`, `workspace` | Extension host or MCP server starts |
| `import.started` | info | `importer`, `source`, `batch` | An import begins (single or batch) |
| `import.finished` | info | `importer`, `source`, `reportset`, `losses`, `ms`, `cancelled`, `batch` | The import wrote its project (or was cancelled) |
| `import.failed` | warn | `importer`, `source`, `error`, `reason`, `ms`, `batch` | The import or its write failed, or a form conflict |
| `ai.round` | info | `round`, `cost`, `openLosses`, `layoutScore` | An AI-assisted import repair round was accepted |
| `ai.import.finished` | info | `source`, `reportset`, `rounds`, `resolved`, `openLosses` | The AI-assisted import wrote its reportset and audit report |
| `ai.import.failed` | warn | `source`, `error` | The AI-assisted import failed before writing |
| `save` | info | `reportset`, `form`, `trigger`, `file`, `ms` | A designer save / Save As / pre-conversion or Build All pre-save |
| `save.failed` | warn | `reportset`, `form`, `trigger`, `file`, `error` | A save was refused or threw |
| `export` | info | `exporter`, `files`, `reportset`, `ms`, `batch` | An exporter (or the runtime bundle) wrote its files |
| `export.failed` | warn | `exporter`, `reportset`, `error`, `ms`, `batch` | An export failed |
| `runtime.render` | info | `format`, `reportset`, `warnings`, `bytes`, `ms` | The host rendered a PDF through the runtime |
| `runtime.render.failed` | warn | `format`, `reportset`, `errors`, `error`, `ms` | The runtime refused the render (coverage-or-error) |
| `mcp.call` | info | `tool`, `ok`, `ms` | An MCP tool call returned (including a structured tool error) |
| `mcp.failed` | warn | `tool`, `error`, `ms` | An MCP tool call threw |
| `diagnostics.bundle` | info | `folder`, `files` | The diagnostics folder was written |
| `diagnostics.failed` | warn | `error` | The diagnostics folder could not be written |
| `crash.local` | error | `file`, `kind`; or `kind`, `written=false`, `error` | A local crash file was written (or the write failed) |

No event carries report bytes, sample data, image payloads, loss `payload`
fields, full paths beyond the active reportset, or credentials. Every string
value passes through the shared `redactForLog` helper (PR8); the logger does not
own a second redaction implementation.

### Preview render log (D020 / WP39)

The print preview records each render as structured entries: the host measures
`load`, `validate`, `resolve` and `pdf`; the webview measures `render` and
`paginate` and adds the runtime diagnostics (`code`, `nodeId`, `message`). The
**Logs** button opens the tab: every warning/error carries **Go to block**
(selects the node in the canvas), **Copy diagnostics** copies the redacted
lines, and **Open output channel** reveals the host log. Timings are measured,
never estimated; no telemetry and nothing is persisted to disk.

### Hot-path cost

`logEvent(level, event, fields?)` reads the active logger, compares the level
and returns before it calls a field factory. A disabled level does no string
building, no redaction and no allocation beyond the call; callers pass
`() => ({ ... })` for expensive field sets. An enabled line does one bounded
format and one ring-buffer push. The ring holds the last 400 lines (2000 chars
each) and is what the diagnostics bundle writes as `host.log`.

### Locations

- **Output → rpt-studio**: the live view (the logger's sink).
- **MCP stderr**: the structured lines of the stdio server.
- The per-extension log folder (`context.logUri`) and the extension storage
  folder are printed by the diagnostics command; the user page lists the OS
  paths: [Log locations](user/logs.md).

## 2. Diagnostics bundle

**rpt-studio: Diagnostics** extends the PR10 command; it still copies the
Markdown block and opens it, and now also writes a reviewable folder:

```text
<extension storage>/diagnostics/rpt-studio-diagnostics-<stamp>/
  README.txt                 what the folder is and what it excludes
  diagnostics.md             the PR10 Markdown summary
  versions.json              extension, VS Code, OS, toolchain
  loss-summary.json          total/open/OutOfScope + counts by catalog id
  binding-diagnostics.json   validation/binding findings (Problems view)
  host.log                   the structured log ring buffer
  manifest.json              file list, byte sizes, sha256, exclusions
```

The folder is plain UTF-8, one file per section, so the user can read every
file before sharing. `manifest.json` states `redacted: true`,
`containsReport: false`, `containsData: false` and lists the exclusions (report
contents, sample data, image bytes, loss payloads). The Markdown block, the JSON
documents and the log all pass through the shared redaction helper; credentials
and connection-string values are replaced with `[REDACTED]`.

The command never uploads the folder and makes no network call. The
notification offers **Open bundle folder**; sharing is the user's explicit
action. Tests: `extension/scripts/test-diagnostics.mjs` (contents, hashes,
redaction, no report/data, determinism) and `test-redaction.mjs`.

## 3. Opt-in crash reporting

Crash reporting is **off by default** (`rpt-studio.crashReporting: false`). Only
an explicit `true` installs the process handlers; when the setting is off, no
handler is installed and no file is written. The setting can be changed at
runtime (the handlers are installed/removed on the configuration event).

When enabled, an uncaught exception or an unhandled rejection writes one local
Markdown file synchronously:

```text
<extension storage>/crashes/rpt-studio-crash-<stamp>.md
```

It contains exactly:

- the error message and stack, with the user's home, the workspace root and the
  extension install folder replaced by `<path>`;
- the extension, VS Code and OS versions;
- the last 200 structured log lines (already redacted);
- a header stating that nothing was sent and that sharing is an explicit user
  action.

It does **not** contain the report, sample data, image bytes, loss payloads or
credentials. There is no telemetry, no automatic upload and no network code in
the crash module or the runtime. To share a crash, the user reviews the file and
attaches it to an issue (or to the diagnostics bundle) themselves; the
notification offers **Open crash file** and **Run Diagnostics** only.

Tests: `extension/scripts/test-crashReport.mjs` (default-off matrix, the local
file contents, redaction, path scrub, the setting default and the host wiring)
and the `test-noNetwork.mjs` scan.

## 4. Release manifest and reproducibility

`extension/scripts/releaseManifest.mjs` writes `release-manifest.json`
(`schemaVersion: 2`) with:

| Field | Contents |
|---|---|
| `commit`, `describe`, `tag`, `dirty`, `version` | The exact source state |
| `platform` | `process.platform-process.arch` of the build |
| `toolchain` | `rustc`, `rustcHost`, `cargo`, `node`, `npm`, `wasmPack`, `wasmBindgen`, `wasmOpt` |
| `inputs` | sha256 of `Cargo.lock`, `rust-toolchain.toml` and both npm lockfiles |
| `buildCommand` | The exact chain |
| `artifacts` | Per artifact: `path`, `bytes`, `sha256`, `contentHash`; the VSIX also has `entries` and `repackedSha256` |
| `contentHash` | Aggregate over the sorted `path\0contentHash\n` rows |

There is **no timestamp** in the manifest. For a regular artifact
`contentHash == sha256`; for the VSIX it is a sha256 over the sorted
`entry name + entry sha256` list, so ZIP mtimes, entry order and compression
level do not affect it. `repackedSha256` is the hash of a deterministic
store-only repack (fixed 1980-01-01 timestamp, sorted entries, no compression);
the repack itself is byte-identical across clean builds.

### The proof

Two clean builds of the same commit, run sequentially:

```sh
# from the repository root; remove every generated output between runs
cd extension
npm run bootstrap
npm run build:wasm
npm run build:wasm:web
npm run compile
npm test
npm run package
npm run test:budget
node scripts/releaseManifest.mjs --out ../release/a.json
# clean the generated output and repeat; write ../release/b.json
node scripts/verifyReproducibleBuild.mjs --a ../release/a.json --b ../release/b.json
```

The comparison requires:

- the same `commit`, `toolchain`, `inputs`, `buildCommand`, `platform`, `dirty`
  state and aggregate `contentHash`;
- the same raw `sha256` for every non-VSIX artifact;
- the same VSIX `contentHash` and `repackedSha256` (the raw VSIX `sha256` may
  differ because the container carries mtimes; that difference is reported,
  not hidden).

The proof may run on the uncommitted work package (the source state is the same
for both builds, so the manifests carry the same `dirty` value). The release
gate `--check` requires `dirty: false`; a release is built from the tag. The
local pre-commit proof may add `--allow-dirty` to validate the artifact hashes
and aggregate on the uncommitted tree; the release workflow never passes it.

`node scripts/verifyReproducibleBuild.mjs --check release/release-manifest.json`
validates one manifest against the files on disk and its own aggregate; the
release workflow runs it after generating the manifest. `--vsix <file>` prints
the raw/content/repacked hashes; `--repack <in> --out <out>` writes the
deterministic store-only VSIX.

The release workflow attaches `release/release-manifest.json` and the CycloneDX
SBOM (`release/sbom/**`) to the draft release beside the VSIX, the wasm bundles
and the license inventory. It never publishes.

## 5. Operability

- Rollback and hotfix: [RELEASING.md §7](RELEASING.md#7-rollback-and-hotfix).
- Support matrix (VS Code/Cursor, Node, browsers, OS, Rust, wasm-pack):
  [RELEASING.md §2](RELEASING.md#2-support-matrix).
- Release checklist: [RELEASING.md §5](RELEASING.md#5-release-checklist).
- Security and privacy evidence: [SECURITY.md](SECURITY.md).
- CI gates: [CI.md](CI.md).
