mod common;

use rpt_core::v2::FieldType;
use rpt_core::{NodeKind, PageSize, PresetSize};
use rpt_import_core::{ImportedProject, RepxImportOptions, import_repx, probe_repx};

fn opts() -> RepxImportOptions {
    RepxImportOptions {
        source_name: "test.repx".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_repx(xml.as_bytes(), &opts()).expect("valid REPX fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// repx; every loss assertion goes through ir.losses by catalogId.
fn losses_of<'a>(
    out: &'a rpt_import_core::ImportedProject,
    catalog_id: &str,
) -> Vec<&'a rpt_core::LossEntry> {
    out.ir
        .losses
        .iter()
        .filter(|e| e.catalog_id == catalog_id)
        .collect()
}

fn messages<'a>(entries: &[&'a rpt_core::LossEntry]) -> Vec<&'a str> {
    entries
        .iter()
        .filter_map(|e| e.message.as_deref())
        .collect()
}

#[test]
fn probe_accepts_repx_and_rejects_other_xml() {
    assert!(
        probe_repx(b"<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>").is_ok()
    );
    assert!(!probe_repx(b"<html><body/></html>").is_ok());
    let reason = probe_repx(b"<html><body/></html>").unwrap_err();
    assert!(
        reason.contains("expected 'XtraReportsLayoutSerializer'"),
        "reason: {reason}"
    );
    assert!(probe_repx(b"<XtraReportsLayoutSerializer/>").is_err());
    assert!(probe_repx(b"not xml at all").is_err());
    assert!(probe_repx(&[0x80]).is_err());
}

#[test]
fn probe_decodes_bom() {
    let bom =
        "\u{feff}<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>".to_string();
    assert!(probe_repx(bom.as_bytes()).is_ok());
}

