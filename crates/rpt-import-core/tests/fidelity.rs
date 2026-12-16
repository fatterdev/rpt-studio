mod common;

// Fidelity metric (EXECUTIVE-PLAN.md §5): `Open` occurrences per LOSS-MAP
// catalogId over the pinned corpus. The corpus is the file list below — adding
// a file is never a regression; it joins only by updating this list. All seven
// importers produce the v2 document (crystal is code-built, see the fixture
// below). D018 / CE6: `Open` is a defect, so the corpus gate requires **zero**
// `Open` rows — every construct either lowers and executes end to end or is
// `OutOfScope` for one of the four external boundaries.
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

// Corpus history (the capability WPs that closed the rows; D018 / CE6 keeps
// the record so the gate never loses its rationale).
//
// WP3 (positioned layout) closed the geometry family: every importer emits
// frames (schema "1"), so `loss.geometry.positions`, `loss.band.page-joined`
// and `loss.band.page-mixed` emit no occurrence.
// WP4 (totals) closed the aggregate family: every whole-formula aggregate
// lowers into `totals[]` (rdl `=Sum(Fields!Qty.Value)`, jrxml `TotalQty`
// calc=Sum, birt `Total.sum(dataSetRow["Qty"])`, frx `TotalQty`
// TotalType="Sum"), so `loss.total.summary` and `loss.total.definitions`
// emit no occurrence.
// WP5 (Rhai) closed the formula families: every compound / fieldless /
// print-state formula lowers to a `bindings[].expr` script that compiles on
// the engine at import time.
// WP6 closed `loss.format.patterns` (the repx XRPageInfo `TextFormatString`
// lowers into the page template and the recognized format tokens attach to
// fields) and `loss.param.defaults` (the birt literal `defaultValue` attaches
// to the field).
// WP8 closed the group families: every corpus group construct lowers into
// `repeats[].groups` (birt table group `keyExpr`, mrt/mrt-json
// `GroupHeaderBand` Condition `{Source.Column}` with the band content, repx
// `GroupFields` + GroupUnion=WithFirstDetail; crystal fixture: the group
// definition pairs to its header band).
// WP9 closed the kind rows: the jrxml Logo `<image>` and the frx `Logo`
// `PictureObject` lower to image nodes (the pinned sources carry no bytes:
// placements without data render the empty box, no row).
// WP10 closed the chart shape family. The two corpus charts are empty shells
// — the rdl `<Chart Name="QtyChart"/>` carries no type/series and the birt
// `QtyChart` extended item carries no chart model (`xmlRepresentation`); D018
// / CE6 lowers them to the explicit empty chart (`chart: {empty: true}`), a
// typed `decode.chart-empty` diagnostic names the source gap, and the runtime
// draws the bare axes with the `chart.empty` warning. The closed-shape
// lowering is exercised by the inline fixtures in tests/rdl.rs, tests/birt.rs,
// tests/jrxml.rs, tests/crystal.rs and tests/mrt.rs.
// CE2 closed the data-contract rows: every importer binds repeats to declared
// sources with a model (`dataSources[].model`, `fields[].sourceId/modelPath`),
// keeps full relation paths, namespaces columns per source, declares built-in
// parameters and usage-derived parameters as real catalog entries.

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
fn corpus_has_zero_open_rows_per_catalog() {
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

    // D018 / CE6: `Open` is a defect, never an acceptance state. Every
    // construct on the pinned corpus lowers and executes (or is OutOfScope),
    // so the map is empty. A new corpus file that emits an `Open` row fails
    // here and names the construct.
    if std::env::var("FIDELITY_PROBE").is_ok() {
        return;
    }
    assert!(
        open_per_catalog.is_empty(),
        "the pinned corpus emits Open rows (D018: coverage or error): {open_per_catalog:?}"
    );
}

