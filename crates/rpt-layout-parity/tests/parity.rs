use rpt_layout_parity::{
    CompareOptions, DefectCounts, LayoutDoc, LayoutOp, LayoutPage, compare, from_studio,
    import_and_pack, original_layout, run_report, studio_layout_from_sealed, summarize,
};
use rpt_runtime_core::{LayoutSnapshot, SnapshotOp, SnapshotPage};

fn text(text: &str, x: f64, baseline: f64) -> LayoutOp {
    LayoutOp::Text {
        text: text.to_string(),
        x,
        y: baseline - 3.0,
        width: 20.0,
        height: 4.0,
        anchor_x: x,
        baseline_y: baseline,
        font_family: "Arial".to_string(),
        font_size: 10.0,
        bold: false,
        italic: false,
        color: "#000000".to_string(),
        rotation: 0.0,
    }
}

fn doc(ops: Vec<LayoutOp>) -> LayoutDoc {
    LayoutDoc {
        page_width_mm: 210.0,
        page_height_mm: 297.0,
        pages: vec![LayoutPage {
            width_mm: 210.0,
            height_mm: 297.0,
            ops,
        }],
    }
}

#[test]
fn identical_layouts_are_parity() {
    let ops = vec![
        text("Invoice", 20.0, 30.0),
        LayoutOp::Rect {
            x: 10.0,
            y: 40.0,
            width: 50.0,
            height: 10.0,
            fill: Some("#eeeeee".to_string()),
            stroke: None,
        },
        LayoutOp::Line {
            x1: 10.0,
            y1: 60.0,
            x2: 100.0,
            y2: 60.0,
            width: 0.2,
            color: "#000000".to_string(),
        },
    ];
    let comparison = compare(&doc(ops.clone()), &doc(ops), &CompareOptions::default());
    assert_eq!(comparison.verdict, "parity");
    assert_eq!(comparison.score, 1.0);
    assert_eq!(comparison.issue_count, 0);
}

#[test]
fn moved_text_reports_delta() {
    let original = doc(vec![text("Total", 20.0, 30.0)]);
    let converted = doc(vec![text("Total", 32.0, 30.0)]);
    let comparison = compare(&original, &converted, &CompareOptions::default());
    assert_eq!(comparison.metrics.moved_texts, 1);
    assert_eq!(comparison.metrics.missing_texts, 0);
    assert_eq!(comparison.verdict, "divergent");
    let moved = comparison
        .issues
        .iter()
        .find_map(|issue| match issue {
            rpt_layout_parity::ParityIssue::MovedText { dx_mm, .. } => Some(*dx_mm),
            _ => None,
        })
        .expect("moved issue");
    assert!((moved + 12.0).abs() < 0.01, "dx = {moved}");
}

#[test]
fn missing_text_and_geometry_are_counted() {
    let original = doc(vec![
        text("Hello", 20.0, 30.0),
        LayoutOp::Rect {
            x: 10.0,
            y: 40.0,
            width: 20.0,
            height: 10.0,
            fill: Some("#ffffff".to_string()),
            stroke: None,
        },
    ]);
    let converted = doc(vec![]);
    let comparison = compare(&original, &converted, &CompareOptions::default());
    assert_eq!(comparison.metrics.missing_texts, 1);
    assert_eq!(comparison.metrics.missing_geometry, 1);
    assert_eq!(comparison.verdict, "divergent");
}

#[test]
fn line_segments_match_by_endpoints_even_when_bbox_is_flat() {
    let line = LayoutOp::Line {
        x1: 10.0,
        y1: 60.0,
        x2: 100.0,
        y2: 60.0,
        width: 0.2,
        color: "#000000".to_string(),
    };
    // Reversed endpoint order is the same segment.
    let reversed = LayoutOp::Line {
        x1: 100.0,
        y1: 60.0,
        x2: 10.0,
        y2: 60.0,
        width: 0.2,
        color: "#000000".to_string(),
    };
    let comparison = compare(
        &doc(vec![line]),
        &doc(vec![reversed]),
        &CompareOptions::default(),
    );
    assert_eq!(comparison.metrics.matched_geometry, 1);
    assert_eq!(comparison.metrics.missing_geometry, 0);
    assert_eq!(comparison.metrics.extra_geometry, 0);
    assert_eq!(comparison.verdict, "parity");
}

#[test]
fn from_studio_coalesces_word_runs_into_one_line() {
    let snapshot = LayoutSnapshot {
        page_width_mm: 210.0,
        page_height_mm: 297.0,
        pages: vec![SnapshotPage {
            number: 1,
            width_mm: 210.0,
            height_mm: 297.0,
            ops: vec![
                SnapshotOp::Text {
                    x: 20.0,
                    y: 27.0,
                    width: 10.0,
                    height: 4.0,
                    baseline: 30.0,
                    text: "Hello".to_string(),
                    font_family: "Helvetica".to_string(),
                    font_size: 10.0,
                    bold: false,
                    italic: false,
                    color: "#000000".to_string(),
                    rotation: 0.0,
                    letter_spacing: 0.0,
                },
                SnapshotOp::Text {
                    x: 31.0,
                    y: 27.0,
                    width: 12.0,
                    height: 4.0,
                    baseline: 30.0,
                    text: "world".to_string(),
                    font_family: "Helvetica".to_string(),
                    font_size: 10.0,
                    bold: false,
                    italic: false,
                    color: "#000000".to_string(),
                    rotation: 0.0,
                    letter_spacing: 0.0,
                },
            ],
        }],
        warnings: Vec::new(),
        errors: Vec::new(),
    };
    let doc = from_studio(&snapshot);
    assert_eq!(doc.pages[0].ops.len(), 1);
    match &doc.pages[0].ops[0] {
        LayoutOp::Text {
            text,
            anchor_x,
            baseline_y,
            ..
        } => {
            assert_eq!(text, "Hello world");
            assert!((anchor_x - 20.0).abs() < 0.001);
            assert!((baseline_y - 30.0).abs() < 0.001);
        }
        other => panic!("expected text, got {other:?}"),
    }
}