#[test]
fn imports_end_to_end() {
    let xml = r##"<?xml version="1.0" encoding="utf-8"?>
<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="EmployeeReport" PageWidth="850" PageHeight="1100" Margins="50,100,50,100" DataSource="#Ref-0" Font="Arial, 9.75pt">
  <Bands>
    <Item1 Ref="2" ControlType="TopMarginBand" Name="TopMargin" />
    <Item2 Ref="3" ControlType="BottomMarginBand" Name="BottomMargin">
      <Controls>
        <Item1 Ref="4" ControlType="XRPageInfo" Name="pageInfo1" PageInfo="DateTime" />
        <Item2 Ref="5" ControlType="XRPageInfo" Name="pageInfo2" TextFormatString="Page {0} of {1}" TextAlignment="TopRight" />
      </Controls>
    </Item2>
    <Item3 Ref="6" ControlType="ReportHeaderBand" Name="ReportHeader" HeightF="60">
      <Controls>
        <Item1 Ref="7" ControlType="XRLabel" Name="label1" Text="Employee list" StyleName="Title" />
      </Controls>
    </Item3>
    <Item4 Ref="8" ControlType="GroupHeaderBand" Name="GroupHeader1" GroupUnion="WithFirstDetail" HeightF="28">
      <GroupFields>
        <Item1 Ref="9" FieldName="Floor" />
      </GroupFields>
      <Controls>
        <Item1 Ref="10" ControlType="XRTable" Name="table1" SizeF="650,28" LocationFloat="0,0">
          <Rows>
            <Item1 Ref="11" ControlType="XRTableRow" Name="tableRow1" Weight="1">
              <Cells>
                <Item1 Ref="12" ControlType="XRTableCell" Name="tableCell1" Text="Floor" TextAlignment="MiddleRight" StyleName="DetailCaption1" />
                <Item2 Ref="13" ControlType="XRTableCell" Name="tableCell2" Text="Office" StyleName="DetailCaption1" />
                <Item3 Ref="14" ControlType="XRTableCell" Name="tableCell3" Text="Person Name" StyleName="DetailCaption1" />
              </Cells>
            </Item1>
          </Rows>
        </Item1>
      </Controls>
    </Item4>
    <Item5 Ref="18" ControlType="DetailBand" Name="Detail" HeightF="25" DataMember="Employees">
      <Controls>
        <Item1 Ref="19" ControlType="XRTable" Name="table2" SizeF="650,25" LocationFloat="0,0" OddStyleName="DetailData1">
          <Rows>
            <Item1 Ref="20" ControlType="XRTableRow" Name="tableRow2" Weight="11.5">
              <Cells>
                <Item1 Ref="21" ControlType="XRTableCell" Name="tableCell6" TextAlignment="MiddleRight" StyleName="DetailData1">
                  <ExpressionBindings>
                    <Item1 Ref="22" EventName="BeforePrint" PropertyName="Text" Expression="[Floor]" />
                  </ExpressionBindings>
                </Item1>
                <Item2 Ref="24" ControlType="XRTableCell" Name="tableCell7">
                  <ExpressionBindings>
                    <Item1 Ref="25" EventName="BeforePrint" PropertyName="Text" Expression="[Person.Office]" />
                  </ExpressionBindings>
                </Item2>
                <Item3 Ref="27" ControlType="XRTableCell" Name="tableCell8">
                  <DataBindings>
                    <Item1 Ref="28" PropertyName="Text" DataSource="ds" DataMember="PersonName" />
                  </DataBindings>
                </Item3>
                <Item4 Ref="29" ControlType="XRTableCell" Name="tableCell9">
                  <ExpressionBindings>
                    <Item1 Ref="30" EventName="BeforePrint" PropertyName="Text" Expression="[Floor] + [Office]" />
                  </ExpressionBindings>
                </Item4>
              </Cells>
            </Item1>
          </Rows>
        </Item1>
      </Controls>
    </Item5>
    <Item6 Ref="31" ControlType="ReportFooterBand" Name="ReportFooter">
      <Controls>
        <Item1 Ref="32" ControlType="XRLabel" Name="totalLabel" Text="Total: [Count]" />
      </Controls>
    </Item6>
  </Bands>
  <StyleSheet>
    <Item1 Ref="33" Name="Title" Font="Arial, 14.25pt" ForeColor="255,75,75,75" BackColor="Transparent" />
    <Item2 Ref="34" Name="DetailCaption1" Font="Arial, 8.25pt, style=Bold" ForeColor="White" BackColor="255,75,75,75" TextAlignment="MiddleLeft" />
    <Item3 Ref="35" Name="DetailData1" Font="Arial, 8.25pt" ForeColor="Black" TextAlignment="MiddleLeft" />
  </StyleSheet>
  <StylePriority Ref="36" Name="DetailData1" UseBackColor="False" />
</XtraReportsLayoutSerializer>"##;

    let out = import(xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: 850x1100 hundredths of inch = Letter; margins L,T,R,B.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 25.4);
    assert_eq!(ir.page_setup.margins.left.as_f64(), 12.7);

    // Fields: usage-added from expressions; dotted refs approximate to the
    // last segment; repeat fields carry the loop alias.
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "employees.Floor" && f.kind == FieldType::String)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "employees.Person.Office")
    );
    assert!(ir.fields.iter().any(|f| f.path == "employees.PersonName"));

    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Employees");
    assert_eq!(repeat.alias, "employees");
    assert!(common::data_paths(ir).contains(&"employees.Floor"));
    assert!(common::data_paths(ir).contains(&"employees.Person.Office"));

    // Page numbers: XRPageInfo in the bottom margin band; DateTime dropped;
    // the page kind became the WP6 {page} / {pages} template (bool dead).
    assert_eq!(ir.page_setup.show_page_numbers, None);

    // Body order: page-footer template section (WP6), title section, group
    // header section, repeat, summary section.
    let children = ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    assert!(
        children[0]
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|n| n.text.as_deref() == Some("Page {page} of {pages}"))
    );
    assert_eq!(children[1].kind, NodeKind::Section); // ReportHeaderBand
    let title = children[1].children.as_ref().unwrap();
    assert_eq!(title.len(), 1);
    let hints = title[0].style_hints.as_ref().unwrap();
    assert_eq!(hints.font_family.as_deref(), Some("Arial"));
    assert_eq!(hints.font_size, Some(14.3));
    assert_eq!(hints.color.as_deref(), Some("rgb(75, 75, 75)"));
    // WP8 (docs/FORMAT.md §Groups): the GroupHeaderBand lowers into the
    // repeat's groups (the [Floor] GroupField is the row-relative key; the
    // WithFirstDetail union maps to the no-reprint flag) — not a body
    // section anymore.
    assert_eq!(children[2].kind, NodeKind::Repeat);
    let repeat_children = children[2].children.as_ref().unwrap();
    // WP5: the `[Floor] + [Office]` compound cell lowers to a script binding
    // instead of dropping (4 cells render).
    assert_eq!(repeat_children.len(), 4);
    assert_eq!(children[3].kind, NodeKind::Section); // ReportFooterBand

    // Loss ledger.
    let connections = losses_of(&out, "loss.data.connections");
    assert!(
        messages(&connections)
            .iter()
            .any(|m| m.contains("report data source execution stays with the host")),
        "{connections:?}"
    );
    // WP8: the group key and band lower into the repeat — no ledger rows
    // remain (the old "IR v0 has no groups" rows are gone).
    let repeat = common::first_repeat(&out.ir).expect("the detail repeat lowers");
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(repeat.groups[0].key_path, "Floor");
    assert_eq!(repeat.groups[0].sort_dir, rpt_core::SortDir::Asc);
    assert!(!repeat.groups[0].repeat_header);
    assert!(repeat.groups[0].header.is_some());
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
    let relations = losses_of(&out, "loss.data.relations");
    assert!(relations.is_empty(), "{relations:?}");
    // CE2: the relation path stays whole — the field binds
    // `employees.Person.Office` and the source model nests the `Person`
    // object with its `Office` leaf.
    let office = ir
        .fields
        .iter()
        .find(|f| f.path == "employees.Person.Office")
        .expect("relation field");
    assert_eq!(office.source_id.as_deref(), Some("Employees"));
    assert_eq!(
        office.model_path.as_deref(),
        Some("Employees.Person.Office")
    );
    let model = ir
        .data_sources
        .iter()
        .find(|s| s.id == "Employees")
        .and_then(|s| s.model.as_ref())
        .expect("data member model");
    let item = model.root.item.as_ref().expect("row item");
    let person = item
        .children
        .as_ref()
        .unwrap()
        .iter()
        .find(|n| n.name == "Person")
        .expect("relation object");
    assert_eq!(person.kind, rpt_core::v2::ModelKind::Object);
    assert_eq!(person.children.as_ref().unwrap()[0].name, "Office");
    let compound = losses_of(&out, "loss.formula.compound");
    // WP5: compounds and mixed controls lower to script bindings — the
    // compound family keeps no row and no literal is lost.
    assert!(compound.is_empty(), "{compound:?}");
    let scripts: Vec<&rpt_core::Expr> = common::data_exprs(ir);
    assert_eq!(scripts.len(), 2, "{scripts:?}");
    assert!(
        scripts
            .iter()
            .any(|e| e.source.contains("field(\"employees.Floor\")")
                && e.source.contains("field(\"employees.Office\")")),
        "{scripts:?}"
    );
    assert!(
        scripts
            .iter()
            .any(|e| e.source.contains("Total:") && e.source.contains("field(\"Count\")")),
        "{scripts:?}"
    );
    // Geometry closes into frames (WP3): the flattening note no longer exists.
    assert!(losses_of(&out, "loss.geometry.positions").is_empty());
    // WP6 Pagina: the XRPageInfo TextFormatString (Page {0} of {1})
    // translates into the page template — no format row.
    assert!(losses_of(&out, "loss.format.patterns").is_empty());
}

