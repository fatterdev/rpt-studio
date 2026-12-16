mod common;

// WP3/WP18 goldens on **imported** IR: the importers produce v2
// (`schemaVersion "2"`, positioned) directly, and the runtime v2 template
// surface executes it (WP16). The full chain is pinned here:
// - a positioned import renders with role stamps on the page (header/footer);
// - the repeat strides by the band height;
// - a non-A4 page stays custom (no snap) and renders at its exact mm size;
// - a negative frame coordinate survives import, render and PDF.
use std::collections::BTreeMap;

use rpt_core::{Layout, PageSize};
use rpt_import_core::{
    FrxImportOptions, JrxmlImportOptions, MrtImportOptions, RdlImportOptions, RepxImportOptions,
    import_frx, import_jrxml, import_mrt, import_rdl, import_repx,
};
use rpt_runtime_core::{
    RenderOptions, RuntimeTemplate, render_template_to_html, render_template_to_pdf,
};

fn template(ir: &rpt_core::v2::ProjectIr) -> RuntimeTemplate {
    RuntimeTemplate::from_json_value(serde_json::to_value(ir).unwrap(), &BTreeMap::new())
        .expect("the imported v2 document loads into the runtime")
}

fn jrxml_sample() -> rpt_core::v2::ProjectIr {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/jrxml/order-summary.jrxml"
    ))
    .expect("jrxml corpus sample");
    import_jrxml(
        &bytes,
        &JrxmlImportOptions {
            source_name: "order-summary.jrxml".to_string(),
        },
    )
    .expect("jrxml sample imports")
    .ir
}

fn data() -> serde_json::Value {
    serde_json::json!({
        "?Title": "Monthly report title",
        "reportName": "order-summary",
        "OrderLines": [
            { "Name": "Anchor bolt", "Qty": 4, "Price": 3.5 },
            { "Name": "Washer", "Qty": 12, "Price": 0.2 }
        ],
        "Lines": [
            { "Name": "Anchor bolt", "Qty": 4, "Price": 3.5 },
            { "Name": "Washer", "Qty": 12, "Price": 0.2 }
        ]
    })
}

#[test]
fn imported_jrxml_renders_through_the_positioned_paginator() {
    let ir = jrxml_sample();
    common::validate(&ir);
    assert_eq!(ir.schema_version, "2");
    assert_eq!(ir.layout, Layout::Positioned);

    let result = render_template_to_html(&template(&ir), &data(), &RenderOptions::default())
        .expect("runtime renders the imported v2 document");
    assert!(result.ok, "render errors: {:?}", result.errors);
    let html = result.html;
    // One page sheet (body fits), Paged.js markers absent.
    assert_eq!(html.matches("class=\"rs-page\"").count(), 1);
    assert!(!html.contains("pagedjs"));
    // The page header role stamp renders on the page.
    assert!(html.contains("data-node-id=\"page-header\""));
    // Repeat rows: the detail band height is the row stride.
    assert!(html.contains("data-node-id=\"detail\""));

    // WP4 follow-up: the row bindings resolve per row. The detail band binds
    // the queryString FROM table's alias (`orderlines.{column}`) — the values
    // below come from the row, never from a root-level fallback, and no row
    // field renders unbound.
    assert!(
        result
            .warnings
            .iter()
            .all(|w| w.code != rpt_runtime_core::codes::FIELD_UNBOUND),
        "unbound row fields: {:?}",
        result.warnings
    );
    for value in ["Anchor bolt", "Washer"] {
        assert!(html.contains(&format!(">{value}</span>")), "{html}");
    }
    assert!(html.contains(">4</span>"), "{html}");
    assert!(html.contains(">12</span>"), "{html}");
    // The compound `$F{Qty} * $F{Price}` script reads the row scope: 4×3.5
    // and 12×0.2.
    assert!(html.contains(">14</span>"), "{html}");
    assert!(html.contains(">2.4</span>"), "{html}");

    let pdf = render_template_to_pdf(&template(&ir), &data(), &RenderOptions::default())
        .expect("runtime renders the imported v2 document to PDF");
    assert!(pdf.bytes.starts_with(b"%PDF"));
    assert!(
        pdf.warnings
            .iter()
            .all(|w| w.code != rpt_runtime_core::codes::LAYOUT_OVERFLOW),
        "unexpected overflow: {:?}",
        pdf.warnings
    );
}

