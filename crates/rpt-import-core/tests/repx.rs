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
        format!("\u{feff}<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>");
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

    let out = import(&xml);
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
    assert!(ir.fields.iter().any(|f| f.path == "employees.Office"));
    assert!(ir.fields.iter().any(|f| f.path == "employees.PersonName"));

    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Employees");
    assert_eq!(repeat.alias, "employees");
    assert!(common::data_paths(ir).contains(&"employees.Floor"));
    assert!(common::data_paths(ir).contains(&"employees.Office"));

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

    // Loss ledger honesty.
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
    assert!(
        messages(&relations)
            .iter()
            .any(|m| m.contains("reference '[Person.Office]' approximated as field 'Office'")),
        "{relations:?}"
    );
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
    let missing = import("<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>");
    assert_eq!(
        missing.ir.page_setup.size,
        PageSize::Preset(PresetSize::Letter)
    );
    let missing_fallback = losses_of(&missing, "loss.decode.fallback");
    assert!(
        messages(&missing_fallback)
            .iter()
            .any(|m| m.contains("PageWidth attribute missing; 8.5in (letter) assumed")),
        "{missing_fallback:?}"
    );

    let bad = import(
        r#"<XtraReportsLayoutSerializer PageWidth="wide" PageHeight="1100"><Bands/></XtraReportsLayoutSerializer>"#,
    );
    let bad_fallback = losses_of(&bad, "loss.decode.fallback");
    assert!(
        messages(&bad_fallback)
            .iter()
            .any(|m| m.contains("PageWidth 'wide' unparseable")),
        "{bad_fallback:?}"
    );

    let bad_margin = import(
        r#"<XtraReportsLayoutSerializer PageWidth="850" PageHeight="1100" Margins="x,100,50,50"><Bands/></XtraReportsLayoutSerializer>"#,
    );
    let margin_fallback = losses_of(&bad_margin, "loss.decode.fallback");
    assert!(
        messages(&margin_fallback)
            .iter()
            .any(|m| m.contains("Margins 'x,100,50,50' unparseable")),
        "{margin_fallback:?}"
    );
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
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The margin band keeps the pageFooter role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    let charts = losses_of(&out, "loss.kind.chart");
    assert!(
        messages(&charts)
            .iter()
            .any(|m| m.contains("object 'chart1' (chart) dropped")),
        "{charts:?}"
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
    let out = import(&xml);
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
        <Item1 ControlType="XRLabel" Name="l1" Text="Hi" StyleName="Ghost" />
        <Item2 ControlType="XRSparkline" Name="spark" />
        <Item3 ControlType="XRWeird" Name="weird" />
      </Controls>
    </Item1>
  </Bands>
</XtraReportsLayoutSerializer>"##;
    let out = import(&xml);
    common::validate(&out.ir);
    let refs = losses_of(&out, "loss.style.refs");
    assert!(
        messages(&refs)
            .iter()
            .any(|m| m.contains("style 'Ghost' is not declared")),
        "{refs:?}"
    );
    let exotic = losses_of(&out, "loss.meta.exotic-kind");
    assert!(
        messages(&exotic)
            .iter()
            .any(|m| m.contains("object 'spark' (sparkline) dropped")),
        "{exotic:?}"
    );
    let fallback = losses_of(&out, "loss.decode.fallback");
    assert!(
        messages(&fallback)
            .iter()
            .any(|m| m.contains("object 'weird' (unsupported control 'XRWeird') dropped")),
        "{fallback:?}"
    );
}

#[test]
fn invalid_xml_fails_with_reason() {
    let err = import_repx(b"<XtraReportsLayoutSerializer>", &opts()).unwrap_err();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_repx(b"<foo/>", &opts()).unwrap_err();
    assert!(
        err.contains("expected 'XtraReportsLayoutSerializer'"),
        "err: {err}"
    );
}

#[test]
fn empty_body_is_reported() {
    let out = import("<XtraReportsLayoutSerializer><Bands/></XtraReportsLayoutSerializer>");
    common::validate(&out.ir);
    assert!(out.ir.document.children.is_none());
    let empty = losses_of(&out, "loss.meta.empty-body");
    assert!(
        messages(&empty)
            .iter()
            .any(|m| m.contains("no body content was mapped")),
        "{empty:?}"
    );
}

#[test]
fn xrcheckbox_lower_to_boolean_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Checkbox): the CheckState binding (static
    // attribute or DataBindings entry) lowers to the boolean value source; a
    // static Text value keeps the honest Open row (placement stays unchecked).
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
        Some("data.Paid")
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