#[test]
fn page_setup_defaults_and_fallbacks() {
    // The `Bands` element is required (a missing one is `import.no-body`);
    // the page attributes are optional and the letter default is a warning.
    let missing = import(
        r#"<XtraReportsLayoutSerializer><Bands><Item1 ControlType="DetailBand" Name="Detail"><Controls><Item1 ControlType="XRLabel" Name="l1" Text="Hi" /></Controls></Item1></Bands></XtraReportsLayoutSerializer>"#,
    );
    assert_eq!(
        missing.ir.page_setup.size,
        PageSize::Preset(PresetSize::Letter)
    );
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "decode.page-default"
                && d.message
                    .contains("PageWidth attribute missing; 8.5in (letter) assumed")),
        "{:?}",
        missing.diagnostics
    );

    let bands = r#"<Bands><Item1 ControlType="DetailBand" Name="Detail"><Controls><Item1 ControlType="XRLabel" Name="l1" Text="Hi" /></Controls></Item1></Bands>"#;
    let bad = import_repx(
        format!(
            r#"<XtraReportsLayoutSerializer PageWidth="wide" PageHeight="1100">{bands}</XtraReportsLayoutSerializer>"#
        )
        .as_bytes(),
        &opts(),
    )
    .expect_err("an unparseable width fails");
    assert_eq!(bad.code, "decode.value-unparseable");
    assert_eq!(bad.source_ref, "PageWidth");

    let bad_margin = import_repx(
        format!(
            r#"<XtraReportsLayoutSerializer PageWidth="850" PageHeight="1100" Margins="x,100,50,50">{bands}</XtraReportsLayoutSerializer>"#
        )
        .as_bytes(),
        &opts(),
    )
    .expect_err("an unparseable margin fails");
    assert_eq!(bad_margin.code, "decode.value-unparseable");
    assert_eq!(bad_margin.source_ref, "Margins");
}