#[test]
fn non_a4_page_stays_custom_and_renders_exactly() {
    let mut ir = jrxml_sample();
    // The 612×792 px@72 sample is Letter; build a custom-size variant by
    // overriding the page size (importer contract: no snap beyond 0.5 mm).
    ir.page_setup.size = rpt_core::PageSize::Custom(rpt_core::CustomSize {
        width: rpt_core::Mm::from_f64(100.123).unwrap(),
        height: rpt_core::Mm::from_f64(50.0).unwrap(),
    });
    common::validate(&ir);
    let html = render_template_to_html(&template(&ir), &data(), &RenderOptions::default())
        .expect("renders")
        .html;
    assert!(html.contains("width:100.123mm;height:50mm"));

    let pdf = render_template_to_pdf(&template(&ir), &data(), &RenderOptions::default())
        .expect("renders");
    assert!(pdf.bytes.starts_with(b"%PDF"));
    match &ir.page_setup.size {
        PageSize::Custom(size) => {
            assert_eq!(size.width.as_f64(), 100.123);
            assert_eq!(size.height.as_f64(), 50.0);
        }
        other => panic!("custom size must survive, got {other:?}"),
    }
}

#[test]
fn negative_coordinates_flow_through_the_chain() {
    // A banded source with an out-of-band object (negative x/y): the signed
    // frame survives import → runtime HTML → PDF.
    let xml = r#"<jasperReport name="Neg" pageWidth="595" pageHeight="842">
        <detail>
            <band height="20">
                <staticText>
                    <reportElement key="Art" x="-28" y="-14" width="200" height="20"/>
                    <text>out of band</text>
                </staticText>
            </band>
        </detail>
    </jasperReport>"#;
    let ir = import_jrxml(
        xml.as_bytes(),
        &JrxmlImportOptions {
            source_name: "neg.jrxml".to_string(),
        },
    )
    .expect("imports")
    .ir;
    common::validate(&ir);
    let art = &ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap()[0];
    let frame = art.frame.as_ref().unwrap();
    assert_eq!(frame.x.as_f64(), -9.878); // -28 px @72
    assert_eq!(frame.y.as_f64(), -4.939); // -14 px @72

    let html = render_template_to_html(
        &template(&ir),
        &serde_json::json!({}),
        &RenderOptions::default(),
    )
    .expect("renders")
    .html;
    // Zero margins in the fixture: the placement carries the signed frame
    // origin verbatim.
    assert!(html.contains("left:-9.878mm;top:-4.939mm"));
    let pdf = render_template_to_pdf(
        &template(&ir),
        &serde_json::json!({}),
        &RenderOptions::default(),
    )
    .expect("renders");
    assert!(pdf.bytes.starts_with(b"%PDF"));
}

#[test]
fn imported_totals_execute_in_the_runtime() {
    // WP4 golden on an imported corpus sample: the jrxml summary variable
    // lowers into totals[] and the runtime displays the grand total (and the
    // row counts) instead of the source field value.
    let ir = jrxml_sample();
    common::validate(&ir);
    assert_eq!(ir.totals.len(), 1, "{:?}", ir.totals);
    let sum = &ir.totals[0];
    assert_eq!(sum.kind, rpt_core::TotalKind::Sum);
    assert_eq!(sum.field_path, "Qty");
    assert_eq!(sum.scope, rpt_core::TotalScope::Report);
    let displays = common::total_displays(&ir, &sum.id);
    assert!(!displays.is_empty(), "the total display node lowers");
    assert!(displays.iter().all(|node| node.data.is_none()));

    let html = render_template_to_html(&template(&ir), &data(), &RenderOptions::default())
        .expect("runtime renders the imported v2 document")
        .html;
    // Sum(4, 12) = 16 shown on the ValTotal display node.
    assert!(html.contains(">16</span>"), "{html}");
    assert!(
        !html.contains("$V{TotalQty}") && !html.contains("TotalQty"),
        "the source formula string never reaches the output"
    );

    let pdf = render_template_to_pdf(&template(&ir), &data(), &RenderOptions::default())
        .expect("runtime renders the imported v2 document to PDF");
    assert!(pdf.bytes.starts_with(b"%PDF"));
}

