mod common;

// Fidelity metric: `Open` occurrences per LOSS-MAP
// catalogId over the pinned corpus. The corpus is the file list below — adding
// a file is never a regression; it joins only by updating this list. All seven
// importers are migrated to the loss ledger (crystal is code-built, see the
// fixture below); the baseline pins the corpus counts in both directions. The
// "cannot rise" gate arms later and only for catalogIds whose capability has
// already merged.
use std::collections::BTreeMap;
use std::path::Path;

use rpt_import_core::{
    BirtImportOptions, FrxImportOptions, JrxmlImportOptions, MrtImportOptions, RdlImportOptions,
    RepxImportOptions, import_birt, import_frx, import_jrxml, import_mrt, import_rdl, import_repx,
    out_of_scope,
};

const CORPUS: [(&str, &str, &str); 7] = [
    ("birt", "birt", "order-summary.rptdesign"),
    ("frx", "frx", "order-summary.frx"),
    ("jrxml", "jrxml", "order-summary.jrxml"),
    ("mrt", "mrt", "order-summary.mrt"),
    ("mrt-json", "mrt", "order-summary-json.mrt"),
    ("rdl", "rdl", "order-summary.rdl"),
    ("repx", "repx", "employee-list.repx"),
];

// WP2 baseline over the corpus above (crystal is code-built, see below).
// rdl/order-summary.rdl: page header band keeps per-object frames, Chart1
// dropped.
// jrxml/order-summary.jrxml: Logo image dropped, one compound variable usage
// + the declarations note (2 rows), compound expression dropped, FROM-table
// inference.
// birt/order-summary.rptdesign: data sources + queries stay with the host,
// parameter default dropped, table group dropped, Chart extended item dropped.
// frx/order-summary.frx: Logo picture dropped, mixed text object.
// mrt/order-summary.mrt + mrt-json/order-summary-json.mrt: JSON conversion
// stage (json fixture only), variables resolved/dropped per usage, group bands
// with condition keys, compound text tokens dropped.
// repx/employee-list.repx: dotted refs de-qualified, compound/mixed controls,
// format strings, usage-added fields.
// WP3 (positioned layout) closed the geometry family on this corpus: every
// importer now emits frames (schema "1"), so `loss.geometry.positions`,
// `loss.band.page-joined` and `loss.band.page-mixed` are zero — the rows left
// the baseline (a zero-count row is asserted by absence).
// WP4 (totals) closed the aggregate family on this corpus: every whole-formula
// aggregate lowers into `totals[]` (rdl `=Sum(Fields!Qty.Value)`, jrxml
// `TotalQty` calc=Sum, birt `Total.sum(dataSetRow["Qty"])`, frx
// `TotalQty` TotalType="Sum"), so `loss.total.summary` and
// `loss.total.definitions` are zero — the rows left the baseline too.
// WP5 (Rhai) closed the formula families on this corpus: every compound /
// fieldless / print-state formula lowers to a `bindings[].expr` script that
// compiles on the engine at import time, so `loss.formula.compound`,
// `loss.formula.fieldless` and `loss.formula.print-state` are zero — the rows
// left the baseline too. `loss.formula.variables` keeps one honest row per
// mrt fixture: the `Title` variable is defined but never used, so its value
// never enters the IR (usages resolve individually; unused definitions stay
// visible).
//
// WP6 deltas (same change): `loss.format.patterns` left the baseline — the
// repx XRPageInfo `TextFormatString` lowers into the page template and the
// recognized format tokens attach to fields (`loss.format.patterns` only
// keeps rows for tokens outside the closed grammar); `loss.param.defaults`
// left the baseline — the birt literal `defaultValue` attaches to the field.
// `loss.style.map`/`loss.format.page-numbers(-bool)` are zero on the corpus
// (asserted by absence).
// WP8 deltas (same change): the group families left the baseline — every
// corpus group construct lowers into `repeats[].groups` (birt table group
// `keyExpr`, mrt/mrt-json `GroupHeaderBand` Condition `{Source.Column}` with
// the band content, repx `GroupFields` + GroupUnion=WithFirstDetail; crystal
// fixture: the group definition pairs to its header band). What stays outside
// the lowered shape keeps its row: crystal period/hierarchical grouping and
// Top-N sorts (`loss.group.key`/`loss.group.sort`), pagination flags
// (`loss.group.options`) — none occur on the corpus.
// WP9 deltas (same change): the kind rows left the baseline — the jrxml Logo
// `<image>` and the frx `Logo` `PictureObject` lower to image nodes (the
// pinned sources carry no bytes: placements without data, honest empty boxes
// at runtime, no rows).
// WP10 chart note (same change): the two corpus charts stay `Open` because the
// pinned sources are empty shells — the rdl `<Chart Name="QtyChart"/>` carries
// no type/series and the birt `QtyChart` extended item carries no chart model
// (`xmlRepresentation`); there is nothing to lower without inventing a
// definition. The closed-shape lowering is exercised by the inline fixtures in
// tests/rdl.rs, tests/birt.rs, tests/jrxml.rs, tests/crystal.rs and
// tests/mrt.rs; the baseline count stays 2 by design.
const BASELINE_OPEN_PER_CATALOG: [(&str, u32); 6] = [
    ("loss.data.inference", 1),
    ("loss.data.relations", 2),
    ("loss.decode.stage", 1),
    ("loss.formula.variables", 2),
    ("loss.kind.chart", 2),
    ("loss.param.inference", 2),
];