#[test]
fn mixed_margin_band_maps_to_role_section() {
    let xml = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="BottomMarginBand" Name="BottomMargin">
      <Controls>
        <Item1 ControlType="XRLabel" Name="foot" Text="Footer" />
        <Item2 ControlType="XRChart" Name="chart1" />
      </Controls>
    </Item1>
    <Item2 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRLabel" Name="body" Text="Body" />
      </Controls>
    </Item2>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The margin band keeps the pageFooter role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    // The empty XRChart lowers to the explicit empty chart (D018 / CE6).
    let charts = losses_of(&out, "loss.kind.chart");
    assert!(charts.is_empty(), "{charts:?}");
    let chart = common::node_by_id(&out.ir, "chart1").expect("the empty chart lowers");
    assert_eq!(chart.kind, rpt_core::NodeKind::Chart);
    assert!(
        chart.chart.as_ref().is_some_and(|def| def.empty),
        "{:?}",
        chart.chart
    );
    assert!(out.ir.page_setup.running_footer.is_none());
}

#[test]
fn page_info_in_body_is_dropped() {
    let xml = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRPageInfo" Name="pageInfo" PageInfo="PageNumber" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.page_setup.show_page_numbers, None);
    // WP6: the body XRPageInfo became a {page} template text node — no row.
    assert!(losses_of(&out, "loss.format.page-numbers").is_empty());
    fn has_page_token(node: &rpt_core::v2::Node, template: &str) -> bool {
        node.text.as_deref() == Some(template)
            || node
                .children
                .as_ref()
                .map(|cs| cs.iter().any(|n| has_page_token(n, template)))
                .unwrap_or(false)
    }
    assert!(
        out.ir
            .document
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|n| has_page_token(n, "{page}"))
    );
}