/// D018 / CE6 acceptance gate: on the pinned corpus the ledger contains only
/// `OutOfScope` entries. A geometry row or a ring-1/2 formula row means a
/// capability WP is not finished; any `Open` row is a defect, not a note.
/// Decode diagnostics are typed `ImportDiagnostic`s (D018 / CE4), never
/// ledger entries.
#[test]
fn corpus_ledger_contains_only_out_of_scope_entries() {
    let check = |out: &rpt_import_core::ImportedProject, source: &str| {
        for loss in &out.ir.losses {
            assert_ne!(
                loss.status,
                rpt_core::LossStatus::Open,
                "{source}: Open row {} on the pinned corpus (D018: coverage or error)",
                loss.catalog_id
            );
            assert!(
                !loss.catalog_id.starts_with("loss.geometry."),
                "{source}: geometry row {} survives the corpus gate",
                loss.catalog_id
            );
            assert!(
                loss.status == rpt_core::LossStatus::OutOfScope,
                "{source}: ledger entry {} carries status {:?}",
                loss.catalog_id,
                loss.status
            );
        }
    };

    for (importer, dir, file) in CORPUS {
        let out = import_pinned(importer, dir, file);
        check(&out, &format!("{importer}/{file}"));
    }

    let crystal = rpt_import_core::import_crystal(
        &crystal_fixture(),
        &rpt_import_core::CrystalImportOptions {
            source_name: "fidelity-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    )
    .expect("the fidelity fixture imports");
    check(&crystal, "crystal fixture");
}

// ── WP13 gate (D014 / EXECUTIVE-PLAN §5) ─────────────────────────────────
// The program gate, machine-checked against docs/LOSS-MAP.md §3 (the catalog
// is the single source of truth):
//  1. no construct in a list without a catalog row — every `loss.*` id used in
//     any table of the document is a §3 row, every closure cell classifies,
//     every `OutOfScope` cell cites one of the four closed reasons;
//  2. on the pinned corpus every capability row emits zero `Open` occurrences
//     (D018 / CE6: `Open` is a defect, never a note). The metric counts are
//     pinned exactly, and a row for a function the corpus does not exercise is
//     never counted covered by absence alone: `decode`/`open` rows stay in the
//     denominator.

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
    /// A `decode` cell: not a closure under D018. Classified only so the exact
    /// gate can fail it (`decode_rows` must be 0).
    Decode,
    /// frame/total/rhai/style/format/template/param/groups/kind/flow/data/import
    /// (+ the WP1/WP12 meta rows): the capability executes the construct.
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
        // D018 / CE4: `decode` is not a closure — the seven decode rows are
        // capability rows (`import`/`style`); a `decode` cell fails the exact
        // gate instead of passing as a diagnostic state.
        "decode" => Closure::Decode,
        "frame" | "total" | "rhai" | "style" | "format" | "template" | "param" | "group"
        | "groups" | "kind" | "flow" | "data" | "import" | "WP1" => Closure::Capability,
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
/// zero (D018 / CE6). The metric is pinned too: 68 catalog rows − 3
/// `OutOfScope` = 65 denominator; 65 closed (CE2 closed the five data-contract
/// rows, CE3 the variables/group/kind rows, CE4 the seven decode rows as
/// capability rows, CE6 the chart empty shells as the explicit empty chart);
/// 0 decode cells; 0 unclaimed; 0 documented notes. Any corpus or catalog
/// change that moves these numbers updates the gate, LOSS-MAP §21 and the
/// README numerator in the same commit.
#[test]
fn catalog_coverage_gate_is_exact_on_the_pinned_corpus() {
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
    )
    .expect("the fidelity fixture imports");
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
                let seen = open_per_catalog.get(id).copied().unwrap_or(0);
                assert_eq!(
                    seen, 0,
                    "WP13 gate: capability row {id} emits {seen} Open occurrence(s) \
                     on the pinned corpus (D018 requires zero)"
                );
                closed += 1;
            }
        }
    }

    println!(
        "WP13 metric: catalog {} | closed {} | denominator {} | outOfScope {} | \
         decode {} | unclaimed {}",
        kinds.len(),
        closed,
        denominator,
        out_of_scope_rows,
        decode_rows,
        unclaimed_rows
    );

    assert_eq!(out_of_scope_rows, 3, "OutOfScope rows");
    assert_eq!(
        denominator, 65,
        "denominator = 68 catalog rows - 3 OutOfScope"
    );
    assert_eq!(closed, 65, "closed rows (the numerator)");
    assert_eq!(decode_rows, 0, "decode closure cells");
    assert_eq!(unclaimed_rows, 0, "open rows");
    assert!(
        open_per_catalog.is_empty(),
        "the pinned corpus emits Open rows: {open_per_catalog:?}"
    );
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