fn narrow_text(text: &str, x: f64, width: f64) -> LayoutOp {
    LayoutOp::Text {
        text: text.to_string(),
        x,
        y: 37.0,
        width,
        height: 4.0,
        anchor_x: x,
        baseline_y: 40.0,
        font_family: "Arial".to_string(),
        font_size: 10.0,
        bold: false,
        italic: false,
        color: "#000000".to_string(),
        rotation: 0.0,
    }
}

#[test]
fn quality_defects_counts_out_of_page_and_overlaps() {
    // The original overlaps by 1 mm; the converted shifts one label by 1 mm
    // (inside the position tolerance) and removes the overlap: same content,
    // fewer quality defects -> `better`.
    let original = doc(vec![
        narrow_text("A", 20.0, 5.0),
        narrow_text("B", 21.0, 5.0),
        text("Out", 205.0, 60.0),
    ]);
    let converted = doc(vec![
        narrow_text("A", 20.0, 5.0),
        narrow_text("B", 26.0, 5.0),
        text("Out", 205.0, 60.0),
    ]);
    let options = CompareOptions {
        position_tolerance_mm: 6.0,
        ..CompareOptions::default()
    };
    let comparison = compare(&original, &converted, &options);
    assert!(comparison.original_defects.out_of_page >= 1);
    assert!(comparison.original_defects.text_overlaps >= 1);
    assert!(comparison.converted_defects.out_of_page >= 1);
    assert_eq!(comparison.converted_defects.text_overlaps, 0);
    assert_eq!(comparison.metrics.missing_texts, 0);
    assert_eq!(comparison.verdict, "better");
}

#[test]
fn sample_report_roundtrip_and_layout_parity() {
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/crystal/report.rpt");
    if !sample.exists() {
        eprintln!("samples/crystal/report.rpt is absent (gitignored); skipping");
        return;
    }
    let bytes = std::fs::read(&sample).expect("read sample");
    let (ir, manifest, sealed) = import_and_pack(&bytes, "report.rpt").expect("import and pack");
    assert!(rpt_core::container::probe(&sealed));
    assert!(manifest.contains("\"schemaVersion\": \"2\""));
    assert!(
        !ir.losses
            .iter()
            .any(|loss| loss.status == rpt_core::LossStatus::Open)
    );
    let converted = studio_layout_from_sealed(&sealed).expect("converted layout");
    let original = original_layout(&sample).expect("original layout");
    assert!(!original.pages.is_empty());
    assert!(!converted.pages.is_empty());
    let comparison = compare(&original, &converted, &CompareOptions::default());
    assert!(
        comparison.score >= 0.98,
        "sample parity score {} ({:?})",
        comparison.score,
        comparison.issues
    );
    assert!(
        matches!(comparison.verdict.as_str(), "parity" | "better" | "close"),
        "verdict {}",
        comparison.verdict
    );
    let report = run_report(&sample, &CompareOptions::default());
    assert_eq!(report.status, "ok");
    assert_eq!(report.open_losses, 0);
    assert!(report.rptz_bytes > 0);
    let summary = summarize(&[report]);
    assert_eq!(summary.ok, 1);
    let _ = DefectCounts::default();
}

#[test]
fn corpus_env_runs_when_configured() {
    let Ok(dir) = std::env::var("RPT_STUDIO_LAYOUT_CORPUS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read corpus dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .rpt files in {}", dir.display());
    let options = CompareOptions::default();
    let reports: Vec<_> = files
        .iter()
        .map(|path| run_report(path, &options))
        .collect();
    let summary = summarize(&reports);
    eprintln!("corpus summary: {summary:?}");
    assert!(summary.ok > 0, "no report imported and laid out");
    // Source-invalid files (not OLE2 `.rpt`, empty-body reports) are recorded
    // as import/original failures and do not abort the corpus; a converted
    // report that fails to render is a real regression and fails the test.
    let render_failures: Vec<_> = reports
        .iter()
        .filter(|report| report.status == "render_failed")
        .map(|report| format!("{}: {:?}", report.file, report.error))
        .collect();
    assert!(
        render_failures.is_empty(),
        "converted report render failures: {}",
        render_failures.join("; ")
    );
    let skipped: Vec<_> = reports
        .iter()
        .filter(|report| report.status != "ok")
        .map(|report| format!("{} ({})", report.file, report.status))
        .collect();
    if !skipped.is_empty() {
        eprintln!("source-invalid / not convertible: {}", skipped.join("; "));
    }
}