#[test]
fn missing_style_and_unknown_controls() {
    let xml = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRLabel" Name="l1" Text="Hi" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    assert!(
        out.diagnostics
            .iter()
            .all(|d| d.code == "decode.page-default"),
        "{:?}",
        out.diagnostics
    );

    // D018 / CE4: a dangling style reference fails the import.
    let dangling = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRLabel" Name="l1" Text="Hi" StyleName="Ghost" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let error = import_repx(dangling.as_bytes(), &opts()).expect_err("a dangling style fails");
    assert_eq!(error.code, "style.reference-unknown");
    assert_eq!(error.source_ref, "Ghost");

    // D018 / CE4: an unknown control type fails the import.
    let unknown = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRLabel" Name="l1" Text="Hi" />
        <Item3 ControlType="XRWeird" Name="weird" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let error = import_repx(unknown.as_bytes(), &opts()).expect_err("an unknown control fails");
    assert_eq!(error.code, "decode.construct-unknown");

    // D018 / CE3: an empty sparkline shell fails the import loudly.
    let empty_spark = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRSparkline" Name="spark" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let error = import_repx(empty_spark.as_bytes(), &opts()).unwrap_err();
    assert!(error.to_string().contains("sparkline 'spark'"), "{error}");
}

#[test]
fn invalid_xml_fails_with_reason() {
    let err = import_repx(b"<XtraReportsLayoutSerializer>", &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_repx(b"<foo/>", &opts()).unwrap_err().to_string();
    assert!(
        err.contains("expected 'XtraReportsLayoutSerializer'"),
        "err: {err}"
    );
}

#[test]
fn empty_body_fails_the_import() {
    let error = import_repx(
        "<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>".as_bytes(),
        &opts(),
    )
    .expect_err("an empty body fails");
    assert_eq!(error.code, "import.empty-body");
}

#[test]
fn xrcheckbox_lower_to_boolean_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Checkbox): the CheckState binding (static
    // attribute or DataBindings entry) lowers to the boolean value source; a
    // static Text value keeps the Open row (placement stays unchecked).
    let xml = r##"<XtraReportsLayoutSerializer>
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail">
      <Controls>
        <Item1 ControlType="XRCheckBox" Name="cbPath">
          <DataBindings>
            <Item1 Ref="1" PropertyName="CheckState" DataSource="ds" DataMember="Paid" />
          </DataBindings>
        </Item1>
        <Item2 ControlType="XRCheckBox" Name="cbStatic" CheckState="Checked" />
        <Item3 ControlType="XRCheckBox" Name="cbText" Text="Paid" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let band = children[0].children.as_ref().unwrap();
    let boxes: Vec<_> = band
        .iter()
        .filter(|n| n.kind == NodeKind::Checkbox)
        .collect();
    assert_eq!(boxes.len(), 3, "{band:#?}");
    assert_eq!(
        common::node_data_path(&out.ir, boxes[0].id.as_str()),
        Some("detail_rows.Paid")
    );
    assert_eq!(
        common::node_data_expr(&out.ir, boxes[1].id.as_str())
            .expect("the static state binds the constant script")
            .source,
        "true"
    );
    assert!(
        common::node_by_id(&out.ir, boxes[2].id.as_str())
            .unwrap()
            .data
            .is_none(),
        "the static text stays unbound"
    );
    let rows = losses_of(&out, "loss.kind.checkbox");
    assert!(
        messages(&rows).iter().any(
            |m| m.contains("checkbox 'cbText' value could not be lowered to a boolean binding")
        ),
        "{rows:?}"
    );
    let payload = rows.iter().find_map(|e| e.payload.as_deref());
    assert_eq!(payload, Some("Paid"));
}

