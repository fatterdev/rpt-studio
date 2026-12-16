# Migration notes

This page covers two migrations:

1. the document format (v0/v1 → v2), and
2. the acceptance contract (D014/D015/D016 → D018).

Both are automatic on open where possible, and loud where not. Nothing rewrites
a file behind your back.

## v0 / v1 → v2

### What changed

| v0/v1 | v2 |
|---|---|
| `schemaVersion "0"` = flow, `"1"` = positioned (the version implied the layout) | `schemaVersion "2"` with an explicit `layout: "flow" \| "positioned"` |
| Side registries (`bindings[]`, `repeats[]`, `conditions[]`, `visibilities[]`, `assets[]`, `assetId`) | Inlined on the node (`data`, `repeat`, `condition`, `hideWhen`, `totalId`); images carry their own `source` |
| Millimetre frames only | `pageSetup.grid.columns` + per-node `gridRef {col, span}`; `frame` stays the rendering truth |
| Implicit overflow/anchor prose | Explicit `behavior {overflow, anchor}` per node; defaults match v1 |
| Two roles | Inert provenance roles (`reportHeader`, `reportFooter`, `groupHeader`, `groupFooter`, `detail`) plus the behavioral `pageHeader`/`pageFooter` |

The band vocabulary is not an authoring model: roles are metadata, sections are
the only containers, and the designer stays IR-native.

### What happens when you open an old file

- The reader accepts `"0"`, `"1"` and `"2"`. Older documents are **migrated in
  memory**, validated as v2 and opened in the designer.
- The notification says the document uses an older format and was upgraded in
  memory. **Save** writes the v2 form.
- Migration preserves rendering: the v2 HTML and warnings match the v1 output
  (the parity gate in the Rust tests).
- A future `schemaVersion` the reader does not support is refused loudly. It is
  never guessed or partially read.
- Legacy `report.rpts` / `report.rptstudio.json` layouts stay readable and are
  never written again; saving promotes them to the current form.

### What to do

1. Open the reportset in the designer.
2. Check **Problems** and **Losses**; migration is not a license to drop a
   construct.
3. Save. The file is now v2 (stable key order, pretty JSON).
4. If you keep the file in version control, review the diff once: the v2
   document is a reshape, not a different report.

### Reportset forms

A reportset has one id and up to three forms:

- **file** — `orders.rpts`, self-contained (embedded images allowed, zero
  external companions);
- **folder** — `orders.rpts/orders.rpts` plus `assets/` and
  `sample-data.json`;
- **packed** — `orders.rptz` (the v2 manifest plus companions in one container).

Two forms of the same id in one folder are an **ambiguity** with an explicit
resolution command. The `.rptz` `containerVersion` is independent of the IR
`schemaVersion`; `containerVersion 1` stays readable.

## D014 / D015 / D016 → D018

### The acceptance contract changed, not the files

- **D014** introduced the loss ledger and the closed catalog. Its ledger remains
  the import audit: which source construct was seen, where, and what decision
  was recorded.
- **D015** introduced the v2 document and the MCP surface. **D016** introduced
  the `.rptz` container. Both remain.
- **D018** supersedes D014's *acceptance language*: every catalog row is
  `Closed` or `OutOfScope`; `Open` is a defect with an id, not a state. A
  construct that cannot be lowered is a structured error, never a placeholder.
  The gate requires zero `Open` rows on the pinned corpus, with no baseline.

### What this means for an existing reportset

- You do **not** need to re-import. The IR is unchanged by D018; the ledger in
  the file and `loss-ledger.md` stay valid.
- An `OutOfScope` entry keeps its boundary (`hostData`, `fontLicense`,
  `foreignRuntime`, `nativeLibrary`). No fifth reason exists.
- If an entry is `Open`, it is a defect: report it with the catalog id and the
  diagnostics block. Do not work around it by editing the payload into the
  report.
- Decode decisions are typed `ImportDiagnostic` warnings (a documented default)
  or `ImportError`s (nothing is written). They are not coverage cells.
- The MCP server and the `.rptz` codec are unchanged; agents use the same
  `create_report` / `modify_report_layout` / `package_report` tools. See
  [MCP.md](MCP.md).

### Commands that help

| Command | Use |
|---|---|
| **Open Designer** | Migrate in memory and inspect |
| **Save Report** | Write the v2 form |
| **Pack as .rptz** / **Unpack .rptz to .rpts** | Move between the folder and packed forms |
| **Normalize Images to Files / Embedded** | Choose external `assets/` files or `data:` URIs |
| **Resolve Reportset Ambiguity** | Keep one form when both exist |
| **Write Loss Ledger** | Regenerate `loss-ledger.md` from the current ledger |
| **Diagnostics** | A redacted support bundle |

## Compatibility policy

- `schemaVersion` is the only IR version field. Additive changes stay on `"2"`;
  a breaking change bumps to `"3"`.
- Readers tolerate unknown optional properties; an unknown enum value or an
  unsupported construct is a typed diagnostic, never a silent degradation.
- Producers write `"2"` only. The extension never writes a legacy form.
- See [docs/formats/rpts-v2.md §3](formats/rpts-v2.md) and
  [docs/formats/rptz.md §11](formats/rptz.md).