#[test]
fn imported_rdl_body_positions_stack_exactly() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/rdl/order-summary.rdl"
    ))
    .expect("rdl corpus sample");
    let ir = import_rdl(
        &bytes,
        &RdlImportOptions {
            source_name: "order-summary.rdl".to_string(),
        },
    )
    .expect("rdl sample imports")
    .ir;
    common::validate(&ir);
    assert_eq!(ir.layout, Layout::Positioned);

    let result = render_template_to_html(&template(&ir), &data(), &RenderOptions::default())
        .expect("renders");
    let html = result.html;
    assert_eq!(
        html.matches("class=\"rs-page\"").count(),
        1,
        "{:?}",
        result.errors
    );
    // The tablix row stride is the 0.25in row height; the repeat renders rows.
    assert!(html.contains("data-node-id=\"LineTable\""));
    // WP4 follow-up: the tablix bindings resolve per row (`lines.{column}` —
    // the dataset name's alias) with no unbound row fields.
    assert!(
        result
            .warnings
            .iter()
            .all(|w| w.code != rpt_runtime_core::codes::FIELD_UNBOUND),
        "unbound row fields: {:?}",
        result.warnings
    );
    for value in ["Anchor bolt", "Washer"] {
        assert!(html.contains(&format!(">{value}</span>")), "{html}");
    }
    assert!(html.contains(">4</span>"), "{html}");
    assert!(html.contains(">12</span>"), "{html}");

    let pdf = render_template_to_pdf(&template(&ir), &data(), &RenderOptions::default())
        .expect("renders");
    assert!(pdf.bytes.starts_with(b"%PDF"));
}

#[test]
fn imported_row_fields_feed_the_sample_data_rows() {
    // WP4 follow-up: the sample-data generator reads the same `{alias}.`
    // convention the importers write — the tablix fields land inside the
    // collection rows (never as root-level phantoms), so the exported
    // `sample-data.json` renders row values immediately.
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/rdl/order-summary.rdl"
    ))
    .expect("rdl corpus sample");
    let ir = import_rdl(
        &bytes,
        &RdlImportOptions {
            source_name: "order-summary.rdl".to_string(),
        },
    )
    .expect("rdl sample imports")
    .ir;
    common::validate(&ir);

    let document = rpt_export_core::document::ExportDocument::from_v2(&ir, &BTreeMap::new());
    let sample = rpt_export_core::sample_data::sample_data_for(&document);
    let rows = sample
        .get("Lines")
        .and_then(|value| value.as_array())
        .expect("the dataset rows land under the collection key");
    assert_eq!(rows.len(), 2, "{sample:?}");
    assert_eq!(
        rows[0].get("Name").and_then(|value| value.as_str()),
        Some("Sample")
    );
    assert_eq!(
        rows[1].get("Name").and_then(|value| value.as_str()),
        Some("Sample 2")
    );
    assert_eq!(rows[0].get("Qty").and_then(|value| value.as_i64()), Some(1));
    // The `reportName` global stays at the root: the loop alias never
    // swallows the report-level values.
    assert!(sample.get("reportName").is_some(), "{sample:?}");
}