fn sample_path(dir: &str, file: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/").to_string() + dir + "/" + file
}

fn import_pinned(importer: &str, dir: &str, file: &str) -> rpt_import_core::ImportedProject {
    let path = sample_path(dir, file);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("corpus file {path}: {e}"));
    let source = format!("{importer}/{file}");
    let out = match importer {
        "birt" => import_birt(
            &bytes,
            &BirtImportOptions {
                source_name: source.clone(),
            },
        ),
        "frx" => import_frx(
            &bytes,
            &FrxImportOptions {
                source_name: source.clone(),
            },
        ),
        "jrxml" => import_jrxml(
            &bytes,
            &JrxmlImportOptions {
                source_name: source.clone(),
            },
        ),
        "mrt" | "mrt-json" => import_mrt(
            &bytes,
            &MrtImportOptions {
                source_name: source.clone(),
            },
        ),
        "rdl" => import_rdl(
            &bytes,
            &RdlImportOptions {
                source_name: source.clone(),
            },
        ),
        "repx" => import_repx(
            &bytes,
            &RepxImportOptions {
                source_name: source.clone(),
            },
        ),
        "crystal" => unreachable!("crystal corpus is code-built (tests/crystal.rs)"),
        other => unreachable!("unknown corpus importer {other}"),
    }
    .unwrap_or_else(|e| panic!("corpus import {source} failed: {e}"));
    // D014 / WP12: the file records its producing importer (the panel filter).
    let expected_importer = if importer == "mrt-json" {
        "mrt"
    } else {
        importer
    };
    assert_eq!(
        out.ir.meta.importer.as_deref(),
        Some(expected_importer),
        "meta.importer on {source}"
    );
    out
}

#[test]
fn corpus_baseline_open_counts_per_catalog() {
    let mut open_per_catalog: BTreeMap<String, u32> = BTreeMap::new();

    for (importer, dir, file) in CORPUS {
        let out = import_pinned(importer, dir, file);
        // Every import must satisfy the producer contract, ledger included.
        common::validate(&out.ir);
        for loss in &out.ir.losses {
            if loss.status == rpt_core::LossStatus::Open {
                *open_per_catalog.entry(loss.catalog_id.clone()).or_default() += 1;
            }
            if loss.status == rpt_core::LossStatus::OutOfScope {
                let message = loss.message.as_deref().unwrap_or("");
                assert!(
                    [
                        out_of_scope::HOST_DATA,
                        out_of_scope::FONT_LICENSE,
                        out_of_scope::FOREIGN_RUNTIME,
                        out_of_scope::NATIVE_LIBRARY
                    ]
                    .iter()
                    .any(|r| message.starts_with(r)),
                    "OutOfScope entry {} carries no closed reason: {message:?}",
                    loss.occurrence_id
                );
            }
        }
    }

    // Print the metric table (cargo test -- --nocapture).
    println!("catalogId\topen-occurrences");
    for (catalog, count) in &open_per_catalog {
        println!("{catalog}\t{count}");
    }

    // Baseline gate (exact counts): every migrated importer's Open counts must
    // not drift silently in either direction. A new corpus file joins by
    // updating CORPUS + this baseline in the same PR.
    if std::env::var("FIDELITY_PROBE").is_ok() {
        return;
    }
    for (catalog, expected) in BASELINE_OPEN_PER_CATALOG {
        assert_eq!(
            open_per_catalog.get(catalog).copied().unwrap_or(0),
            expected,
            "baseline drift for {catalog}"
        );
    }
}