#[test]
fn group_band_content_binds_the_loop_alias() {
    // WP23 (D014): the group shell content lowers with the loop alias of the
    // detail band it pairs with, so row-shaped data (`Employees` = rows)
    // resolves the header/footer fields instead of falling through to the
    // root as unbound.
    let xml = r##"<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="GroupAlias" PageWidth="850" PageHeight="1100" Margins="50,100,50,100">
  <Bands>
    <Item1 Ref="2" ControlType="GroupHeaderBand" Name="GroupHeader1" HeightF="28">
      <GroupFields>
        <Item1 Ref="3" FieldName="Floor" />
      </GroupFields>
      <Controls>
        <Item1 Ref="4" ControlType="XRLabel" Name="headerLabel">
          <ExpressionBindings>
            <Item1 Ref="5" EventName="BeforePrint" PropertyName="Text" Expression="[Joined]" />
          </ExpressionBindings>
        </Item1>
      </Controls>
    </Item1>
    <Item2 Ref="6" ControlType="DetailBand" Name="Detail" HeightF="25" DataMember="Employees">
      <Controls>
        <Item1 Ref="7" ControlType="XRLabel" Name="rowLabel" Text="row" />
      </Controls>
    </Item2>
    <Item3 Ref="8" ControlType="GroupFooterBand" Name="GroupFooter1" HeightF="20">
      <GroupFields>
        <Item1 Ref="11" FieldName="Floor" />
      </GroupFields>
      <Controls>
        <Item1 Ref="9" ControlType="XRLabel" Name="footerLabel">
          <ExpressionBindings>
            <Item1 Ref="10" EventName="BeforePrint" PropertyName="Text" Expression="[Joined]" />
          </ExpressionBindings>
        </Item1>
      </Controls>
    </Item3>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    let header = repeat.groups[0].header.as_ref().expect("group header band");
    assert_eq!(
        common::node_data_paths(header),
        vec!["employees.Joined"],
        "the header binds the paired detail band's loop alias"
    );
    let footer = repeat.groups[0].footer.as_ref().expect("group footer band");
    assert_eq!(
        common::node_data_paths(footer),
        vec!["employees.Joined"],
        "the footer binds the paired detail band's loop alias"
    );
}

#[test]
fn ce3_visual_kinds_and_group_union_lower() {
    let xml = r##"<?xml version="1.0" encoding="utf-8"?>
<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="Kinds" PageWidth="850" PageHeight="1100" Margins="50,100,50,100">
  <Bands>
    <Item1 ControlType="GroupHeaderBand" Name="GroupHeader1" GroupUnion="OnEveryPage" KeepTogether="True" StartNewPage="True" HeightF="28">
      <GroupFields>
        <Item1 FieldName="Region" />
      </GroupFields>
    </Item1>
    <Item2 ControlType="DetailBand" Name="Detail" HeightF="80" DataMember="Orders">
      <Controls>
        <Item1 ControlType="XRGauge" Name="gauge1" Expression="[Score]" MinValue="0" MaxValue="100" />
        <Item2 ControlType="XRSparkline" Name="spark1" ArgumentDataMember="Region" ValueDataMember="Qty" />
        <Item3 ControlType="XRPivotGrid" Name="pivot1">
          <XRPivotGridFields>
            <Item1 FieldName="Region" Area="RowArea" />
            <Item2 FieldName="Quarter" Area="ColumnArea" />
            <Item3 FieldName="Qty" Area="DataArea" SummaryType="Sum" />
          </XRPivotGridFields>
        </Item3>
      </Controls>
    </Item2>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);
    let mut kinds = Vec::new();
    out.ir
        .document
        .for_each_node(&mut |node| kinds.push(node.kind));
    assert!(kinds.contains(&NodeKind::Gauge), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::Sparkline), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::Crosstab), "{kinds:?}");
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(
        repeat.groups[0].union,
        Some(rpt_core::v2::GroupUnion::OnEveryPage)
    );
    assert_eq!(repeat.groups[0].keep_together, Some(true));
    assert_eq!(repeat.groups[0].start_new_page, Some(true));
    let mut crosstab = None;
    out.ir.document.for_each_node(&mut |node| {
        if let Some(def) = &node.crosstab {
            crosstab = Some(def.clone());
        }
    });
    let def = crosstab.expect("pivot grid lowers to a crosstab");
    assert_eq!(def.row_keys.len(), 1);
    assert_eq!(def.col_keys.len(), 1);
}

