# Project configuration (`rpt-studio.toml`, D020)

A reportset can sit in a project with its own defaults: page size and margins,
the preferred exporter, the bundle/build folders, the UI locale and the sample
data/model companions. The file is **`rpt-studio.toml`**, a commented TOML
document at the project (or any parent) folder.

Create one with **rpt-studio: Create Project Config** (palette) or the CodeLens
on an existing config. The command writes the commented starter at the
workspace root and opens it. TOML is edited as plain text; no language server
is required.

## Precedence

```text
reportset (its own manifest)  >  rpt-studio.toml  >  workspace settings  >  built-in
```

- The **nearest** `rpt-studio.toml` above the reportset wins. There is **no
  merge**: one file is the project config, not a layered cascade.
- The walk stops at the **workspace root** and never goes above it.
- A reportset always wins over the project config (a reportset saved with
  Letter stays Letter even if the project says A4).

## Format (version 1)

```toml
version = 1

[defaults]
page_size = "A4"          # A0-A6, Letter, Legal, Tabloid, Ledger
orientation = "portrait"  # portrait | landscape
margin = { top = "10", right = "10", bottom = "10", left = "10" }  # mm
unit = "mm"               # mm | cm | in | pt | px
grid = 5                  # columns, 1-24

[export]
default_exporter = "razor" # handlebars | razor | liquid | vue
out_dir = "export"
razor_namespace = "My.Reports"

[bundle]
out_dir = "export/runtime"
pagedjs = "local"          # local | cdn
sample = true

[build]
root = "."
skip = ["node_modules", "target", "dist"]

[ui]
locale = "en"              # en | it

[data]
sample_data = "sample-data.json"
model_dir = "models"
```

Every section and key is optional. Unknown keys are **warnings**, not errors
(forward compatibility: a file written by a newer extension still loads).
A missing `version` warns and assumes `1`; any other version is an error.

## Project data files (`[data]`, D021)

The `[data]` keys turn the config folder into an **rpt-studio project** with
shared data files (implementation status: W5.1/W5.2 core landed; host wiring
landing — see [D021](DECISIONS.md)):

- `model_dir` (default `models`) — project-relative folder holding neutral D019
  model files `<id>.model.json` (id `^[A-Za-z0-9_-]+$`). A report's
  `dataSources[]` entry references one with `modelRef: "<id>"` (mutually
  exclusive with an inline `model`); `modelRef` resolves to
  `<model_dir>/<id>.model.json`. The workspace `.rpts` keeps the reference;
  designer, validation, export and runtime receive the model materialized
  inline in memory, `.rptz` and the runtime bundle embed the resolved model so
  they stay self-contained, and saving restores `modelRef`.
- `sample_data` (default `sample-data.json`) — project-relative shared sample
  file. Precedence: report override (container/sealed `sample-data.json`) >
  project sample > deterministic model-generated sample > none.
- Both values are validated as relative POSIX paths (no leading `/`, `..`,
  drive letters or backslashes); an invalid value is a located `config.value`
  error and disables that shared lookup (loud, never silently replaced).
- `<model_dir>/<id>.mapping.json` — optional W4 mapping persisted by
  **rpt-studio: Map Report to Data Model…** when the report belongs to a
  project (`version: 1`, `targetSourceId`, `targetModelId?`, `tableMap`,
  `fieldMap`).

Example project layout:

```text
project/
  rpt-studio.toml              # [data] model_dir = "models", sample_data = "sample-data.json"
  models/
    dataset-deck-report.model.json
    dataset-deck-report.mapping.json
  sample-data.json
  report.rpts                  # dataSources[].modelRef = "dataset-deck-report"
```

## Related settings and environment

- `rpt-studio.batchDir` (workspace setting, default `imports`) — batch output
  root for import/convert/export runs (`<batchDir>/runs/<runId>/`).
- `rpt-studio.batchTimeoutMs` (workspace setting, default `30000`, minimum
  `1000`) — per-file timeout for batch import/convert worker jobs.
  `RPT_STUDIO_BATCH_TIMEOUT_MS` overrides it (positive integer; invalid values
  fall back to the setting/default).
- `RPT_STUDIO_SCAN_LIMIT` — overrides the workspace reportset discovery cap
  (default `10000` results per pattern `.rpts`, `.rptz`, `.rptstudio.json`).
- `RPT_STUDIO_BATCH_WORKER` — set `0`/`false`/`off`/`disabled` to force the
  in-process batch importer fallback.

## Diagnostics

Problems are typed and carry a best-effort line/column:

| Code | Severity | Meaning |
|---|---|---|
| `config.parse` | error | The TOML does not parse (the parser's line/column). |
| `config.version` | error/warning | Missing version (warning, assumes 1) or an unsupported version (error). |
| `config.value` | error | A key has the wrong type or an out-of-range/enum value. |
| `config.unknownKey` | warning | A key this version does not know (ignored). |

An invalid nearest config is **not** silently replaced by a farther one: the
nearest file is the project config, and its issues appear in the **Problems**
panel natively (with the parser's line/column). The config and reportset files
also carry **CodeLens**: *New reportset here* / *Open bundle folder* on
`rpt-studio.toml`, and *Open Designer* / *Preview* / *Export* / *Bundle Runtime*
on a `.rpts`/`.rptz` file.

## What it does not contain

- No `[deploy]`, no server, no HTTP endpoint, no API key or secret. Publishing
  targets contradict the client-runtime boundary (D010/D011) and are out of
  D020.
- No per-reportset override table: the reportset manifest is the override.
- No query text, connection string or credentials: the data model is inert
  (D019/D006).

## Where it applies

| Surface | Key |
|---|---|
| New reportset defaults (page size, orientation, margins, unit, grid) | `[defaults]` |
| `exportAs` default exporter and output folder; Razor namespace | `[export]` |
| `bundleRuntime` output folder, Paged.js source, sample file | `[bundle]` |
| `buildAll` root and skipped folders | `[build]` |
| UI language | `[ui]` |
| Project shared models (`models/<id>.model.json`), shared sample file and W4 mapping | `[data] model_dir` / `sample_data` |

The starter wizard reads `[defaults]` and `[ui]`; `exportAs` reads
`[export]`; `bundleRuntime` and `Open bundle folder` read `[bundle]`; the
`[ui] locale` overrides the workbench language for the host surface. `buildAll`
reads `[build] root`/`skip`. The project core (`findProject`,
`loadProjectModels`, `resolveReportModelRefs`, `restoreModelRefs`,
`projectSampleData`, `samplePrecedence`, `scaffoldProject`) reads `[data]`;
host wiring of modelRef materialization/save restore/sample fallback is
landing (D021).
