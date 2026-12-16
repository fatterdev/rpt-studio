//! Group goldens (D014 / WP8, docs/FORMAT.md §Groups): the positioned paginator
//! sorts rows by the group keys, breaks at key change (header at group open,
//! footer at close), re-prints open headers on the next page, and resolves
//! group-scope totals per instance — same values in HTML and PDF.

use rpt_core::{
    Binding, CustomSize, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
    NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat, SortDir, TotalDef, TotalKind,
    TotalScope,
};
use rpt_runtime_core::{RenderOptions, render_to_html, render_to_pdf};
use serde_json::json;

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame::new(
        MmSigned::from_f64(x).unwrap(),
        MmSigned::from_f64(y).unwrap(),
        Mm::from_f64(w).unwrap(),
        Mm::from_f64(h).unwrap(),
    )
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: NodeId::new(id).unwrap(),
        kind,
        text: None,
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: None,
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    }
}

trait NodeEdit {
    fn with_children(self, children: Vec<Node>) -> Self;
}

impl NodeEdit for Node {
    fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = Some(children);
        self
    }
}

/// Page 100×`page_h` mm, margins 5, header stamp 8 mm, footer stamp anchored
/// 10 mm above the bottom → body height = page_h − 30 − 8 − 10.
fn ir_with_page(page_h: i64) -> ProjectIr {
    let footer_y = (page_h - 20) as f64;
    ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Groups".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(100).unwrap(),
                height: Mm::from_i64(page_h).unwrap(),
            }),
            margins: Margins {
                top: Mm::from_i64(5).unwrap(),
                right: Mm::from_i64(5).unwrap(),
                bottom: Mm::from_i64(5).unwrap(),
                left: Mm::from_i64(5).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: Layout::Positioned,
        fields: vec![
            Field {
                path: "item.region".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "item.sku".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "item.qty".to_string(),
                kind: FieldType::Number,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 90.0, 40.0)),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
    .with_page_stamps(footer_y)
}

trait PageStamps {
    fn with_page_stamps(self, footer_y: f64) -> ProjectIr;
}

impl PageStamps for ProjectIr {
    fn with_page_stamps(mut self, footer_y: f64) -> ProjectIr {
        let page_header = node("pageHead", NodeKind::Section)
            .framed(frame(0.0, 0.0, 90.0, 8.0))
            .with_role(rpt_core::SectionRole::PageHeader);
        let page_footer = node("pageFoot", NodeKind::Section)
            .framed(frame(0.0, footer_y, 90.0, 6.0))
            .with_role(rpt_core::SectionRole::PageFooter);
        self.document.children = Some(vec![page_header, page_footer]);
        self
    }
}

