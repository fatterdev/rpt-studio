# Layout parity harness

`crates/rpt-layout-parity` answers one question for a converted legacy report:
**does the converted `.rptz` keep the original report's layout?** It lays the
original Crystal `.rpt` out through the `rpt-rs` pipeline (`rpt-reader` →
`rpt-data` → `rpt-layout` → Page IR) and lays the converted document out
through the rpt-studio runtime (import → v2 IR → sealed `.rptz` → decode →
`render_template_to_layout`), normalizes both into the same page-absolute
millimetre model and compares them operation by operation.

The harness is a library (`rpt_layout_parity`) plus a CLI binary
(`rpt-layout-parity`). It is part of the Rust workspace and runs offline: it
never opens a database, executes a query or touches the network. Both sides are
laid out with an **empty row source** so the comparison measures the static
layout, not sample data.

## What is compared

Both layouts are normalized into `LayoutDoc`:

- page geometry (`page_width_mm`, `page_height_mm`, per-page size);
- **text**: drawn run start (`anchor_x`), baseline (`baseline_y`), font family,
  size, bold/italic, colour and rotation;
- **geometry**: filled rectangles, ellipses, border/line segments, images,
  polygons and paths.

Normalization removes representation-only differences without hiding real
ones:

- **Word runs → visual lines**: the rpt-studio PDF layout emits one text
  operation per word; adjacent words on the same baseline with the same style
  and a normal word gap are coalesced into the visual line rpt-rs emits. Wide
  gaps (tab stops, separate columns) stay separate.
- **Rectangle strokes → border lines**: an rpt-rs stroked rectangle becomes a
  fill-only rect plus four border segments, matching the runtime's border
  `Line` operations.
- **Metric-model drift**: rpt-rs measures with `ApproxLayout`, the runtime with
  AFM base-14 advances. For right/centre-aligned text the harness accepts a
  matching aligned edge when the start differs only by the metric model (for
  example a tab-expanded right-aligned run).
- **Whitespace**: the runtime's positioned text keeps Crystal's non-collapsing
  whitespace: tabs advance to the next quarter-inch tab stop and
  leading/trailing spaces count for wrapping and alignment.

## Verdicts and metrics

For each report the harness reports:

| Field | Meaning |
|---|---|
| `score` | F1 of matched content (text weight 1, geometry weight 0.5; exact matches count 1, moved/style-changed matches 0.5) |
| `precision`, `recall` | converted-vs-original and original-vs-converted coverage |
| `metrics` | counts: matched/missing/extra/moved/style-mismatched text; matched/missing/extra/changed geometry |
| `issues` | structured diffs: `missingText`, `extraText`, `movedText` (`dx_mm`/`dy_mm`), `textStyle`, `missingGeometry`, `extraGeometry`, `geometryChanged`, `geometryStyle`, `pageCount`, `pageSize` |
| `originalDefects`, `convertedDefects` | quality checks: operations outside the page and overlapping text boxes |
| `openLosses`, `outOfScopeLosses` | the converted IR's ledger counts |
| `verdict` | `parity` (1:1 within tolerance, no issues), `better` (score ≥ 0.9, no missing content, fewer quality defects than the original), `close` (score ≥ 0.9), `divergent`, or `failed` |

Tolerances default to 1.5 mm position, 0.75 pt font size and IoU 0.35/0.8 for
geometry; they live in `CompareOptions` and are serialized with the corpus
report.

## CLI

```bash
# whole corpus (flat folder of .rpt files; writes JSON + Markdown)
cargo run -p rpt-layout-parity --release -- path\to\corpus \
  --out .scratch/layout-parity

# subset / one report
cargo run -p rpt-layout-parity --release -- path\to\corpus \
  --filter report-name --out .scratch/layout-parity-one
cargo run -p rpt-layout-parity --release -- --report path\to\report.rpt --out .scratch\one

# compare an original .rpt with an existing converted .rpts/.rptz (JSON for tools)
cargo run -p rpt-layout-parity --release -- \
  --original path\to\report.rpt --converted path\to\report.rptz --json
```

Corpus runs use one worker per core (up to 8, `--threads N` overrides), write
`layout-parity.json` and `layout-parity.md` under `--out`, and print a summary
line. A failed import/render is reported as `failed` with its error; it never
aborts the corpus run.

## Tests

- `cargo test -p rpt-layout-parity` runs the synthetic matcher tests and, when
  the local sample exists, the `samples/crystal/report.rpt` integration test
  (skips cleanly when the gitignored sample is absent).
- Set `RPT_STUDIO_LAYOUT_CORPUS` to a folder of `.rpt` files to run the corpus
  test in `crates/rpt-layout-parity/tests/parity.rs`; it summarizes verdicts
  and fails only if every report fails to import/render.

## Integration with the AI-assisted import flow

`rpt-layout-parity --original <rpt> --converted <candidate> --json` is the
layout-check hook consumed by the AI-assisted import flow (`--layout-tool` on
the `ai-import` CLI and `rpt-studio.ai.layoutTool` in the editor). Every repair
round can therefore be scored against the original report and the model
receives the remaining parity issues as reflection input. See
[AI-ASSISTED-IMPORT.md](AI-ASSISTED-IMPORT.md).
