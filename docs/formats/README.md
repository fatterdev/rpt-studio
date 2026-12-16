# rpt-studio format family

This folder is the home of the rpt-studio storage and distribution formats.
Every file here is normative for the piece of the format it defines; the
implementation tracks these documents, and every format change lands here
**before** any implementation ships (the repo-wide rule in
[`docs/FORMAT.md`](../FORMAT.md) §Compatibility policy).

## The family

| File | Identity | Role | Specification |
|------|----------|------|---------------|
| `.rpts` v2 | Plain JSON, UTF-8, git-diffable | **Source of truth** for a reportset: what the designer, importers and AI agents read and write | [`rpts-v2.md`](rpts-v2.md) + [`ir-schema-v2.json`](ir-schema-v2.json) |
| `.rpts` v0/v1 | Plain JSON (flow / positioned) | Legacy — still read, never written again; the normative archive stays in [`docs/FORMAT.md`](../FORMAT.md) | [`docs/FORMAT.md`](../FORMAT.md) + [`docs/ir-schema.json`](../ir-schema.json) |
| `.rptz` v1 | Binary: header + entry table + one raw DEFLATE stream per entry | **Sealed container**: the whole reportset (manifest + referenced assets + sample data) in one file. Distribution artifact *and* a first-class workspace form | [`rptz.md`](rptz.md) |

## The reportset — three forms, one id

The id is the stem (`orders`); the form is how it is stored (rpts-v2 §2.1):

```text
reports/
  orders.rpts          ← FILE form: self-contained; zero external companions
  orders.rpts/         ← CONTAINER form: manifest (same stem) + assets/ + sample-data.json
  orders.rptz          ← SEALED form: one file containing the reportset
```

Rules: file vs container share the name (impossible to coexist); the sealed
file and an `.rpts` form of the same id are a loud ambiguity error; promotion
to container (first companion) is transparent and visible, demotion is
explicit; the legacy `<folder>/report.rpts` layout stays readable, never
written.

## Data-model inputs

`dataSources[].model` (rpts-v2 §9.1) can be produced from the programmatic
inputs a host already has: JSON Schema, a JSON payload, XSD/XML, CSV/TSV and a
neutral dataset descriptor. The supported subsets, the XML conventions, the
error codes and the deterministic sample rules are normative in
[`data-model.md`](data-model.md); the implementation is `crates/rpt-model-core`
and the `rpt-import-wasm` facade.

## Version matrix

| `schemaVersion` (`.rpts`) | Layout | Notes |
|---|---|---|
| `"0"` | `flow` (implied) | Legacy flow IR. Read-only: readers migrate in memory (§Migration of `rpts-v2.md`) |
| `"1"` | `positioned` (implied) | Legacy positioned IR, coupled to layout. Read-only, migrated the same way |
| `"2"` | `flow` **or** `positioned` (explicit `layout`) | Semantic reshape: node-inline registries (`data`/`repeat`/`condition`/`hideWhen`/`totalId`), grid layer, roles, hybrid image sources, evaluated groups/filters, `dataSources`. The only version producers write |

| `containerVersion` (`.rptz`) | Payload | Notes |
|---|---|---|
| `1` | Entry collection: `report.rpts` (exact bytes) + `sample-data.json` + `assets/*`, one raw DEFLATE stream per entry | The only version writers emit; readers refuse newer loudly. The pre-implementation CBOR draft is superseded (rptz §11); the pre-release codec revision (zstd → DEFLATE) is recorded there too |

Reader/writer policy (inherited from `docs/FORMAT.md`, unchanged in spirit):

- Readers **refuse** versions newer than what they support — fail loudly, never guess.
- Readers accept older versions through the documented migration (`.rpts` `"0"`/`"1"` → v2 in memory; a `.rptz` manifest is always v2 for producers, and the IR refusal rule applies after extraction).
- The designer always writes the newest `schemaVersion` it supports (`"2"`).

## Consumer matrix

| Consumer | `.rpts` v2 | `.rptz` |
|-----------|-----------|---------|
| Designer (extension host, single IR mutator) | read + write (file and container forms) | read + write (sealed form; unpack/pack in memory) |
| Importers (7) | produce v2 (container form when they extract assets) | — |
| Exporters (Handlebars/Razor/Liquid/Vue) | read | — (expand first) |
| Runtime (WASM, `@rpt-studio/runtime`) | read | read (`loadBytes`) |
| MCP server + AI agents | read + write through tools; **direct LLM file editing works here** | read + write through tools only (unpack → ops → pack; the binary is machine-first, not prompt-friendly) |
| `rpt-studio.bundleRuntime` | `template.rpts` in the bundle | `template.rptz` as the sealed alternative |

## Consumers and the evaluation contract