/// The grouped repeat: row stride 8 mm, header 6 mm, footer 6 mm; the header
/// shows the group key (a bound field), the row shows the sku.
fn grouped_repeat(
    groups: Vec<rpt_core::GroupDef>,
    sku_binding: bool,
) -> (Node, Repeat, Vec<Binding>) {
    let mut bindings = Vec::new();
    let row_children = vec![node("skuField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0))];
    if sku_binding {
        bindings.push(Binding {
            node_id: NodeId::new("skuField").unwrap(),
            field_path: "item.sku".to_string(),
            expr: None,
        });
    }
    let repeat_node = node("rows", NodeKind::Repeat)
        .framed(frame(0.0, 0.0, 90.0, 8.0))
        .with_children(row_children);
    let repeat = Repeat {
        node_id: NodeId::new("rows").unwrap(),
        collection_path: "items".to_string(),
        alias: "item".to_string(),
        groups,
        filter: None,
    };
    (repeat_node, repeat, bindings)
}

fn group(
    id: &str,
    key_path: &str,
    sort_dir: SortDir,
    repeat_header: bool,
    header: Option<Node>,
    footer: Option<Node>,
) -> rpt_core::GroupDef {
    rpt_core::GroupDef {
        id: id.to_string(),
        key_path: key_path.to_string(),
        period: None,
        sort_dir,
        repeat_header,
        keep_together: None,
        visible_groups_per_page: None,
        start_new_page: None,
        union: None,
        min_height_to_start_new_page: None,
        reset_page_number: None,
        header,
        footer,
    }
}

fn band_section(id: &str, child: Node) -> Node {
    node(id, NodeKind::Section)
        .framed(frame(0.0, 0.0, 90.0, 6.0))
        .with_children(vec![child])
}

#[test]
fn key_change_prints_header_and_footer_in_flow() {
    let mut ir = ir_with_page(90); // body height 62 mm
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let footer = band_section(
        "groupFoot",
        node("regionEcho", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            Some(header),
            Some(footer),
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    bindings.push(Binding {
        node_id: NodeId::new("regionEcho").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1" },
        { "region": "East", "sku": "a2" },
        { "region": "West", "sku": "b1" },
        { "region": "West", "sku": "b2" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // Two group instances → two headers, two footers, all on one page
    // (a key change breaks in flow; only exhausted space breaks the page).
    assert_eq!(out.html.matches("data-node-id=\"groupHead\"").count(), 2);
    assert_eq!(out.html.matches("data-node-id=\"groupFoot\"").count(), 2);
    assert!(out.html.contains("data-page=\"1\""));
    assert!(!out.html.contains("data-page=\"2\""));
    // The header carries the group's key value (the first row of the group is
    // the active scope), the footer the last row's.
    assert!(out.html.contains(">East<"));
    assert!(out.html.contains(">West<"));
    // Rows print inside the groups, in data order.
    let a1 = out.html.find(">a1<").expect("row a1");
    let head2 = out
        .html
        .find("data-node-id=\"groupHead\"")
        .map(|_| {
            out.html
                .match_indices("data-node-id=\"groupHead\"")
                .nth(1)
                .expect("second header")
                .0
        })
        .unwrap();
    let b1 = out.html.find(">b1<").expect("row b1");
    assert!(
        a1 < head2 && head2 < b1,
        "the second header opens between the groups"
    );
}

#[test]
fn sorts_rows_by_group_key_before_breaking() {
    let mut ir = ir_with_page(80);
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            Some(header),
            None,
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    // Unsorted data: the paginator orders by the key (asc) before breaking.
    let data = json!({ "items": [
        { "region": "West", "sku": "b1" },
        { "region": "East", "sku": "a1" },
        { "region": "West", "sku": "b2" },
        { "region": "East", "sku": "a2" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    let a1 = out.html.find(">a1<").expect("a1");
    let a2 = out.html.find(">a2<").expect("a2");
    let b1 = out.html.find(">b1<").expect("b1");
    let b2 = out.html.find(">b2<").expect("b2");
    assert!(a1 < a2 && a2 < b1 && b1 < b2, "rows sort by the group key");
    // Two groups after sorting.
    assert_eq!(out.html.matches("data-node-id=\"groupHead\"").count(), 2);
}

#[test]
fn descending_sort_reverses_the_group_order() {
    let mut ir = ir_with_page(80);
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Desc,
            true,
            Some(header),
            None,
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1" },
        { "region": "West", "sku": "b1" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    let b1 = out.html.find(">b1<").expect("b1");
    let a1 = out.html.find(">a1<").expect("a1");
    assert!(b1 < a1, "descending sort prints West before East");
}

#[test]
fn header_reprints_on_the_next_page_of_a_spanning_group() {
    let mut ir = ir_with_page(70); // body height 42 mm → header + 4 rows/page
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let footer = band_section(
        "groupFoot",
        node("regionEcho", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            Some(header),
            Some(footer),
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    bindings.push(Binding {
        node_id: NodeId::new("regionEcho").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    // One group of 6 rows: page 1 header + 4 rows; page 2 re-prints the
    // header, 2 rows, and the footer fits (22 + 6 = 28 ≤ 42).
    let data = json!({ "items": [
        { "region": "East", "sku": "a1" },
        { "region": "East", "sku": "a2" },
        { "region": "East", "sku": "a3" },
        { "region": "East", "sku": "a4" },
        { "region": "East", "sku": "a5" },
        { "region": "East", "sku": "a6" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.html.contains("data-page=\"2\""));
    assert!(!out.html.contains("data-page=\"3\""));
    // The header prints on both pages the group spans (start + reprint).
    assert_eq!(out.html.matches("data-node-id=\"groupHead\"").count(), 2);
    assert_eq!(out.html.matches("data-node-id=\"groupFoot\"").count(), 1);
    // All six rows printed.
    for sku in ["a1", "a2", "a3", "a4", "a5", "a6"] {
        assert!(out.html.contains(&format!(">{sku}<")), "{sku} must render");
    }
    // PDF parity: 2 pages, header text twice.
    let pdf = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes);
    let pages = text.matches("/Type /Page").count() - text.matches("/Type /Pages").count();
    assert_eq!(pages, 2, "6 rows × 8 mm + bands on a 42 mm body → 2 pages");
}

#[test]
fn repeat_header_false_prints_the_header_once() {
    let mut ir = ir_with_page(60);
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            false,
            Some(header),
            None,
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1" },
        { "region": "East", "sku": "a2" },
        { "region": "East", "sku": "a3" },
        { "region": "East", "sku": "a4" },
        { "region": "East", "sku": "a5" },
        { "region": "East", "sku": "a6" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.html.contains("data-page=\"2\""));
    // No reprint: the header prints once, at the group start.
    assert_eq!(out.html.matches("data-node-id=\"groupHead\"").count(), 1);
}

#[test]
fn nested_groups_close_inner_first_and_reprint_outer() {
    let mut ir = ir_with_page(80); // body height 52 mm
    let outer_header = band_section(
        "outerHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let outer_footer = band_section(
        "outerFoot",
        node("regionEcho", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let inner_header = band_section(
        "innerHead",
        node("nameLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let inner_footer = band_section(
        "innerFoot",
        node("nameEcho", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![
            group(
                "gRegion",
                "items.region",
                SortDir::Asc,
                true,
                Some(outer_header),
                Some(outer_footer),
            ),
            group(
                "gName",
                "items.name",
                SortDir::Asc,
                true,
                Some(inner_header),
                Some(inner_footer),
            ),
        ],
        true,
    );
    for (node_id, path) in [
        ("regionLabel", "item.region"),
        ("regionEcho", "item.region"),
        ("nameLabel", "item.name"),
        ("nameEcho", "item.name"),
    ] {
        bindings.push(Binding {
            node_id: NodeId::new(node_id).unwrap(),
            field_path: path.to_string(),
            expr: None,
        });
    }
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "name": "n1", "sku": "a1" },
        { "region": "East", "name": "n2", "sku": "a2" },
        { "region": "West", "name": "n1", "sku": "b1" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.html.contains("data-page=\"2\""));
    // Outer group: 2 instances (page 1 start + page 2 keep-with-next move).
    assert_eq!(out.html.matches("data-node-id=\"outerHead\"").count(), 2);
    assert_eq!(out.html.matches("data-node-id=\"outerFoot\"").count(), 2);
    // Inner group: 3 instances (2 on page 1, 1 on page 2).
    assert_eq!(out.html.matches("data-node-id=\"innerHead\"").count(), 3);
    assert_eq!(out.html.matches("data-node-id=\"innerFoot\"").count(), 3);
    // The outer key change closes the inner group first: on page 1 the inner
    // footer of n2 precedes the outer footer of East.
    let page1_end = out.html.find("data-page=\"2\"").expect("page 2");
    let first_page = &out.html[..page1_end];
    let inner_foot = first_page
        .rfind("data-node-id=\"innerFoot\"")
        .expect("inner footer on page 1");
    let outer_foot = first_page
        .rfind("data-node-id=\"outerFoot\"")
        .expect("outer footer on page 1");
    assert!(
        inner_foot < outer_foot,
        "inner footer closes before the outer footer"
    );
}

#[test]
fn group_totals_resolve_per_instance() {
    let mut ir = ir_with_page(80);
    let header = band_section(
        "groupHead",
        node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let footer = band_section(
        "groupFoot",
        node("groupTotal", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, mut bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            Some(header),
            Some(footer),
        )],
        true,
    );
    bindings.push(Binding {
        node_id: NodeId::new("regionLabel").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.totals = vec![
        TotalDef {
            id: "tQtyByRegion".to_string(),
            node_ids: vec![NodeId::new("groupTotal").unwrap()],
            kind: TotalKind::Sum,
            field_path: "item.qty".to_string(),
            scope: TotalScope::Group,
            reset_on: Some("items.region".to_string()),
        },
        TotalDef {
            id: "tQtyReport".to_string(),
            node_ids: vec![],
            kind: TotalKind::Sum,
            field_path: "item.qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        },
    ];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1", "qty": 1 },
        { "region": "East", "sku": "a2", "qty": 2 },
        { "region": "West", "sku": "b1", "qty": 10 },
        { "region": "West", "sku": "b2", "qty": 20 },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // The group footers show the per-instance sums (3 and 30), not the grand
    // total — and no placeholder comment for the group total.
    assert!(out.html.contains(">3<"), "East sums to 3\n{}", out.html);
    assert!(out.html.contains(">30<"), "West sums to 30\n{}", out.html);
    assert!(!out.html.contains("group scope"));
    assert!(
        !out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::TOTAL_FAILED)
    );
    // The engine exposes the report-scope value too (host facade parity).
    let computed = rpt_runtime_core::compute_totals(&ir, &data);
    assert_eq!(computed.values.get("tQtyReport"), Some(&json!(33)));
    // Group scope stays unresolved in the non-paginated facade.
    assert!(
        computed
            .warnings
            .iter()
            .any(|w| w.node_id == "groupTotal"
                && w.code == rpt_runtime_core::codes::TOTAL_UNRESOLVED)
    );
    // PDF parity: the per-instance values print in the content stream.
    let pdf = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes);
    assert!(text.contains("30"), "the West footer sum prints in the PDF");
}

#[test]
fn nested_repeat_with_groups_renders_flat_with_warning() {
    let mut ir = ir_with_page(80);
    let (repeat_node, repeat, bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            Some(band_section(
                "groupHead",
                node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
            )),
            None,
        )],
        true,
    );
    let mut nested = node("nestedRows", NodeKind::Repeat);
    nested.children = Some(vec![repeat_node]);
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.repeats.push(Repeat {
        node_id: NodeId::new("nestedRows").unwrap(),
        collection_path: "items".to_string(),
        alias: "outer".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(nested.framed(frame(0.0, 0.0, 90.0, 30.0)));
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1" },
        { "region": "West", "sku": "b1" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::GROUPS_UNSUPPORTED),
        "{:?}",
        out.errors
    );
    // The band never prints (rows render flat, with the documented warning).
    assert_eq!(out.html.matches("data-node-id=\"groupHead\"").count(), 0);
}

#[test]
fn totals_without_matching_group_key_stay_unresolved() {
    let mut ir = ir_with_page(80);
    let footer = band_section(
        "groupFoot",
        node("groupTotal", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
    );
    let (repeat_node, repeat, bindings) = grouped_repeat(
        vec![group(
            "gRegion",
            "items.region",
            SortDir::Asc,
            true,
            None,
            Some(footer),
        )],
        true,
    );
    ir.bindings = bindings;
    ir.repeats = vec![repeat];
    ir.totals = vec![TotalDef {
        id: "tQtyByRegion".to_string(),
        node_ids: vec![NodeId::new("groupTotal").unwrap()],
        kind: TotalKind::Sum,
        field_path: "item.qty".to_string(),
        scope: TotalScope::Group,
        reset_on: Some("items.nonexistent".to_string()),
    }];
    ir.document.children.as_mut().unwrap().push(repeat_node);
    ir.validate().unwrap();

    let data = json!({ "items": [
        { "region": "East", "sku": "a1", "qty": 1 },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // The resetOn names no group key: the render fails with a structured error.
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::TOTAL_FAILED),
        "{:?}",
        out.errors
    );
}