#[test]
fn exact_source_and_field_references_preserve_declared_case() {
    // DevExpress identifiers are exact-only: the exact declared source id and
    // declared column keep their case and share one catalog field across the
    // detail band and the root-form (Source.Column) footer reference.
    let xml = r##"<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="ExactCase" PageWidth="850" PageHeight="1100" Margins="50,100,50,100" DataSource="OrderLines">
  <Bands>
    <Item1 ControlType="GroupHeaderBand" Name="GroupHeader1" HeightF="28">
      <GroupFields>
        <Item1 FieldName="OrderTotal" />
      </GroupFields>
      <Controls>
        <Item1 ControlType="XRLabel" Name="groupLabel" Text="Group" />
      </Controls>
    </Item1>
    <Item2 ControlType="DetailBand" Name="Detail" HeightF="25" DataMember="OrderLines">
      <Controls>
        <Item1 ControlType="XRLabel" Name="exactLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[OrderTotal]" />
          </ExpressionBindings>
        </Item1>
        <Item2 ControlType="XRLabel" Name="repeatLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[OrderTotal]" />
          </ExpressionBindings>
        </Item2>
        <Item3 ControlType="XRLabel" Name="qualifiedLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[OrderLines.OrderTotal]" />
          </ExpressionBindings>
        </Item3>
      </Controls>
    </Item2>
    <Item3 ControlType="ReportFooterBand" Name="ReportFooter" HeightF="30">
      <Controls>
        <Item1 ControlType="XRLabel" Name="rootLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[OrderLines.OrderTotal]" />
          </ExpressionBindings>
        </Item1>
        <Item2 ControlType="XRLabel" Name="totalLabel" TextFormatString="N2">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[Sum([OrderTotal])]" />
          </ExpressionBindings>
        </Item2>
      </Controls>
    </Item3>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);

    // The root DataSource and the DetailBand DataMember name the same source:
    // one data source entry, exact case preserved.
    let sources: Vec<_> = out
        .ir
        .data_sources
        .iter()
        .filter(|source| source.id == "OrderLines")
        .collect();
    assert_eq!(sources.len(), 1, "{:?}", out.ir.data_sources);
    assert_eq!(out.ir.data_sources.len(), 1, "{:?}", out.ir.data_sources);

    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.collection_path, "OrderLines");
    assert_eq!(repeat.alias, "orderlines");

    assert_eq!(
        common::node_data_path(&out.ir, "exactLabel"),
        Some("orderlines.OrderTotal")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "repeatLabel"),
        Some("orderlines.OrderTotal")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "qualifiedLabel"),
        Some("orderlines.OrderTotal")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "rootLabel"),
        Some("OrderLines.OrderTotal")
    );

    let entries: Vec<_> = out
        .ir
        .fields
        .iter()
        .filter(|field| field.path.eq_ignore_ascii_case("orderlines.OrderTotal"))
        .collect();
    assert_eq!(entries.len(), 1, "{:?}", out.ir.fields);
    assert_eq!(entries[0].path, "orderlines.OrderTotal");
    assert_eq!(entries[0].source_id.as_deref(), Some("OrderLines"));
    assert_eq!(
        entries[0].model_path.as_deref(),
        Some("OrderLines.OrderTotal")
    );
    // The bare total format path (`OrderTotal`) resolves to the exact declared
    // projection (`orderlines.OrderTotal`) and attaches the display format.
    let format = entries[0]
        .format
        .as_ref()
        .expect("bare total format attaches to the projected field");
    assert_eq!(format.kind, rpt_core::v2::FormatKind::Number);
    assert_eq!(format.pattern, "#,##0.00");
    assert!(
        losses_of(&out, "loss.format.patterns").is_empty(),
        "{:?}",
        losses_of(&out, "loss.format.patterns")
    );

    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(repeat.groups[0].key_path, "OrderTotal");
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].field_path, "OrderTotal");
}