/// Acceptance gate (D014): on the pinned corpus the
/// ledger contains only `OutOfScope` and the `Open` rows of functions the
/// corpus does not contain. A geometry row or a ring-1/2 formula row means a
/// capability WP is not finished; `loss.formula.variables` is the documented
/// per-definition note for unused variables (no formula is carried), and the
/// remaining rows are honest decode/inference diagnostics.
#[test]
fn corpus_ledger_contains_only_out_of_scope_and_uncovered_opens() {
    const ALLOWED_OPEN: [&str; 6] = [
        "loss.data.inference",
        "loss.data.relations",
        "loss.decode.stage",
        "loss.formula.variables",
        "loss.kind.chart",
        "loss.param.inference",
    ];
    const CLOSED_FORMULA_FAMILIES: [&str; 4] = [
        "loss.formula.compound",
        "loss.formula.fieldless",
        "loss.formula.print-state",
        "loss.formula.text-first-field",
    ];

    let check = |catalog: &str, source: &str| {
        assert!(
            !catalog.starts_with("loss.geometry."),
            "{source}: geometry row {catalog} survives the corpus gate"
        );
        assert!(
            !CLOSED_FORMULA_FAMILIES.contains(&catalog),
            "{source}: ring-1/2 formula row {catalog} survives the corpus gate"
        );
        assert!(
            ALLOWED_OPEN.contains(&catalog),
            "{source}: unexpected Open row {catalog} on the pinned corpus"
        );
    };

    for (importer, dir, file) in CORPUS {
        let out = import_pinned(importer, dir, file);
        for loss in &out.ir.losses {
            if loss.status == rpt_core::LossStatus::Open {
                check(&loss.catalog_id, &format!("{importer}/{file}"));
            }
        }
    }

    let crystal = rpt_import_core::import_crystal(
        &crystal_fixture(),
        &rpt_import_core::CrystalImportOptions {
            source_name: "fidelity-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    );
    for loss in &crystal.ir.losses {
        if loss.status == rpt_core::LossStatus::Open {
            check(&loss.catalog_id, "crystal fixture");
        }
    }
}

// ── Program gate (D014) ──────────────────────────────────────────────────────
// The program gate, machine-checked against docs/LOSS-MAP.md §3 (the catalog
// is the single source of truth):
//  1. no construct in a list without a catalog row — every `loss.*` id used in
//     any table of the document is a §3 row, every closure cell classifies,
//     every `OutOfScope` cell cites one of the four closed reasons;
//  2. after every capability WP, `Open` of its catalogIds on the pinned corpus
//     = 0 — every capability row emits zero `Open` occurrences on the corpus
//     except the two documented notes below (an unused variable definition has
//     no usage to inline; an empty chart shell has no shape to lower without
//     inventing a definition). The metric counts are pinned exactly, and a row
//     for a function the corpus does not exercise is never counted covered by
//     absence alone: `decode`/`open` rows stay in the denominator.

/// Parses docs/LOSS-MAP.md §3 (Construct families): catalogId → closure cell,
/// in document order. `\|` escapes inside table cells survive the split.
fn loss_map_catalog() -> Vec<(String, String)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/LOSS-MAP.md");
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let mut in_section = false;
    let mut rows = Vec::new();
    for line in text.lines() {
        if line.starts_with("## 3. Construct families") {
            in_section = true;
            continue;
        }
        if in_section && line.starts_with("## ") {
            break;
        }
        if in_section && line.starts_with("| `loss.") {
            let cells = markdown_table_cells(line);
            let id = cells[1].trim_matches('`').to_string();
            rows.push((id, cells[3].clone()));
        }
    }
    rows
}

/// Splits a markdown table row on unescaped `|` (the catalog escapes literal
/// pipes inside cells as `\|`).
fn markdown_table_cells(line: &str) -> Vec<String> {
    let mut escaped = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'|') {
            escaped.push('\u{1}');
            chars.next();
        } else {
            escaped.push(c);
        }
    }
    escaped
        .split('|')
        .map(|cell| cell.trim().replace('\u{1}', "|"))
        .collect()
}

/// The closure classification of a §3 row (docs/LOSS-MAP.md §2 legend).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closure {
    /// One of the four closed reasons — out of the denominator.
    OutOfScope,
    /// `open`: no capability claims the row yet; stays in the denominator.
    Unclaimed,
    /// Honest decode/diagnostic: the occurrence stays in the denominator.
    Decode,
    /// frame/total/rhai/style/format/template/param/groups/kind/flow (+ the
    /// WP1/WP12 meta rows): the capability executes the construct.
    Capability,
}

fn closure_of(cell: &str) -> Closure {
    let first = cell
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("");
    match first {
        "OutOfScope" => Closure::OutOfScope,
        "open" => Closure::Unclaimed,
        "decode" => Closure::Decode,
        "frame" | "total" | "rhai" | "style" | "format" | "template" | "param" | "group"
        | "groups" | "kind" | "flow" | "WP1" => Closure::Capability,
        other => panic!("LOSS-MAP §3: unclassified closure {other:?} in {cell:?}"),
    }
}