Every rule that binds all interpreters of the IR — evaluation semantics,
diagnostics and the handling of unknown values — remains the shared contract in
[`docs/FORMAT.md`](../FORMAT.md) §Evaluation semantics. `rpts-v2.md` amends it
for the v2-only constructs (image rendering, group and filter evaluation,
behavior defaults); it never contradicts it.

**D018 — coverage or error (2026-11-18).** A construct outside the executed set
is a structured error in the designer, the exporters and the runtime, never a
placeholder; `Open` is a defect in the import ledger, not an acceptance state.
The pre-CE5 placeholder descriptions in the documents above are retired by CE5.

## Implementation status (2026-11-09)

**WP15–WP22 landed the v2 core, wave 1, the designer host, the sealed
reportset and the MCP surface end to end.** `rpt-core::v2` provides the
semantic model, the deterministic in-memory v0/v1 migration,
`validate_report` (structured errors + warnings for the v2 invariants), the
micrometre-exact grid derivation and the asset layer. `rpt-core::container`
implements the `.rptz` codec (RPTZ header, entry table, one raw DEFLATE stream
per entry, per-entry sha256 and trailer, all §6 guards; `miniz_oxide` encoder
and decoder, pure Rust — no C toolchain). The runtime, the seven importers and the four exporters
speak v2: the runtime executes the inline model with the v1 parity gate
(`crates/rpt-runtime-core/tests/v2_parity.rs`), importers produce v2 directly
(fidelity gate green, unchanged Open counts), exporters read v2 with
byte-identical v1↔v2 templates (`crates/rpt-export-core/tests/v2_exports.rs`).
Readers accept `"2"` directly and `"0"`/`"1"` through the migration; writers
emit `"2"` only. The extension host and designer speak v2 (canonical
migrate/validate/write through the core, inline node ops, grid authoring,
loss ledger) and the workspace treats the three reportset forms as one id:
the Reportsets tree/scanner classifies file/container/sealed/legacy, ambiguity
is a loud error with an explicit resolution command, saves write the canonical
form, and the designer opens/saves sealed bytes through the wasm facades.
`rpt-runtime-wasm` exposes `pack_reportset`/`unpack_container`/`externalize_images`/
`embed_images` behind the `host` feature and `load_bytes`/`probe_container` in
the lean web build; `@rpt-studio/runtime` exposes `loadBytes`. **WP22 landed the
MCP surface**: `rpt-core::v2::view` computes the live semantic view (never
stored) and `grid::recompute_grid_frames` applies the `gridRef` precedence; the
node wasm exposes both behind `host`; `extension/src/mcp/` serves the seven tools
and the resources over stdio JSON-RPC (form-transparent file/container/sealed,
loud ambiguity, `package_report` into `export/mcp/`), and the extension
contributes the `rpt-studio.mcp` provider. See [`docs/MCP.md`](../MCP.md).

The implementation sequence is in `docs/EXECUTIVE-PLAN.md` (internal)
§5: **WP16** runtime v2 + parity gate, **WP17** `.rptz` codec, **WP18**
importer v2, **WP19** exporter v2 — wave 1 complete; **WP20**
designer/extension v2; **WP21** `.rptz` workspace/runtime; **WP22** MCP —
the D015/D016 program is complete.

**D019 / DM1–DM2 landed the neutral data model**: `dataSources[].model` in the
IR with validation invariants 26–27, and the `rpt-model-core` parsers (JSON
Schema, JSON sample, XSD, XML sample, CSV/TSV, dataset descriptor) with
deterministic sample generation. The input subsets, conventions and error
codes are normative in [`data-model.md`](data-model.md).

## Decision records

- **D015** — AI-semantic format v2 + MCP surface: [`docs/DECISIONS.md`](../DECISIONS.md)
- **D016** — Sealed container `.rptz` (file collection + DEFLATE): [`docs/DECISIONS.md`](../DECISIONS.md)

## Folder index

| File | Content |
|------|---------|
| [`rpts-v2.md`](rpts-v2.md) | `.rpts` v2 semantic specification (identity, reportset layout, shape, invariants, grid, roles, groups/filters, images, data sources, migration, AI conventions) |
| [`ir-schema-v2.json`](ir-schema-v2.json) | Official JSON Schema (draft 2020-12) of the v2 document — the machine-readable contract, with AI-grade descriptions |
| [`data-model.md`](data-model.md) | Neutral data-model inputs (JSON Schema, JSON sample, XSD, XML sample, CSV/TSV, dataset descriptor): supported subsets, error codes, sample rules |
| [`rptz.md`](rptz.md) | `.rptz` container specification (binary layout, entry set, DEFLATE framing, integrity, limits, packing/unpacking, workspace integration, tooling) |

The early CBOR + CDDL draft of the container (`rptz.cddl`) was retired before
implementation: the container is a schema-agnostic file collection, and
`ir-schema-v2.json` is the single normative schema (rptz §11).