#[test]
fn case_mismatched_references_are_not_silently_mapped() {
    // REPX exact-only: a case-mismatched field, source DataMember, group key
    // or root head is not mapped onto the declared spelling; it keeps the
    // existing usage-declared/unresolved behavior with its authored case.
    // Open question: the DevExpress Expression Language topic only states
    // operators are case-insensitive (data-source collation may vary); field
    // lookups and DevExpress FieldName/DataMember properties are case-sensitive,
    // so exact-only is the safe default.
    let xml = r##"<XtraReportsLayoutSerializer SerializerVersion="20.2.3.0" Name="ExactMismatch" PageWidth="850" PageHeight="1100" Margins="50,100,50,100">
  <Bands>
    <Item1 ControlType="DetailBand" Name="Detail" HeightF="25" DataMember="OrderLines">
      <Controls>
        <Item1 ControlType="XRLabel" Name="declaredLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[OrderTotal]" />
          </ExpressionBindings>
        </Item1>
        <Item2 ControlType="XRLabel" Name="lowerColumnLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[ordertotal]" />
          </ExpressionBindings>
        </Item2>
      </Controls>
    </Item1>
    <Item2 ControlType="DetailBand" Name="LowerBand" HeightF="25" DataMember="orderlines">
      <Controls>
        <Item1 ControlType="XRLabel" Name="lowerBandLabel" Text="lower" />
      </Controls>
    </Item2>
    <Item3 ControlType="GroupHeaderBand" Name="GroupHeader1" HeightF="28">
      <GroupFields>
        <Item1 FieldName="ordertotal" />
      </GroupFields>
      <Controls>
        <Item1 ControlType="XRLabel" Name="groupLabel" Text="Group" />
      </Controls>
    </Item3>
    <Item4 ControlType="ReportFooterBand" Name="ReportFooter" HeightF="30">
      <Controls>
        <Item1 ControlType="XRLabel" Name="rootHeadLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[ORDERLINES.OrderTotal]" />
          </ExpressionBindings>
        </Item1>
        <Item2 ControlType="XRLabel" Name="totalLabel">
          <ExpressionBindings>
            <Item1 EventName="BeforePrint" PropertyName="Text" Expression="[Sum([ordertotal])]" />
          </ExpressionBindings>
        </Item2>
      </Controls>
    </Item4>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(xml);
    common::validate(&out.ir);

    assert_eq!(
        common::node_data_path(&out.ir, "declaredLabel"),
        Some("orderlines.OrderTotal")
    );
    // Lowercase column reference declares a distinct usage column; it is not
    // canonicalized onto the declared OrderTotal.
    assert_eq!(
        common::node_data_path(&out.ir, "lowerColumnLabel"),
        Some("orderlines.ordertotal")
    );
    let declared = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "orderlines.OrderTotal")
        .expect("declared field");
    assert_eq!(
        declared.model_path.as_deref(),
        Some("OrderLines.OrderTotal")
    );
    let lower = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "orderlines.ordertotal")
        .expect("usage-declared lowercase field");
    assert_eq!(lower.model_path.as_deref(), Some("OrderLines.ordertotal"));

    // A case-mismatched DataMember declares its own source; it does not
    // resolve to OrderLines.
    let lower_band = common::repeat(&out.ir, "LowerBand").expect("lower band repeat");
    assert_eq!(lower_band.collection_path, "orderlines");
    assert_ne!(lower_band.collection_path, "OrderLines");
    assert_eq!(lower_band.alias, "orderlines2");

    // Group key and total keep the authored lowercase spelling.
    let group_repeat = common::repeats(&out.ir)
        .into_iter()
        .find(|repeat| !repeat.groups.is_empty())
        .expect("group repeat");
    assert_eq!(group_repeat.groups[0].key_path, "ordertotal");
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].field_path, "ordertotal");

    // A case-mismatched root source head stays verbatim and unresolved.
    assert_eq!(
        common::node_data_path(&out.ir, "rootHeadLabel"),
        Some("ORDERLINES.OrderTotal")
    );
    let root_field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "ORDERLINES.OrderTotal")
        .expect("unresolved root field");
    assert!(root_field.source_id.is_none());
    assert!(root_field.model_path.is_none());
}