/// LOSS-MAP.md must never reference a construct without a catalog row: every
/// backticked `loss.*` token in any table row of the document is a §3 row, and
/// every `OutOfScope` row cites one of the four closed reasons (WP13 gate 1:
/// "no construct in a list without a voice").
#[test]
fn catalog_tables_reference_only_section_3_rows() {
    const OUT_OF_SCOPE_REASONS: [&str; 4] = [
        out_of_scope::HOST_DATA,
        out_of_scope::FONT_LICENSE,
        out_of_scope::FOREIGN_RUNTIME,
        out_of_scope::NATIVE_LIBRARY,
    ];

    let catalog = loss_map_catalog();
    assert_eq!(catalog.len(), 68, "LOSS-MAP §3 row count changed");
    let ids: Vec<&str> = catalog.iter().map(|(id, _)| id.as_str()).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        ids.len(),
        "duplicate catalogId in LOSS-MAP §3"
    );

    for (id, closure) in &catalog {
        if closure_of(closure) == Closure::OutOfScope {
            assert!(
                OUT_OF_SCOPE_REASONS.iter().any(|r| closure.contains(r)),
                "{id}: OutOfScope cites no closed reason: {closure:?}"
            );
        }
    }

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/LOSS-MAP.md");
    let text = std::fs::read_to_string(path).expect("LOSS-MAP.md is readable");
    for (n, line) in text.lines().enumerate() {
        if !line.starts_with('|') {
            continue;
        }
        for token in backticked_loss_ids(line) {
            assert!(
                ids.contains(&token.as_str()),
                "LOSS-MAP.md:{}: {token} is not a §3 catalog row",
                n + 1
            );
        }
    }
}

fn backticked_loss_ids(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('`') else {
            break;
        };
        if rest[..end].starts_with("loss.") {
            out.push(rest[..end].to_string());
        }
        rest = &rest[end + 1..];
    }
    out
}