// The crystal fixture's ledger history: WP5 closed the print-state row (the
// detail `Print Date` special field lowers to a `print_date()` script
// binding), WP7 closed `loss.cond.suppress` (the `Suppressed1` suppress
// formula lowers to the `visibilities[]` guard, truthy → hidden), WP8 closed
// the group rows (the group definition pairs to its header band and lowers
// into `repeats[].groups`), WP9 closed the kind rows (`Title1` lowers to
// `runs[]`, `Picture1`'s OLE payload joins `assets[]`), and WP12 closed the
// last geometry row (`Line1` lowers to a bordered frame). The fixture ledger
// therefore carries no `Open` occurrence at all.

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
                        // PR3 (docs/FORMAT.md §Layout behavior tokens): the
                        // four layout tokens lower into the closed style struct
                        // — rotation, grow-to-fit, drop shadow, corner radius.
                        ReportObject {
                            name: "Rotated1".to_string(),
                            bounds: rpt_model::Rect {
                                left: rpt_model::Twips(0),
                                top: rpt_model::Twips(600),
                                width: rpt_model::Twips(360),
                                height: rpt_model::Twips(1200),
                            },
                            kind: ReportObjectKind::Text(TextObject {
                                paragraphs: vec![Paragraph {
                                    runs: vec![TextRun {
                                        text: "side".to_string(),
                                        ..TextRun::default()
                                    }],
                                    ..Paragraph::default()
                                }],
                                ..TextObject::default()
                            }),
                            format: ObjectFormat {
                                text_rotation: TextRotationAngle::Rotate90,
                                ..ObjectFormat::default()
                            },
                            ..ReportObject::default()
                        },
                        ReportObject {
                            name: "Grow1".to_string(),
                            bounds: rpt_model::Rect {
                                left: rpt_model::Twips(0),
                                top: rpt_model::Twips(1800),
                                width: rpt_model::Twips(5000),
                                height: rpt_model::Twips(600),
                            },
                            kind: ReportObjectKind::Field(Box::new(FieldObject {
                                data_source: "{Command.name}".to_string(),
                                ref_kind: FieldRefKind::DatabaseField,
                                value_type: FieldValueType::String,
                                font_color: FontColor::default(),
                                ..FieldObject::default()
                            })),
                            format: ObjectFormat {
                                can_grow: true,
                                ..ObjectFormat::default()
                            },
                            ..ReportObject::default()
                        },
                        ReportObject {
                            name: "Shadow1".to_string(),
                            bounds: rpt_model::Rect {
                                left: rpt_model::Twips(0),
                                top: rpt_model::Twips(2400),
                                width: rpt_model::Twips(5000),
                                height: rpt_model::Twips(400),
                            },
                            kind: ReportObjectKind::Text(TextObject {
                                paragraphs: vec![Paragraph {
                                    runs: vec![TextRun {
                                        text: "shadow".to_string(),
                                        ..TextRun::default()
                                    }],
                                    ..Paragraph::default()
                                }],
                                ..TextObject::default()
                            }),
                            border: Border {
                                has_drop_shadow: true,
                                ..Border::default()
                            },
                            ..ReportObject::default()
                        },
                        ReportObject {
                            name: "Box1".to_string(),
                            bounds: rpt_model::Rect {
                                left: rpt_model::Twips(0),
                                top: rpt_model::Twips(2800),
                                width: rpt_model::Twips(5000),
                                height: rpt_model::Twips(2000),
                            },
                            kind: ReportObjectKind::Box(BoxShape {
                                corner_ellipse_width: Twips(375),
                                corner_ellipse_height: Twips(375),
                                ..BoxShape::default()
                            }),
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
fn crystal_fixture_has_zero_open_rows() {
    let out = rpt_import_core::import_crystal(
        &crystal_fixture(),
        &rpt_import_core::CrystalImportOptions {
            source_name: "fidelity-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    )
    .expect("the fidelity fixture imports");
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
    assert!(
        open_per_catalog.is_empty(),
        "the crystal fixture emits Open rows (D018: coverage or error): {open_per_catalog:?}"
    );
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
        image.image.as_ref().unwrap().source.as_deref().unwrap(),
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

    // PR3 (docs/FORMAT.md §Layout behavior tokens): the four tokens execute
    // end to end — rotation, grow-to-fit, drop shadow and the rounded box all
    // ride the closed style struct, no row.
    let nodes = common::nodes(&out.ir);
    let rotated = nodes
        .iter()
        .find(|n| n.id.as_str() == "Rotated1")
        .expect("the rotated text lowers");
    assert_eq!(
        rotated
            .style_hints
            .as_ref()
            .and_then(|style| style.text_rotation),
        Some(90)
    );
    let grow = nodes
        .iter()
        .find(|n| n.id.as_str() == "Grow1")
        .expect("the growable field lowers");
    assert_eq!(
        grow.style_hints.as_ref().and_then(|style| style.can_grow),
        Some(true)
    );
    let shadow = nodes
        .iter()
        .find(|n| n.id.as_str() == "Shadow1")
        .expect("the shadowed text lowers");
    assert_eq!(
        shadow
            .style_hints
            .as_ref()
            .and_then(|style| style.drop_shadow),
        Some(true)
    );
    let boxed = nodes
        .iter()
        .find(|n| n.id.as_str() == "Box1")
        .expect("the rounded box lowers");
    assert_eq!(
        boxed
            .style_hints
            .as_ref()
            .and_then(|style| style.corner_radius),
        Some(6.6)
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
    )
    .expect("the secrets fixture imports");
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