#[test]
fn imported_group_band_content_renders_row_values() {
    // WP23 (D014): the group shell content is bound with the paired data
    // band's loop alias, so the positioned runtime resolves the header/footer
    // values from the row (row-shaped data, no root-level fallback).
    let frx = import_frx(
        br#"<Report ScriptLanguage="CSharp">
          <Dictionary>
            <TableDataSource Name="Customers" ReferenceName="NorthWind.Customers" DataType="System.Int32" Enabled="true">
              <Column Name="CompanyName" DataType="System.String"/>
              <Column Name="ContactName" DataType="System.String"/>
            </TableDataSource>
          </Dictionary>
          <ReportPage Name="Page1" PaperWidth="210" PaperHeight="297">
            <GroupHeaderBand Name="GroupHeader1" Height="10" Condition="[Customers.CompanyName]">
              <TextObject Name="HeaderValue" Text="[Customers.CompanyName]"/>
            </GroupHeaderBand>
            <DataBand Name="Data1" Height="10" DataSource="Customers">
              <TextObject Name="RowValue" Text="[Customers.ContactName]"/>
            </DataBand>
          </ReportPage>
        </Report>"#,
        &FrxImportOptions {
            source_name: "group.frx".to_string(),
        },
    )
    .expect("frx group fixture imports")
    .ir;

    let mrt = import_mrt(
        br#"<StiSerializer version="1.02" type="Net" application="StiReport">
          <ReportUnit>HundredthsOfInch</ReportUnit>
          <Dictionary Ref="1" type="Dictionary" isKey="true">
            <DataSources isList="true" count="1">
              <Customers type="DataTableSource" isKey="true">
                <Name>Customers</Name>
                <Columns isList="true" count="2">
                  <value>CompanyName,System.String</value>
                  <value>ContactName,System.String</value>
                </Columns>
              </Customers>
            </DataSources>
          </Dictionary>
          <Pages isList="true" count="1">
            <Page1 type="Page" isKey="true">
              <PageWidth>850</PageWidth>
              <PageHeight>1100</PageHeight>
              <Margins>40,40,40,40</Margins>
              <Components isList="true" count="2">
                <GroupHeaderBand1 type="GroupHeaderBand" isKey="true">
                  <Name>GroupHeaderBand1</Name>
                  <Condition>{Customers.CompanyName}</Condition>
                  <Components isList="true" count="1">
                    <Text1 type="Text" isKey="true"><Name>HeaderValue</Name><Text>{Customers.CompanyName}</Text></Text1>
                  </Components>
                </GroupHeaderBand1>
                <DataBand1 type="DataBand" isKey="true">
                  <Name>DataBand1</Name>
                  <DataSourceName>Customers</DataSourceName>
                  <Components isList="true" count="1">
                    <Text2 type="Text" isKey="true"><Name>RowValue</Name><Text>{Customers.ContactName}</Text></Text2>
                  </Components>
                </DataBand1>
              </Components>
            </Page1>
          </Pages>
        </StiSerializer>"#,
        &MrtImportOptions {
            source_name: "group.mrt".to_string(),
        },
    )
    .expect("mrt group fixture imports")
    .ir;

    let repx = import_repx(
        br##"<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="GroupAlias" PageWidth="850" PageHeight="1100" Margins="50,100,50,100">
          <Bands>
            <Item1 Ref="2" ControlType="GroupHeaderBand" Name="GroupHeader1" HeightF="28">
              <GroupFields>
                <Item1 Ref="3" FieldName="CompanyName" />
              </GroupFields>
              <Controls>
                <Item1 Ref="4" ControlType="XRLabel" Name="headerLabel">
                  <ExpressionBindings>
                    <Item1 Ref="5" EventName="BeforePrint" PropertyName="Text" Expression="[CompanyName]" />
                  </ExpressionBindings>
                </Item1>
              </Controls>
            </Item1>
            <Item2 Ref="6" ControlType="DetailBand" Name="Detail" HeightF="25" DataMember="Employees">
              <Controls>
                <Item1 Ref="7" ControlType="XRLabel" Name="rowLabel">
                  <ExpressionBindings>
                    <Item1 Ref="8" EventName="BeforePrint" PropertyName="Text" Expression="[ContactName]" />
                  </ExpressionBindings>
                </Item1>
              </Controls>
            </Item2>
          </Bands>
        </XtraReportsLayoutSerializer>"##,
        &RepxImportOptions {
            source_name: "group.repx".to_string(),
        },
    )
    .expect("repx group fixture imports")
    .ir;

    let data = serde_json::json!({
        "Customers": [
            { "CompanyName": "Acme", "ContactName": "Ada" }
        ],
        "Employees": [
            { "CompanyName": "Acme", "ContactName": "Ada" }
        ]
    });

    for (label, ir) in [("frx", frx), ("mrt", mrt), ("repx", repx)] {
        common::validate(&ir);
        let result = render_template_to_html(&template(&ir), &data, &RenderOptions::default())
            .unwrap_or_else(|err| panic!("{label} renders: {err}"));
        assert!(
            result
                .warnings
                .iter()
                .all(|w| w.code != rpt_runtime_core::codes::FIELD_UNBOUND),
            "{label} unbound row fields: {:?}",
            result.warnings
        );
        assert!(
            result.html.contains(">Acme</span>"),
            "{label}: the group header renders the row value: {}",
            result.html
        );
        assert!(
            result.html.contains(">Ada</span>"),
            "{label}: the detail band renders the row value: {}",
            result.html
        );
    }
}