/// WP13 gate 2: on the pinned corpus, `Open` of every capability catalogId is
/// zero — except the two documented notes (exact counts pinned). The metric is
/// pinned too: 68 catalog rows − 3 `OutOfScope` = 65 denominator; 49 closed;
/// 16 honest non-closed rows (12 decode + 2 unclaimed + the 2 documented
/// notes). Any corpus or catalog change that moves these numbers updates the
/// gate, LOSS-MAP §21 and the README numerator in the same commit.
#[test]
fn catalog_coverage_gate_is_exact_on_the_pinned_corpus() {
    // catalogId → the exact Open count the corpus may carry for a capability
    // row (a documented note); every other capability row must be zero.
    const DOCUMENTED_NOTES: [(&str, u32); 2] = [
        ("loss.formula.variables", 2), // one unused definition per mrt fixture
        ("loss.kind.chart", 2),        // empty shells: rdl + birt samples
    ];

    let catalog = loss_map_catalog();
    let kinds: BTreeMap<String, Closure> = catalog
        .iter()
        .map(|(id, closure)| (id.clone(), closure_of(closure)))
        .collect();

    // Corpus + the code-built crystal fixture, Open occurrences per catalogId.
    let mut open_per_catalog: BTreeMap<String, u32> = BTreeMap::new();
    for (importer, dir, file) in CORPUS {
        record_open(&import_pinned(importer, dir, file), &mut open_per_catalog);
    }
    let crystal = rpt_import_core::import_crystal(
        &crystal_fixture(),
        &rpt_import_core::CrystalImportOptions {
            source_name: "fidelity-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    );
    record_open(&crystal, &mut open_per_catalog);

    // The ledger only ever names catalog rows.
    for id in open_per_catalog.keys() {
        assert!(
            kinds.contains_key(id),
            "ledger names {id}, which is not a LOSS-MAP §3 catalog row"
        );
    }

    let mut denominator = 0_u32;
    let mut out_of_scope_rows = 0_u32;
    let mut closed = 0_u32;
    let mut decode_rows = 0_u32;
    let mut unclaimed_rows = 0_u32;
    let mut documented_rows = 0_u32;
    for (id, kind) in &kinds {
        match kind {
            Closure::OutOfScope => {
                out_of_scope_rows += 1;
                continue;
            }
            Closure::Decode => {
                decode_rows += 1;
                denominator += 1;
                continue;
            }
            Closure::Unclaimed => {
                unclaimed_rows += 1;
                denominator += 1;
                continue;
            }
            Closure::Capability => {
                denominator += 1;
                let expected = DOCUMENTED_NOTES
                    .iter()
                    .find(|(note_id, _)| note_id == id)
                    .map(|(_, count)| *count)
                    .unwrap_or(0);
                let seen = open_per_catalog.get(id).copied().unwrap_or(0);
                assert_eq!(
                    seen, expected,
                    "WP13 gate: capability row {id} emits {seen} Open occurrence(s) \
                     on the pinned corpus (expected {expected})"
                );
                if expected == 0 {
                    closed += 1;
                } else {
                    documented_rows += 1;
                }
            }
        }
    }

    // The two documented notes are exactly the two rows: no third capability
    // row may linger Open, and no note may disappear silently.
    let mut flagged: Vec<&str> = open_per_catalog
        .keys()
        .filter(|id| matches!(kinds.get(id.as_str()), Some(Closure::Capability)))
        .map(|id| id.as_str())
        .collect();
    flagged.sort_unstable();
    assert_eq!(flagged, ["loss.formula.variables", "loss.kind.chart"]);

    println!(
        "WP13 metric: catalog {} | closed {} | denominator {} | outOfScope {} | \
         decode {} | unclaimed {} | documented {}",
        kinds.len(),
        closed,
        denominator,
        out_of_scope_rows,
        decode_rows,
        unclaimed_rows,
        documented_rows
    );

    assert_eq!(out_of_scope_rows, 3, "OutOfScope rows");
    assert_eq!(
        denominator, 65,
        "denominator = 68 catalog rows − 3 OutOfScope"
    );
    assert_eq!(closed, 49, "closed rows (the numerator)");
    assert_eq!(decode_rows, 12, "decode rows");
    assert_eq!(unclaimed_rows, 2, "open rows");
    assert_eq!(documented_rows, 2, "documented-note rows");
}

fn record_open(
    out: &rpt_import_core::ImportedProject,
    open_per_catalog: &mut BTreeMap<String, u32>,
) {
    for loss in &out.ir.losses {
        if loss.status == rpt_core::LossStatus::Open {
            *open_per_catalog.entry(loss.catalog_id.clone()).or_default() += 1;
        }
    }
}

// Baseline for the migrated crystal importer, measured on the fixture below
// (the crystal corpus is code-built: tests/crystal.rs + this scenario).
// catalogId → expected Open occurrences on the fixture. WP5 closed the
// print-state row on this fixture: the detail `Print Date` special field
// lowers to a `print_date()` script binding (asserted by absence), so
// `loss.formula.print-state` is zero and left the baseline (zero-count rows
// are asserted by absence). WP7 closed `loss.cond.suppress` the same way:
// the detail `Suppressed1` object's bare suppress formula lowers to the
// `visibilities[]` guard (truthy → hidden). WP8 closed the group rows the
// same way: the fixture's group definition pairs to its header band and
// lowers into `repeats[].groups` (`loss.group.bands`/`loss.group.key` are
// zero, asserted by absence). WP9 closed the kind rows the same way: the
// `Title1` rich object lowers to `runs[]` (a bold run + a plain one) and the
// `Picture1` OLE payload joins `assets[]` (`loss.kind.rich-text`/
// `loss.kind.image` are zero, asserted by absence). WP12 closed the last
// geometry row: the `Line1` line lowers to a bordered frame (the WP3
// closure), so the fixture ledger carries no Open occurrence at all.
const CRYSTAL_FIXTURE_BASELINE: [(&str, u32); 0] = [];

/// A minimal valid 2×2 PNG (8-bit RGBA) built at test time: signature +
/// IHDR + one stored-deflate IDAT + IEND, so the picture OLE payload is a
/// real image the runtime can embed (WP9). The decoder ignores CRCs, so the
/// placeholder CRC bytes are fine for the import + render chain.
fn tiny_png() -> Vec<u8> {
    let chunk = |kind: &[u8; 4], body: &[u8]| {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out.extend_from_slice(&[0, 0, 0, 0]); // CRC placeholder
        out
    };
    let ihdr_body: Vec<u8> = [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0].to_vec();
    let raw: Vec<u8> = [
        0, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 255, 128,
    ]
    .to_vec();
    let mut z: Vec<u8> = vec![0x78, 0x01];
    z.push(0x01);
    let len = raw.len() as u16;
    z.extend_from_slice(&len.to_le_bytes());
    z.extend_from_slice(&(!len).to_le_bytes());
    z.extend_from_slice(&raw);
    let (mut a, mut b): (u32, u32) = (1, 0);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&chunk(b"IHDR", &ihdr_body));
    png.extend_from_slice(&chunk(b"IDAT", &z));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    png
}

fn crystal_fixture() -> rpt_model::Report {
    use rpt_model::*;
    let field_object = |name: &str, data_source: &str, kind: FieldRefKind| ReportObject {
        name: name.to_string(),
        kind: ReportObjectKind::Field(Box::new(FieldObject {
            data_source: data_source.to_string(),
            ref_kind: kind,
            ..FieldObject::default()
        })),
        ..ReportObject::default()
    };
    let text_object = |name: &str, text: &str| ReportObject {
        name: name.to_string(),
        kind: ReportObjectKind::Text(TextObject {
            paragraphs: vec![Paragraph {
                runs: vec![TextRun {
                    text: text.to_string(),
                    ..TextRun::default()
                }],
                ..Paragraph::default()
            }],
            ..TextObject::default()
        }),
        ..ReportObject::default()
    };
    // The WP9 rich object: two runs (a bold one + a plain one) — the run tree
    // lowers to `runs[]` with the closed run-style grammar.
    let rich_object = |name: &str, first: &str, second: &str| ReportObject {
        name: name.to_string(),
        kind: ReportObjectKind::Text(TextObject {
            paragraphs: vec![Paragraph {
                runs: vec![
                    TextRun {
                        text: first.to_string(),
                        font: Some(rpt_model::Font {
                            bold: true,
                            ..rpt_model::Font::default()
                        }),
                        ..TextRun::default()
                    },
                    TextRun {
                        text: second.to_string(),
                        ..TextRun::default()
                    },
                ],
                ..Paragraph::default()
            }],
            ..TextObject::default()
        }),
        ..ReportObject::default()
    };
    let picture_object = |name: &str, data: &[u8]| ReportObject {
        name: name.to_string(),
        kind: ReportObjectKind::Picture(PictureObject {
            data: data.to_vec(),
            ..PictureObject::default()
        }),
        ..ReportObject::default()
    };
    let area = |kind: AreaSectionKind, name: &str, objects: Vec<ReportObject>| Area {
        kind,
        name: name.to_string(),
        sections: vec![Section {
            kind,
            name: name.to_string(),
            objects,
            ..Section::default()
        }],
        ..Area::default()
    };
    let mut r = Report {
        report_definition: ReportDefinition {
            areas: vec![
                area(
                    AreaSectionKind::ReportHeader,
                    "Report Header",
                    vec![rich_object("Title1", "Invoice", " 2026")],
                ),
                area(
                    AreaSectionKind::GroupHeader,
                    "Group Header 1",
                    vec![text_object("GroupTitle1", "Group")],
                ),
                area(
                    AreaSectionKind::Detail,
                    "Details",
                    vec![
                        field_object("Field1", "{Command.name}", FieldRefKind::DatabaseField),
                        picture_object("Picture1", &tiny_png()),
                        ReportObject {
                            name: "Line1".to_string(),
                            // A real horizontal rule: 5000 twips wide, no
                            // height. It lowers to a bordered frame (WP3
                            // closure), never a `loss.geometry.shapes` row.
                            bounds: rpt_model::Rect {
                                left: rpt_model::Twips(0),
                                top: rpt_model::Twips(500),
                                width: rpt_model::Twips(5000),
                                height: rpt_model::Twips(0),
                            },
                            kind: ReportObjectKind::Line(LineShape::default()),
                            ..ReportObject::default()
                        },
                        field_object("PrintDate1", "{Print Date}", FieldRefKind::Special),
                        ReportObject {
                            name: "Suppressed1".to_string(),
                            kind: ReportObjectKind::Text(TextObject {
                                paragraphs: vec![Paragraph {
                                    runs: vec![TextRun {
                                        text: "conditional".to_string(),
                                        ..TextRun::default()
                                    }],
                                    ..Paragraph::default()
                                }],
                                ..TextObject::default()
                            }),
                            format: ObjectFormat {
                                suppress: Conditioned {
                                    value: false,
                                    // The bare conditional formula (rpt-model
                                    // `Conditioned<T>.formula` is the suppress
                                    // condition itself, SDK EnableSuppress): it
                                    // lowers to the WP7 visibility guard direct
                                    // (truthy → hidden).
                                    formula: Some(Formula("{Command.name} = \"x\"".to_string())),
                                },
                                ..ObjectFormat::default()
                            },
                            ..ReportObject::default()
                        },
                    ],
                ),
                area(
                    AreaSectionKind::ReportFooter,
                    "Report Footer",
                    vec![field_object(
                        "Sum1",
                        "Sum ({Command.Amount})",
                        FieldRefKind::Summary,
                    )],
                ),
                area(
                    AreaSectionKind::PageFooter,
                    "Page Footer",
                    vec![text_object("Page1", "Page ")],
                ),
            ],
            ..ReportDefinition::default()
        },
        database: Database {
            tables: vec![Table {
                name: "ORDERS".to_string(),
                alias: "Command".to_string(),
                data_fields: vec![
                    DbFieldDef {
                        name: "name".to_string(),
                        value_type: FieldValueType::String,
                        ..DbFieldDef::default()
                    },
                    DbFieldDef {
                        name: "Amount".to_string(),
                        value_type: FieldValueType::Number,
                        ..DbFieldDef::default()
                    },
                ],
                ..Table::default()
            }],
            ..Database::default()
        },
        data_definition: DataDefinition {
            field_definitions: vec![
                FieldDef {
                    name: "name".to_string(),
                    value_type: FieldValueType::String,
                    kind: FieldKindData::Database(DbField {
                        table_alias: "Command".to_string(),
                        unique_id: String::new(),
                    }),
                    ..FieldDef::default()
                },
                FieldDef {
                    name: "Amount".to_string(),
                    value_type: FieldValueType::Number,
                    kind: FieldKindData::Database(DbField {
                        table_alias: "Command".to_string(),
                        unique_id: String::new(),
                    }),
                    ..FieldDef::default()
                },
            ],
            ..DataDefinition::default()
        },
        ..Report::default()
    };
    r.data_definition.groups.push(Group {
        condition_field: "Command.name".to_string(),
        ..Group::default()
    });
    // WP11 (docs/FORMAT.md §Filters): the report's record selection lowers
    // into the detail repeat's row filter (truthy keeps the row).
    r.data_definition.record_selection = Some(Formula("{Command.Amount} > 0".to_string()));
    r
}

#[test]
fn crystal_fixture_baseline_open_counts_per_catalog() {
    let out = rpt_import_core::import_crystal(
        &crystal_fixture(),
        &rpt_import_core::CrystalImportOptions {
            source_name: "fidelity-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    );
    common::validate(&out.ir);

    let mut open_per_catalog: BTreeMap<String, u32> = BTreeMap::new();
    for loss in &out.ir.losses {
        if loss.status == rpt_core::LossStatus::Open {
            *open_per_catalog.entry(loss.catalog_id.clone()).or_default() += 1;
        }
    }
    println!("catalogId\topen-occurrences");
    for (catalog, count) in &open_per_catalog {
        println!("{catalog}\t{count}");
    }

    for (catalog, expected) in CRYSTAL_FIXTURE_BASELINE {
        assert_eq!(
            open_per_catalog.get(catalog).copied().unwrap_or(0),
            expected,
            "baseline drift for {catalog}: got {:?}",
            open_per_catalog
        );
    }
    // The WP4 total row: the ReportFooter summary lowers into `totals[]`.
    assert!(losses_of_open(&out, "loss.total.summary").is_empty());
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(out.ir.totals[0].field_path, "Command.Amount");

    // WP7 (docs/FORMAT.md §Visibility): the Suppressed1 suppress formula
    // lowers to the visibility guard — whole Rhai, truthy → hidden, never a
    // truncated formula and never an always-visible object. No Open row.
    assert!(losses_of_open(&out, "loss.cond.suppress").is_empty());
    let suppressed_id = "Suppressed1";
    let guard = common::node_guard(&out.ir, suppressed_id)
        .expect("the suppressed object carries a visibility guard");
    let script = guard.as_ref().expect("the guard lowers to Rhai");
    assert_eq!(script.lang, "rhai");
    assert!(
        script.source.contains("field(\"command.name\")"),
        "{:?}",
        script.source
    );
    // The guard hides the object when the condition holds: the script is the
    // suppress condition itself (truthy → hidden).
    assert_eq!(
        common::guards(&out.ir).len(),
        1,
        "{:?}",
        common::guards(&out.ir)
    );

    // WP9 (docs/FORMAT.md §Images): the Picture1 OLE payload becomes a
    // self-contained `data:` source and the image node references it.
    assert_eq!(
        common::image_sources(&out.ir).len(),
        1,
        "{:?}",
        common::image_sources(&out.ir)
    );
    assert_eq!(
        common::data_uri_media_type(common::image_sources(&out.ir)[0]),
        Some("image/png")
    );
    let image = out
        .ir
        .document
        .children
        .as_ref()
        .and_then(|kids| {
            kids.iter()
                .flat_map(|k| k.children.iter().flatten())
                .find(|n| n.id.as_str() == "Picture1")
        })
        .expect("the picture lowers to an image node");
    assert_eq!(image.kind, rpt_core::NodeKind::Image);
    assert_eq!(
        image.image.as_ref().unwrap().source,
        common::image_sources(&out.ir)[0]
    );

    // WP9 (docs/FORMAT.md §Runs): the Title1 rich object lowers to `runs[]`
    // — a bold run + a plain one, no rich-text row.
    let title = out
        .ir
        .document
        .children
        .as_ref()
        .and_then(|kids| {
            kids.iter()
                .flat_map(|k| k.children.iter().flatten())
                .find(|n| n.id.as_str() == "Title1")
        })
        .expect("the rich object lowers to a text node");
    assert_eq!(title.kind, rpt_core::NodeKind::Text);
    let runs = title.runs.as_ref().expect("the content shape is runs");
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].text, "Invoice");
    assert_eq!(runs[0].style.as_ref().and_then(|s| s.bold), Some(true));
    assert_eq!(runs[1].text, " 2026");
    assert!(runs[1].style.is_none());

    // WP11 (docs/FORMAT.md §Filters): the record selection lowers into the
    // detail repeat's row filter — whole Rhai, no Open row, never a
    // truncated condition.
    assert!(losses_of_open(&out, "loss.filter.expression").is_empty());
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    let filter = repeat
        .filter
        .as_ref()
        .expect("the record selection lowers onto the repeat");
    assert_eq!(filter.lang, "rhai");
    assert!(
        filter.source.contains("field(\"command.Amount\")"),
        "{}",
        filter.source
    );

    // WP12: the fixture ledger carries no Open occurrence at all - the line
    // lowers to a bordered frame (the last geometry row), and no ring-1/2
    // formula row survives.
    let open: Vec<_> = out
        .ir
        .losses
        .iter()
        .filter(|l| l.status == rpt_core::LossStatus::Open)
        .collect();
    assert!(open.is_empty(), "unexpected Open rows: {open:?}");
    let line = out
        .ir
        .document
        .children
        .as_ref()
        .and_then(|kids| {
            kids.iter()
                .flat_map(|k| k.children.iter().flatten())
                .find(|n| n.id.as_str() == "Line1")
        })
        .expect("the line lowers to a text node");
    assert_eq!(line.kind, rpt_core::NodeKind::Text);
    assert!(
        line.style_hints
            .as_ref()
            .and_then(|s| s.border_top.as_ref())
            .is_some()
    );
}

/// The password test (D014 / WP11, §3.3): a fixture whose connection carries
/// `Password=` / `Pwd=` never leaks the secret into any serialized surface —
/// the `.rpts` JSON and the ledger (the `import-report.json` projection; no
/// other surface exists today, WP12 owns the markdown ledger).
#[test]
fn connection_secrets_never_reach_the_file_or_the_ledger() {
    use rpt_model::*;
    let mut report = crystal_fixture();
    report.database.tables = vec![Table {
        name: "ORDERS".to_string(),
        alias: "Command".to_string(),
        connection: ConnectionInfo {
            user_name: Some("Pwd=secret-user".to_string()),
            attributes: vec![
                (
                    "QE_LogonProperties".to_string(),
                    "Password=hunter2;User=sa".to_string(),
                ),
                ("Password".to_string(), "hunter2".to_string()),
            ],
            ..ConnectionInfo::default()
        },
        ..Table::default()
    }];
    let out = rpt_import_core::import_crystal(
        &report,
        &rpt_import_core::CrystalImportOptions {
            source_name: "secrets.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    );
    common::validate(&out.ir);
    let rpts = serde_json::to_string(&out.ir).expect("serializes");
    let ledger = serde_json::to_string(&out.ir.losses).expect("serializes");
    for surface in [&rpts, &ledger] {
        assert!(!surface.contains("hunter2"), "a password leaked: {surface}");
        assert!(
            !surface.contains("Password="),
            "a Password= fragment leaked: {surface}"
        );
        assert!(
            !surface.contains("Pwd="),
            "a Pwd= fragment leaked: {surface}"
        );
    }
    // The consolidated hostData row is still emitted (the connection stays
    // with the host — the redaction is not a silent drop).
    assert!(
        out.ir
            .losses
            .iter()
            .any(|e| e.catalog_id == "loss.data.connections"),
        "{:?}",
        out.ir.losses
    );
}

fn losses_of_open<'a>(
    out: &'a rpt_import_core::ImportedProject,
    catalog_id: &str,
) -> Vec<&'a rpt_core::LossEntry> {
    out.ir
        .losses
        .iter()
        .filter(|e| e.catalog_id == catalog_id && e.status == rpt_core::LossStatus::Open)
        .collect()
}

#[test]
fn corpus_pinned_files_exist() {
    for (_importer, dir, file) in CORPUS {
        assert!(Path::new(&sample_path(dir, file)).exists());
    }
}
