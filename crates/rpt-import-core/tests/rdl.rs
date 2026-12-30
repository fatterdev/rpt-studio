mod common;

use rpt_core::v2::{ChartKind, FieldType};
use rpt_core::{NodeKind, PageSize, PresetSize, TotalKind};
use rpt_import_core::{ImportedProject, RdlImportOptions, import_rdl, probe_rdl};

const NS2008: &str = "http://schemas.microsoft.com/sqlserver/reporting/2008/01/reportdefinition";
const NS2016: &str = "http://schemas.microsoft.com/sqlserver/reporting/2016/01/reportdefinition";

fn opts() -> RdlImportOptions {
    RdlImportOptions {
        source_name: "test.rdl".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_rdl(xml.as_bytes(), &opts()).expect("valid RDL fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// rdl; every loss assertion goes through ir.losses by catalogId.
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

fn wrap_2008(inner: &str) -> String {
    format!(r#"<Report xmlns="{NS2008}">{inner}</Report>"#)
}

fn items_dataset() -> &'static str {
    r#"<DataSets>
  <DataSet Name="Items">
    <Query><CommandText>SELECT 1</CommandText></Query>
    <Fields>
      <Field Name="Name"><TypeName>System.String</TypeName></Field>
      <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
      <Field Name="Price"><TypeName>System.Decimal</TypeName></Field>
      <Field Name="OrderedOn"><TypeName>System.DateTime</TypeName></Field>
      <Field Name="Flag"><TypeName>System.Boolean</TypeName></Field>
      <Field Name="Blob"><TypeName>System.Byte[]</TypeName></Field>
    </Fields>
  </DataSet>
</DataSets>"#
}

#[test]
fn probe_accepts_rdl_and_rejects_other_xml() {
    assert!(probe_rdl(wrap_2008("<Body/>").as_bytes()).is_ok());
    assert!(probe_rdl(wrap_2008("<DataSets/>").as_bytes()).is_ok());
    // No namespace, but a recognizable shape.
    assert!(probe_rdl("<Report><Body/></Report>".as_bytes()).is_ok());
    assert!(!probe_rdl("<html><body/></html>".as_bytes()).is_ok());
    let reason = probe_rdl("<html><body/></html>".as_bytes()).unwrap_err();
    assert!(reason.contains("expected 'Report'"), "reason: {reason}");
    assert!(probe_rdl(b"not xml at all").is_err());
}

#[test]
fn probe_requires_a_shape_without_namespace() {
    assert!(probe_rdl("<Report><Whatever/></Report>".as_bytes()).is_err());
}

#[test]
fn probe_decodes_bom_and_utf16() {
    let utf8_bom = format!("\u{feff}{}", wrap_2008("<Body/>"));
    assert!(probe_rdl(utf8_bom.as_bytes()).is_ok());

    let mut utf16le = vec![0xFF, 0xFE];
    utf16le.extend(
        wrap_2008("<Body/>")
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes()),
    );
    assert!(probe_rdl(&utf16le).is_ok());

    let mut utf16be = vec![0xFE, 0xFF];
    utf16be.extend(
        wrap_2008("<Body/>")
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes()),
    );
    assert!(probe_rdl(&utf16be).is_ok());
}

#[test]
fn imports_2008_shape_end_to_end() {
    let xml = wrap_2008(&format!(
        r#"<Description>Neutral invoice sample</Description>
        <DataSources><DataSource Name="Main"><ConnectionProperties/></DataSource></DataSources>
        {items}
        <ReportParameters>
          <ReportParameter Name="Title"><DataType>String</DataType><Prompt>Report title</Prompt></ReportParameter>
        </ReportParameters>
        <Page>
          <PageWidth>8.5in</PageWidth>
          <PageHeight>11in</PageHeight>
          <PageMargins><Top>0.5in</Top><Bottom>0.5in</Bottom><Left>1in</Left><Right>1in</Right></PageMargins>
          <PageHeader>
            <ReportItems>
              <Textbox Name="HdrTitle"><Value>=Globals!ReportName</Value></Textbox>
              <Textbox Name="HdrSub"><Value>Order report</Value></Textbox>
            </ReportItems>
          </PageHeader>
          <PageFooter>
            <ReportItems><Textbox Name="Pg"><Value>=Globals!PageNumber</Value></Textbox></ReportItems>
          </PageFooter>
        </Page>
        <Body>
          <ReportItems>
            <Textbox Name="Title"><Value>=Parameters!Title.Value</Value><Style><FontWeight>Bold</FontWeight><FontSize>16pt</FontSize></Style></Textbox>
            <Tablix Name="Main">
              <DataSetName>Items</DataSetName>
              <TablixBody>
                <TablixColumns>
                  <TablixColumn><Width>2in</Width></TablixColumn>
                  <TablixColumn><Width>1.5in</Width></TablixColumn>
                </TablixColumns>
                <TablixRows>
                  <TablixRow><Height>0.25in</Height><TablixCells>
                    <TablixCell><CellContents><Textbox Name="LblName"><Value>Name</Value></Textbox></CellContents></TablixCell>
                    <TablixCell><CellContents><Textbox Name="LblQty"><Value>Qty</Value></Textbox></CellContents></TablixCell>
                  </TablixCells></TablixRow>
                  <TablixRow><Height>0.25in</Height><TablixCells>
                    <TablixCell><CellContents><Textbox Name="ValName"><Value>=Fields!Name.Value</Value></Textbox></CellContents></TablixCell>
                    <TablixCell><CellContents><Textbox Name="ValQty"><Value>=Sum(Fields!Qty.Value)</Value></Textbox></CellContents></TablixCell>
                  </TablixCells></TablixRow>
                </TablixRows>
              </TablixBody>
            </Tablix>
            <Chart Name="Chart1"><ChartSeries/></Chart>
            <Subreport Name="Sub1"><ReportName>Summary</ReportName></Subreport>
          </ReportItems>
        </Body>"#,
        items = items_dataset()
    ));

    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: 8.5x11in snaps to Letter, margins converted.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 12.7);
    assert_eq!(ir.page_setup.margins.left.as_f64(), 25.4);

    // Meta: source name as name, Description as description.
    assert_eq!(ir.meta.name, "test.rdl");
    assert_eq!(
        ir.meta.description.as_deref(),
        Some("Neutral invoice sample")
    );

    // Fields: the dataset catalog projects per dataset (CE2): alias-relative
    // paths with `sourceId`/`modelPath`, incl. System.Byte[] → string, plus the
    // parameter declaration.
    let field = |path: &str| ir.fields.iter().find(|f| f.path == path);
    let qty = field("items.Qty").expect("dataset column");
    assert_eq!(qty.kind, FieldType::Number);
    assert_eq!(qty.source_id.as_deref(), Some("Items"));
    assert_eq!(qty.model_path.as_deref(), Some("Items.Qty"));
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "items.OrderedOn" && f.kind == FieldType::Date)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "items.Flag" && f.kind == FieldType::Boolean)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "items.Blob" && f.kind == FieldType::String)
    );
    // The dataset model: array root `Items`, item object with the columns.
    let model = ir.data_sources[0].model.as_ref().expect("dataset model");
    assert_eq!(model.root.name, "Items");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
    let item = model.root.item.as_ref().expect("array item");
    assert_eq!(item.children.as_ref().expect("columns").len(), 6);
    let title = ir
        .fields
        .iter()
        .find(|f| f.path == "?Title")
        .expect("parameter field");
    assert_eq!(title.label.as_deref(), Some("Report title"));

    // Page header band → role section ({{reportName}} convention + literal);
    // the footer holds only a page number → showPageNumbers, no section.
    let children = ir.document.children.as_ref().unwrap();
    let page_header = &children[0];
    assert_eq!(page_header.role, Some(rpt_core::v2::Role::PageHeader));
    let header_items = page_header.children.as_ref().unwrap();
    assert_eq!(header_items.len(), 2);
    assert!(common::data_paths(ir).contains(&"reportName"));
    assert_eq!(ir.page_setup.show_page_numbers, None);

    // Body: title field node, static cells hoisted, then the repeat.
    assert_eq!(children[1].kind, NodeKind::Field);
    assert_eq!(children[2].kind, NodeKind::Section); // hoisted static row
    let hoisted = children[2].children.as_ref().unwrap();
    assert_eq!(hoisted.len(), 2);
    assert_eq!(hoisted[0].kind, NodeKind::Text); // "Name" label
    assert_eq!(hoisted[1].kind, NodeKind::Text); // "Qty" label
    assert_eq!(children[3].kind, NodeKind::Repeat);
    let repeat_children = children[3].children.as_ref().unwrap();
    assert_eq!(repeat_children.len(), 2);
    assert!(repeat_children.iter().all(|n| n.kind == NodeKind::Field));
    // Row geometry: 0.25in rows (6.35 mm), 2in first column (50.8 mm).
    assert_eq!(children[3].frame.as_ref().unwrap().height.as_f64(), 6.35);
    assert_eq!(repeat_children[1].frame.as_ref().unwrap().x.as_f64(), 50.8);

    // Repeat binds the dataset; alias sanitized.
    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Items");
    assert_eq!(repeat.alias, "items");

    // Data sources: title parameter, Name field bound under the loop alias.
    // The `=Sum(Fields!Qty.Value)` grand total is a `totals[]` display node
    // without data (WP4).
    assert!(common::data_paths(ir).contains(&"?Title"));
    assert!(common::data_paths(ir).contains(&"items.Name"));
    assert!(!common::data_paths(ir).contains(&"items.Qty"));
    assert_eq!(ir.totals.len(), 1);
    assert_eq!(ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(ir.totals[0].field_path, "Qty");
    assert_eq!(ir.totals[0].scope, rpt_core::TotalScope::Report);

    // Loss ledger.
    let connections = losses_of(&out, "loss.data.connections");
    assert!(
        connections.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("data source connection(s)")),
        "{connections:?}"
    );
    assert!(
        connections.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("dataset query execution stays with the host")),
        "{connections:?}"
    );
    assert!(
        losses_of(&out, "loss.kind.chart")
            .iter()
            .any(|e| e.source_ref == "Chart1"),
        "{:?}",
        losses_of(&out, "loss.kind.chart")
    );
    // The aggregate lowered into totals[] (D014 / WP4): no summary row.
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    let subreports = losses_of(&out, "loss.kind.subreport");
    assert!(
        subreports.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("subreport 'Summary' is external")),
        "{subreports:?}"
    );
    // Page bands keep per-object frames: no template joining, no band flip.
    assert!(losses_of(&out, "loss.band.page-joined").is_empty());
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    assert!(losses_of(&out, "loss.geometry.positions").is_empty());
}

#[test]
fn imports_2016_sections_shape_and_drops_extras() {
    let xml = format!(
        r#"<Report xmlns="{NS2016}">
  <ReportSections>
    <ReportSection Name="First">
      <Page><PageWidth>21cm</PageWidth><PageHeight>29.7cm</PageHeight></Page>
      <Body><ReportItems><Textbox Name="T1"><Value>Hello</Value></Textbox></ReportItems></Body>
    </ReportSection>
    <ReportSection Name="Extra">
      <Body><ReportItems><Textbox Name="T2"><Value>Lost</Value></Textbox></ReportItems></Body>
    </ReportSection>
  </ReportSections>
</Report>"#
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].kind, NodeKind::Text);
    let extras = losses_of(&out, "loss.geometry.extra-pages");
    assert!(
        extras.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("report section 'Extra' dropped")),
        "{extras:?}"
    );
    // 21x29.7cm snaps to A4.
    assert_eq!(out.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
}

#[test]
fn tablix_groups_corner_and_nested_regions_are_reported() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Tablix Name="T">
          <DataSetName>Items</DataSetName>
          <TablixCorner><TablixCornerCells><TablixCornerCell/></TablixCornerCells></TablixCorner>
          <TablixBody>
            <TablixRows><TablixRow><TablixCells>
              <TablixCell><CellContents><Textbox Name="V"><Value>=Fields!Name.Value</Value></Textbox></CellContents></TablixCell>
            </TablixCells></TablixRow></TablixRows>
          </TablixBody>
          <TablixRowHierarchy>
            <TablixMembers>
              <TablixMember>
                <Group Name="Category"><GroupExpressions/></Group>
                <TablixMembers>
                  <TablixMember><Group Name="Product"><GroupExpressions/></Group></TablixMember>
                </TablixMembers>
              </TablixMember>
            </TablixMembers>
          </TablixRowHierarchy>
        </Tablix>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    // WP8: groups without GroupExpressions cannot lower — both keep their
    // rows (the row-hierarchy keys lower only from plain field refs).
    let groups = losses_of(&out, "loss.group.key");
    assert!(
        groups.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("tablix 'T': group 'Category' has no GroupExpressions")),
        "{groups:?}"
    );
    assert!(
        groups.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("tablix 'T': group 'Product' has no GroupExpressions")),
        "{groups:?}"
    );
    let corner = losses_of(&out, "loss.kind.table-cell");
    assert!(
        corner.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("tablix 'T': corner cells dropped")),
        "{corner:?}"
    );
}

#[test]
fn row_group_keys_lower_into_the_repeat() {
    // WP8 (docs/FORMAT.md §Groups): plain `=Fields!X.Value` group expressions
    // lower into `repeats[].groups` in member nesting order, with the member's
    // SortExpressions direction; column-hierarchy groups stay reported.
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Tablix Name="T">
          <DataSetName>Items</DataSetName>
          <TablixBody>
            <TablixRows><TablixRow><TablixCells>
              <TablixCell><CellContents><Textbox Name="V"><Value>=Fields!Name.Value</Value></Textbox></CellContents></TablixCell>
            </TablixCells></TablixRow></TablixRows>
          </TablixBody>
          <TablixRowHierarchy>
            <TablixMembers>
              <TablixMember>
                <Group Name="Category"><GroupExpressions><GroupExpression>=Fields!Category.Value</GroupExpression></GroupExpressions></Group>
                <SortExpressions><SortExpression><Value>=Fields!Category.Value</Value><Direction>Descending</Direction></SortExpression></SortExpressions>
                <TablixMembers>
                  <TablixMember><Group Name="Product"><GroupExpressions><GroupExpression>=Fields!Product.Value</GroupExpression></GroupExpressions></Group></TablixMember>
                </TablixMembers>
              </TablixMember>
            </TablixMembers>
          </TablixRowHierarchy>
          <TablixColumnHierarchy>
            <TablixMembers><TablixMember><Group Name="ColGroup"><GroupExpressions><GroupExpression>=Fields!Quarter.Value</GroupExpression></GroupExpressions></Group></TablixMember></TablixMembers>
          </TablixColumnHierarchy>
        </Tablix>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("the tablix repeat lowers");
    assert_eq!(repeat.groups.len(), 2);
    assert_eq!(repeat.groups[0].key_path, "Category");
    assert_eq!(repeat.groups[0].sort_dir, rpt_core::SortDir::Desc);
    assert_eq!(repeat.groups[1].key_path, "Product");
    assert_eq!(repeat.groups[1].sort_dir, rpt_core::SortDir::Asc);
    // The column-hierarchy group keeps its row.
    let groups = losses_of(&out, "loss.group.key");
    assert!(
        groups.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("column-hierarchy group 'ColGroup'")),
        "{groups:?}"
    );
}

#[test]
fn expressions_lower_to_scripts() {
    // WP5: compounds, fieldless and print-state expressions lower to whole
    // Rhai and compile on the engine; failures keep their family rows.
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Textbox Name="Lit"><Value>Invoice</Value></Textbox>
        <Textbox Name="Quoted"><Value>="Total"</Value></Textbox>
        <Textbox Name="Multi"><Value>=Fields!Qty.Value * Fields!Price.Value</Value></Textbox>
        <Textbox Name="NoField"><Value>=Now()</Value></Textbox>
        <Textbox Name="Global"><Value>=Globals!ExecutionTime</Value></Textbox>
        <Textbox Name="Derived"><Value>=First(Fields!OrderedOn.Value)</Value></Textbox>
        <Textbox Name="Param"><Value>="Report: " &amp; Parameters!Title.Value</Value></Textbox>
        <Textbox Name="Hidden"><Value>never</Value><Visibility><Hidden>true</Hidden></Visibility></Textbox>
        <Textbox Name="CondHidden"><Value>never</Value><Visibility><Hidden>=Parameters!Hide.Value</Hidden></Visibility></Textbox>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();

    // Literal "Invoice" (plain text) and a quoted expression literal.
    let lit = children.iter().find(|n| n.id.as_str() == "Lit").unwrap();
    assert_eq!(lit.kind, NodeKind::Text);
    assert_eq!(lit.text.as_deref(), Some("Invoice"));
    let quoted = children.iter().find(|n| n.id.as_str() == "Quoted").unwrap();
    assert_eq!(quoted.kind, NodeKind::Text);
    assert_eq!(quoted.text.as_deref(), Some("Total"));

    // Hidden=true objects are skipped entirely.
    assert!(children.iter().all(|n| n.id.as_str() != "Hidden"));

    // WP5: the compound lowers to a script binding — no truncated
    // approximation, and the exported HTML never sees the source text.
    let multi = children.iter().find(|n| n.id.as_str() == "Multi").unwrap();
    assert_eq!(multi.kind, NodeKind::Field);
    let expr = common::node_data_expr(&out.ir, "Multi").expect("compound lowers to a script");
    assert_eq!(expr.lang, "rhai");
    assert!(expr.source.contains("field(\"Qty\")"));
    assert!(expr.source.contains("field(\"Price\")"));
    assert!(
        common::node_by_id(&out.ir, "Multi")
            .unwrap()
            .data
            .as_ref()
            .unwrap()
            .field_path
            .is_none()
    );
    // Fieldless/print-state lower to the cursor clock: no family rows.
    assert!(losses_of(&out, "loss.formula.fieldless").is_empty());
    assert!(losses_of(&out, "loss.formula.print-state").is_empty());

    // An aggregate outside the kind list keeps its Open row (First() is not
    // one of the WP4 kinds); the lowered compound itself emits none.
    let compound = losses_of(&out, "loss.formula.compound");
    assert!(
        !compound
            .iter()
            .any(|e| e.message.as_deref().unwrap_or("").contains("'Multi'")),
        "{compound:?}"
    );
    assert!(
        compound
            .iter()
            .any(|e| e.message.as_deref().unwrap_or("").contains("'Derived'")),
        "{compound:?}"
    );

    // Parameter compounds lower too: the parameter joins fields[] from usage.
    let param = children.iter().find(|n| n.id.as_str() == "Param").unwrap();
    assert_eq!(param.kind, NodeKind::Field);
    assert!(out.ir.fields.iter().any(|f| f.path == "?Title"));

    // WP7 (docs/FORMAT.md §Visibility): the `Hidden` formula lowers to the
    // visibility guard — whole Rhai, truthy → hidden (RDL `Hidden` is the
    // suppress condition itself). No Open row, never an always-visible object.
    assert!(losses_of(&out, "loss.cond.suppress").is_empty());
    let guard = common::node_guard(&out.ir, "CondHidden")
        .expect("the conditionally hidden textbox carries a visibility guard");
    let script = guard.as_ref().expect("the guard lowers to Rhai");
    assert_eq!(script.lang, "rhai");
    assert_eq!(script.source, "param(\"Hide\")", "{:?}", script.source);
    // The guard's parameter usage joins fields[] (same rule as expressions).
    assert!(out.ir.fields.iter().any(|f| f.path == "?Hide"));
    // CE2: a usage-derived parameter is a real declaration with its prompt.
    let hide = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "?Hide")
        .expect("usage-declared parameter");
    assert_eq!(hide.prompt.as_deref(), Some("Hide"));
    assert!(losses_of(&out, "loss.param.inference").is_empty());
}

#[test]
fn fields_added_from_usage_when_undeclared() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Textbox Name="U"><Value>=Fields!Ghost.Value</Value></Textbox>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let ghost = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "Ghost")
        .expect("usage field registered");
    assert_eq!(ghost.kind, FieldType::String);
    // CE2: the usage is the declaration — no inference row survives.
    assert!(losses_of(&out, "loss.param.inference").is_empty());
}

#[test]
fn duplicate_columns_across_datasets_keep_their_namespace() {
    // CE2 (D019): field identity is (source, column). The same name in two
    // datasets stays two declarations with their own types and models — no
    // first-wins dedupe and no row.
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Lines"><Fields>
            <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
          </Fields></DataSet>
          <DataSet Name="Summary"><Fields>
            <Field Name="Qty"><TypeName>System.String</TypeName></Field>
          </Fields></DataSet>
        </DataSets>
        <Body><ReportItems><Textbox Name="T"><Value>Body</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let line = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "lines.Qty")
        .expect("Lines column");
    assert_eq!(line.kind, FieldType::Number);
    assert_eq!(line.source_id.as_deref(), Some("Lines"));
    let summary = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "summary.Qty")
        .expect("Summary column");
    assert_eq!(summary.kind, FieldType::String);
    assert_eq!(summary.source_id.as_deref(), Some("Summary"));
    assert!(losses_of(&out, "loss.format.dup-fields").is_empty());
    assert_eq!(out.ir.data_sources.len(), 2);
    assert!(out.ir.data_sources.iter().all(|s| s.model.is_some()));
}

#[test]
fn tablix_dataset_name_matches_the_model_root() {
    // D019 / DM4: `DataSetName` is the repeat's `collectionPath` and the model
    // root name of the declared source — one name, no translation layer.
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Summary"><Fields>
            <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
          </Fields></DataSet>
        </DataSets>
        <Body><ReportItems>
          <Tablix Name="T">
            <DataSetName>Summary</DataSetName>
            <TablixBody>
              <TablixColumns><TablixColumn><Width>2in</Width></TablixColumn></TablixColumns>
              <TablixRows><TablixRow><Height>0.25in</Height><TablixCells>
                <TablixCell><CellContents><Textbox Name="Q"><Value>=Fields!Qty.Value</Value></Textbox></CellContents></TablixCell>
              </TablixCells></TablixRow></TablixRows>
            </TablixBody>
          </Tablix>
        </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("tablix repeat");
    assert_eq!(repeat.collection_path, "Summary");
    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Summary")
        .expect("dataset source");
    let model = source.model.as_ref().expect("dataset model");
    assert_eq!(model.root.name, "Summary");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
}

#[test]
fn duplicate_columns_inside_one_dataset_merge_to_mixed() {
    // A repeated declaration inside one dataset is the same column declared
    // twice; the model keeps one leaf and a kind conflict is the explicit
    // `mixed` kind (the field binds as string). Namespacing across datasets is
    // CE2's row; this is the single-source merge.
    let xml = wrap_2008(
        r#"<DataSets><DataSet Name="D"><Fields>
          <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
          <Field Name="Qty"><TypeName>System.String</TypeName></Field>
        </Fields></DataSet></DataSets>
        <Body><ReportItems><Textbox Name="T"><Value>=Fields!Qty.Value</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let model = out.ir.data_sources[0]
        .model
        .as_ref()
        .expect("dataset model");
    let columns = model
        .root
        .item
        .as_ref()
        .expect("row item")
        .children
        .as_ref()
        .expect("columns");
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].name, "Qty");
    assert_eq!(columns[0].kind, rpt_core::v2::ModelKind::Mixed);
    let field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "d.Qty")
        .expect("merged column");
    assert_eq!(field.kind, FieldType::String);
}

#[test]
fn missing_type_names_default_to_string_with_note() {
    let xml = wrap_2008(
        r#"<DataSets><DataSet Name="D"><Fields>
          <Field Name="A"/><Field Name="B"/>
        </Fields></DataSet></DataSets>
        <Body><ReportItems><Textbox Name="T"><Value>=Fields!A.Value</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let types = losses_of(&out, "loss.format.field-types");
    assert!(
        types.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("2 dataset field(s) have no TypeName; typed as string")),
        "{types:?}"
    );
}

#[test]
fn static_only_tablix_maps_to_static_content() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Tablix Name="Layout">
          <TablixBody><TablixRows><TablixRow><TablixCells>
            <TablixCell><CellContents><Textbox Name="Only"><Value>Just text</Value></Textbox></CellContents></TablixCell>
          </TablixCells></TablixRow></TablixRows></TablixBody>
        </Tablix>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(common::repeats(&out.ir).is_empty());
    let children = out.ir.document.children.as_ref().unwrap();
    // Static-only tablix hoists into one section wrapping the cell text.
    assert_eq!(children[0].kind, NodeKind::Section);
    assert_eq!(
        children[0].children.as_ref().unwrap()[0].kind,
        NodeKind::Text
    );
    // Static-only tablix → static content is the final flow mapping
    // (LOSS-MAP loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.detail-static").is_empty());
}

#[test]
fn nested_tablix_becomes_nested_repeat() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Tablix Name="Outer">
          <DataSetName>Items</DataSetName>
          <TablixBody><TablixRows><TablixRow><TablixCells>
            <TablixCell><CellContents>
              <Textbox Name="N"><Value>=Fields!Name.Value</Value></Textbox>
            </CellContents></TablixCell>
            <TablixCell><CellContents>
              <Tablix Name="Inner">
                <DataSetName>Tags</DataSetName>
                <TablixBody><TablixRows><TablixRow><TablixCells>
                  <TablixCell><CellContents><Textbox Name="V"><Value>=Fields!Tag.Value</Value></Textbox></CellContents></TablixCell>
                </TablixCells></TablixRow></TablixRows></TablixBody>
              </Tablix>
            </CellContents></TablixCell>
          </TablixCells></TablixRow></TablixRows></TablixBody>
        </Tablix>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(common::repeats(&out.ir).len(), 2);
    assert!(
        common::repeats(&out.ir)
            .into_iter()
            .any(|r| r.collection_path == "Items")
    );
    assert!(
        common::repeats(&out.ir)
            .into_iter()
            .any(|r| r.collection_path == "Tags")
    );
    // Nested data region → nested repeat is the final mapping
    // (LOSS-MAP loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.detail-static").is_empty());
}

#[test]
fn mixed_page_band_maps_to_role_section() {
    let xml = wrap_2008(
        r#"<Page>
        <PageHeader><ReportItems>
          <Textbox Name="H"><Value>Header</Value></Textbox>
          <Image Name="Logo"><Source>Embedded</Source></Image>
        </ReportItems></PageHeader>
      </Page>
      <Body><ReportItems><Textbox Name="T"><Value>Body</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The page band keeps the pageHeader role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(children[1].kind, NodeKind::Text); // body textbox
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    // WP9 (docs/FORMAT.md §Images): the `<Image>` item lowers to an image
    // node; with no EmbeddedImages registry the reference does not resolve —
    // placement without data, no row.
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    let band_children = children[0].children.as_ref().unwrap();
    let logo = band_children
        .iter()
        .find(|n| n.kind == NodeKind::Image)
        .expect("the image item lowers to an image node");
    assert!(logo.image.is_none());
    assert!(out.ir.page_setup.running_header.is_none());
}

#[test]
fn page_band_drops_page_numbers_in_body_but_sets_flag_in_bands() {
    let xml = wrap_2008(
        r#"<Body><ReportItems><Textbox Name="P"><Value>=Globals!PageNumber</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.page_setup.show_page_numbers, None);
    // WP6: the body page number became a {page} template text node — no row.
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

    let with_footer = wrap_2008(
        r#"<Page><PageFooter><ReportItems><Textbox Name="P"><Value>=Globals!TotalPages</Value></Textbox></ReportItems></PageFooter></Page>
        <Body/>"#,
    );
    let out2 = import(&with_footer);
    common::validate(&out2.ir);
    // The footer token became a {pages} template text node (WP6).
    assert_eq!(out2.ir.page_setup.show_page_numbers, None);
    fn has_pages_token(node: &rpt_core::v2::Node) -> bool {
        node.text.as_deref() == Some("{pages}")
            || node
                .children
                .as_ref()
                .map(|cs| cs.iter().any(has_pages_token))
                .unwrap_or(false)
    }
    assert!(
        out2.ir
            .document
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(has_pages_token)
    );
    // WP6: the footer token node counts as mapped content — the document is
    // not empty, so the import does not fail with `import.empty-body`
    // (D018 / CE4) and no decode row is emitted.
    assert!(
        out2.ir
            .losses
            .iter()
            .all(|l| !l.catalog_id.starts_with("loss.decode")),
        "{:?}",
        out2.ir.losses
    );
}

#[test]
fn rich_text_runs_flatten() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Textbox Name="Rich">
          <Paragraphs>
            <Paragraph><TextRuns>
              <TextRun><Value>Total: </Value><Style><FontWeight>Bold</FontWeight></Style></TextRun>
              <TextRun><Value>=Fields!Name.Value</Value></TextRun>
            </TextRuns></Paragraph>
          </Paragraphs>
        </Textbox>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].kind, NodeKind::Text);
    assert_eq!(children[1].kind, NodeKind::Field);
    let rich = losses_of(&out, "loss.kind.rich-text");
    assert!(
        rich.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("rich text textboxes with expression runs flatten")),
        "{rich:?}"
    );
}

// WP9 (docs/FORMAT.md §Runs): a textbox whose paragraphs carry only literal
// runs lowers to ONE rich text node — the run tree is the content shape, the
// per-run styles ride the closed grammar, paragraph breaks become `"\n"` run
// markers, no rich-text row.
#[test]
fn literal_paragraph_runs_lower_to_runs() {
    let xml = wrap_2008(
        r#"<Body><ReportItems>
        <Textbox Name="Rich">
          <Style><FontFamily>Arial</FontFamily></Style>
          <Paragraphs>
            <Paragraph><TextRuns>
              <TextRun><Value>Total: </Value><Style><FontWeight>Bold</FontWeight><Color>#C00000</Color></Style></TextRun>
            </TextRuns></Paragraph>
            <Paragraph><TextRuns>
              <TextRun><Value>acme</Value><Style><FontStyle>Italic</FontStyle></Style></TextRun>
            </TextRuns></Paragraph>
          </Paragraphs>
        </Textbox>
      </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children.len(), 1);
    let node = &children[0];
    assert_eq!(node.kind, NodeKind::Text);
    let runs = node.runs.as_ref().expect("the content shape is runs");
    assert_eq!(runs.len(), 3); // bold run + break + italic run
    assert_eq!(runs[0].text, "Total: ");
    assert_eq!(runs[0].style.as_ref().and_then(|s| s.bold), Some(true));
    assert_eq!(
        runs[0].style.as_ref().and_then(|s| s.color.as_deref()),
        Some("#C00000")
    );
    assert_eq!(runs[1].text, "\n");
    assert_eq!(runs[2].text, "acme");
    assert_eq!(runs[2].style.as_ref().and_then(|s| s.italic), Some(true));
    // The node style inherits the textbox Style; the run overrides ride the
    // closed grammar.
    assert_eq!(
        node.style_hints
            .as_ref()
            .and_then(|s| s.font_family.as_deref()),
        Some("Arial")
    );
    assert!(losses_of(&out, "loss.kind.rich-text").is_empty());
}

// WP9 (docs/FORMAT.md §Images): `<EmbeddedImages>` payloads join `assets[]`
// and the `Image` item referencing one carries the assetId; a payload that is
// not an image keeps its row.
#[test]
fn embedded_images_lower_to_assets() {
    let tiny_png_base64 = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABywt0IAAAAAklEQVR4nGP8z8DwnwEApM4G8muMmKUAAAAASUVORK5CYII=";
    let xml = wrap_2008(&format!(
        r#"<EmbeddedImages>
        <EmbeddedImage Name="Logo" MIMEType="image/png"><ImageData>{tiny_png_base64}</ImageData></EmbeddedImage>
      </EmbeddedImages>
      <Body><ReportItems>
        <Image Name="Pic1"><Source>Embedded</Source><Value>Logo</Value></Image>
        <Image Name="Pic2"><Source>Embedded</Source><Value>Missing</Value></Image>
        <Image Name="Pic3"><Source>External</Source><Value>https://example.com/x.png</Value></Image>
      </ReportItems></Body>"#
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(common::image_sources(&out.ir).len(), 1);
    assert_eq!(
        common::data_uri_media_type(common::image_sources(&out.ir)[0]),
        Some("image/png")
    );
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children.len(), 3);
    assert!(children.iter().all(|n| n.kind == NodeKind::Image));
    assert_eq!(
        children[0]
            .image
            .as_ref()
            .unwrap()
            .source
            .as_deref()
            .unwrap(),
        common::image_sources(&out.ir)[0]
    );
    assert!(children[1].image.is_none());
    assert!(children[2].image.is_none());
    assert!(losses_of(&out, "loss.kind.image").is_empty());
}

#[test]
fn custom_page_units_parse() {
    let xml = wrap_2008(
        r#"<Page>
        <PageWidth>10cm</PageWidth>
        <PageHeight>5cm</PageHeight>
        <PageMargins><Top>2mm</Top><Left>72pt</Left><Bottom>2mm</Bottom><Right>6pc</Right></PageMargins>
      </Page>
      <Body><ReportItems><Textbox Name="T"><Value>Body</Value></Textbox></ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let ps = &out.ir.page_setup;
    match &ps.size {
        PageSize::Custom(c) => {
            assert_eq!(c.width.as_f64(), 100.0);
            assert_eq!(c.height.as_f64(), 50.0);
        }
        other => panic!("expected custom size, got {other:?}"),
    }
    assert_eq!(ps.margins.top.as_f64(), 2.0);
    assert_eq!(ps.margins.left.as_f64(), 25.4);
    assert_eq!(ps.margins.right.as_f64(), 25.4);
}

#[test]
fn unparseable_page_size_fails_the_import() {
    let xml = wrap_2008(
        r#"<Page><PageWidth>wide</PageWidth><PageHeight>29.7cm</PageHeight></Page>
        <Body><ReportItems><Textbox Name="T"><Value>x</Value></Textbox></ReportItems></Body>"#,
    );
    let error = import_rdl(xml.as_bytes(), &opts()).expect_err("a present value must parse");
    assert_eq!(error.code, "decode.value-unparseable");
    assert_eq!(error.source_ref, "Page.PageWidth");
    assert!(error.to_string().contains("PageWidth 'wide' unparseable"));
}

#[test]
fn missing_body_fails_the_import() {
    let xml = wrap_2008("<Page><PageWidth>21cm</PageWidth><PageHeight>29.7cm</PageHeight></Page>");
    let error = import_rdl(xml.as_bytes(), &opts()).expect_err("no <Body> is not a report");
    assert_eq!(error.code, "import.no-body");
    assert!(error.to_string().contains("no <Body> found"));
}

#[test]
fn invalid_xml_and_encoding_fail_with_reason() {
    let err = import_rdl(b"<Report><Body>", &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_rdl(&[0xFE, 0xFF, 0x00], &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("UTF-16"), "err: {err}");
    let err = import_rdl(&[0x80], &opts()).unwrap_err().to_string();
    assert!(err.contains("unsupported encoding"), "err: {err}");
}

#[test]
fn chart_lowers_the_defined_shape_and_shells_stay_open() {
    // A `<Chart>` carrying the closed shape (Column type, one category group
    // over a plain field, one series whose value aggregates one field)
    // lowers to a chart leaf; the empty shell (the corpus carries one) and
    // the stacked variant keep their Open rows with the payload.
    let xml = wrap_2008(&format!(
        "<Body><ReportItems>\
         <Chart Name=\"Qty\">\
           <Type>Column</Type>\
           <CategoryGroups>\
             <CategoryGroup>\
               <GroupExpressions>\
                 <GroupExpression>=Fields!Name.Value</GroupExpression>\
               </GroupExpressions>\
             </CategoryGroup>\
           </CategoryGroups>\
           <ChartSeries>\
             <DataPoints>\
               <DataPoint>\
                 <DataValues>\
                   <DataValue><Value>=Sum(Fields!Qty.Value)</Value></DataValue>\
                 </DataValues>\
               </DataPoint>\
             </DataPoints>\
           </ChartSeries>\
         </Chart>\
         <Chart Name=\"Shell\"/>\
         <Chart Name=\"Stacked\"><Type>StackedBar</Type></Chart>\
         <Chart Name=\"PieMix\">\
           <Type>Pie</Type>\
           <CategoryGroups>\
             <CategoryGroup>\
               <GroupExpressions>\
                 <GroupExpression>=Fields!Name.Value</GroupExpression>\
               </GroupExpressions>\
             </CategoryGroup>\
           </CategoryGroups>\
           <ChartSeries>\
             <DataPoints>\
               <DataPoint>\
                 <DataValues>\
                   <DataValue><Value>=Sum(Fields!Qty.Value)</Value></DataValue>\
                 </DataValues>\
               </DataPoint>\
             </DataPoints>\
           </ChartSeries>\
           <ChartSeries>\
             <DataPoints>\
               <DataPoint>\
                 <DataValues>\
                   <DataValue><Value>=Sum(Fields!Qty.Value)</Value></DataValue>\
                 </DataValues>\
               </DataPoint>\
             </DataPoints>\
           </ChartSeries>\
         </Chart>\
       </ReportItems></Body>{}",
        items_dataset()
    ));
    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);
    let node = ir
        .document
        .children
        .as_ref()
        .expect("children")
        .iter()
        .find(|n| n.kind == NodeKind::Chart)
        .expect("the defined chart lowers");
    let def = node.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, ChartKind::Bar);
    assert_eq!(def.category_path, "Name");
    assert_eq!(def.series.len(), 1);
    assert_eq!(def.series[0].path, "Qty");
    assert_eq!(def.series[0].agg, TotalKind::Sum);
    // The category/series fields join the catalog.
    for path in ["Name", "Qty"] {
        assert!(ir.fields.iter().any(|f| f.path == path), "{path}");
    }
    // The stacked variant and the multi-series pie keep their Open rows (the
    // defined chart has none); the empty shell lowers to the explicit empty
    // chart (D018 / CE6), so it carries no ledger row.
    let charts = losses_of(&out, "loss.kind.chart");
    assert_eq!(charts.len(), 2, "{charts:?}");
    assert!(charts.iter().all(|e| e.source_ref != "Qty"), "{charts:?}");
    assert!(charts.iter().all(|e| e.source_ref != "Shell"), "{charts:?}");
    let shell = ir
        .document
        .children
        .as_ref()
        .expect("children")
        .iter()
        .find(|n| n.id.as_str() == "Shell")
        .expect("the empty shell lowers");
    assert_eq!(shell.kind, NodeKind::Chart);
    assert!(
        shell.chart.as_ref().is_some_and(|def| def.empty),
        "{:?}",
        shell.chart
    );
    assert!(
        charts.iter().any(|e| e.source_ref == "Stacked"
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("no type the closed set lowers")),
        "{charts:?}"
    );
    assert!(
        charts.iter().any(|e| e.source_ref == "PieMix"
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("pie with 2 series")),
        "{charts:?}"
    );
}

// --- Case sensitivity (RDL/SSRS identifiers are case-sensitive) -------------

#[test]
fn case_sensitive_references_preserve_declared_case_and_dedupe_exact_fields() {
    // MS-RDL Field.Name / DataSet.Name are case-sensitive identifiers and SSRS
    // rejects wrong-case `Fields!` references; exact references keep the
    // declared spelling and project one catalog entry per declared column.
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Items"><Fields>
            <Field Name="Name"><TypeName>System.String</TypeName></Field>
            <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
            <Field Name="Category"><TypeName>System.String</TypeName></Field>
          </Fields></DataSet>
        </DataSets>
        <Body><ReportItems>
          <Tablix Name="T">
            <DataSetName>Items</DataSetName>
            <TablixBody>
              <TablixColumns>
                <TablixColumn><Width>1in</Width></TablixColumn>
                <TablixColumn><Width>1in</Width></TablixColumn>
                <TablixColumn><Width>1in</Width></TablixColumn>
              </TablixColumns>
              <TablixRows><TablixRow><Height>0.25in</Height><TablixCells>
                <TablixCell><CellContents><Textbox Name="VName"><Value>=Fields!Name.Value</Value></Textbox></CellContents></TablixCell>
                <TablixCell><CellContents><Textbox Name="VQty"><Value>=Fields!Qty.Value</Value></Textbox></CellContents></TablixCell>
                <TablixCell><CellContents><Textbox Name="VQty2"><Value>=Fields!Qty.Value</Value></Textbox></CellContents></TablixCell>
              </TablixCells></TablixRow></TablixRows>
            </TablixBody>
            <TablixRowHierarchy><TablixMembers><TablixMember>
              <Group Name="ByCategory"><GroupExpressions><GroupExpression>=Fields!Category.Value</GroupExpression></GroupExpressions></Group>
            </TablixMember></TablixMembers></TablixRowHierarchy>
          </Tablix>
          <Textbox Name="RootQty"><Value>=Fields!Qty.Value</Value></Textbox>
        </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("tablix repeat");
    assert_eq!(repeat.collection_path, "Items");
    assert_eq!(repeat.alias, "items");
    assert_eq!(common::node_data_path(&out.ir, "VName"), Some("items.Name"));
    assert_eq!(common::node_data_path(&out.ir, "VQty"), Some("items.Qty"));
    assert_eq!(common::node_data_path(&out.ir, "VQty2"), Some("items.Qty"));
    assert_eq!(common::node_data_path(&out.ir, "RootQty"), Some("Qty"));
    assert_eq!(repeat.groups[0].key_path, "Category");
    let root = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "Qty")
        .expect("root field");
    assert_eq!(root.kind, FieldType::Number);
    let qty_fields: Vec<_> = out
        .ir
        .fields
        .iter()
        .filter(|f| f.path.eq_ignore_ascii_case("items.Qty"))
        .collect();
    assert_eq!(qty_fields.len(), 1, "{:?}", out.ir.fields);
    assert_eq!(qty_fields[0].path, "items.Qty");
    assert_eq!(qty_fields[0].kind, FieldType::Number);
    assert_eq!(qty_fields[0].source_id.as_deref(), Some("Items"));
    assert_eq!(qty_fields[0].model_path.as_deref(), Some("Items.Qty"));
}

#[test]
fn case_sensitive_field_references_are_not_canonicalized_onto_declared_columns() {
    // `Qty` and `qty` are distinct case-sensitive declarations; `QTY` matches
    // neither and stays a usage-declared field under its authored spelling.
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Items"><Fields>
            <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
            <Field Name="qty"><TypeName>System.String</TypeName></Field>
          </Fields></DataSet>
        </DataSets>
        <Body><ReportItems>
          <Tablix Name="T">
            <DataSetName>Items</DataSetName>
            <TablixBody>
              <TablixColumns>
                <TablixColumn><Width>1in</Width></TablixColumn>
                <TablixColumn><Width>1in</Width></TablixColumn>
                <TablixColumn><Width>1in</Width></TablixColumn>
              </TablixColumns>
              <TablixRows><TablixRow><Height>0.25in</Height><TablixCells>
                <TablixCell><CellContents><Textbox Name="ExactUpper"><Value>=Fields!Qty.Value</Value></Textbox></CellContents></TablixCell>
                <TablixCell><CellContents><Textbox Name="ExactLower"><Value>=Fields!qty.Value</Value></Textbox></CellContents></TablixCell>
                <TablixCell><CellContents><Textbox Name="WrongCase"><Value>=Fields!QTY.Value</Value></Textbox></CellContents></TablixCell>
              </TablixCells></TablixRow></TablixRows>
            </TablixBody>
          </Tablix>
          <Textbox Name="RootExact"><Value>=Fields!Qty.Value</Value></Textbox>
          <Textbox Name="RootWrong"><Value>=Fields!QTY.Value</Value></Textbox>
        </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::node_data_path(&out.ir, "ExactUpper"),
        Some("items.Qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "ExactLower"),
        Some("items.qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "WrongCase"),
        Some("items.QTY")
    );
    assert_eq!(common::node_data_path(&out.ir, "RootExact"), Some("Qty"));
    assert_eq!(common::node_data_path(&out.ir, "RootWrong"), Some("QTY"));

    let field = |path: &str| out.ir.fields.iter().find(|f| f.path == path);
    let upper = field("items.Qty").expect("declared upper field");
    assert_eq!(upper.kind, FieldType::Number);
    assert_eq!(upper.source_id.as_deref(), Some("Items"));
    assert_eq!(upper.model_path.as_deref(), Some("Items.Qty"));
    let lower = field("items.qty").expect("declared lower field");
    assert_eq!(lower.kind, FieldType::String);
    assert_eq!(lower.source_id.as_deref(), Some("Items"));
    assert_eq!(lower.model_path.as_deref(), Some("Items.qty"));
    // The wrong-case usage is its own field — never folded onto Qty/qty.
    let wrong = field("items.QTY").expect("usage-declared wrong-case field");
    assert_eq!(wrong.kind, FieldType::String);
    assert_eq!(wrong.source_id.as_deref(), Some("Items"));
    assert_eq!(wrong.model_path.as_deref(), Some("Items.QTY"));
    assert_eq!(field("Qty").expect("root exact").kind, FieldType::Number);
    assert_eq!(
        field("QTY").expect("root wrong-case").kind,
        FieldType::String
    );
    assert_eq!(field("QTY").unwrap().source_id, None);
}

#[test]
fn case_sensitive_dataset_reference_is_not_mapped_to_a_declared_dataset() {
    // Tablix.DataSetName must equal DataSet.Name exactly; `items` does not
    // match the declared `Items` dataset and is declared on demand instead.
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Items"><Fields>
            <Field Name="Qty"><TypeName>System.Int32</TypeName></Field>
          </Fields></DataSet>
        </DataSets>
        <Body><ReportItems>
          <Tablix Name="T">
            <DataSetName>items</DataSetName>
            <TablixBody>
              <TablixColumns><TablixColumn><Width>1in</Width></TablixColumn></TablixColumns>
              <TablixRows><TablixRow><Height>0.25in</Height><TablixCells>
                <TablixCell><CellContents><Textbox Name="V"><Value>=Fields!Qty.Value</Value></Textbox></CellContents></TablixCell>
              </TablixCells></TablixRow></TablixRows>
            </TablixBody>
          </Tablix>
        </ReportItems></Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("tablix repeat");
    assert_eq!(repeat.collection_path, "items");
    assert_ne!(repeat.collection_path, "Items");
    assert_eq!(repeat.alias, "items2");
    assert!(
        out.ir.data_sources.iter().any(|s| s.id == "Items")
            && out.ir.data_sources.iter().any(|s| s.id == "items")
    );
    // The wrong-case dataset binds its own usage-declared String column, not
    // the declared `Items.Qty` Number column.
    assert_eq!(common::node_data_path(&out.ir, "V"), Some("items2.Qty"));
    let wrong = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "items2.Qty")
        .expect("usage-declared field on the on-demand dataset");
    assert_eq!(wrong.kind, FieldType::String);
    assert_eq!(wrong.source_id.as_deref(), Some("items"));
    assert_eq!(wrong.model_path.as_deref(), Some("items.Qty"));
    let declared = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "items.Qty")
        .expect("declared Items column");
    assert_eq!(declared.kind, FieldType::Number);
    assert_eq!(declared.source_id.as_deref(), Some("Items"));
    assert_eq!(declared.model_path.as_deref(), Some("Items.Qty"));
}

#[test]
fn ce3_variables_gauge_and_custom_item_disposition() {
    let xml = wrap_2008(
        r#"<DataSets>
          <DataSet Name="Items">
            <Fields>
              <Field Name="Region"><DataField>Region</DataField><TypeName>System.String</TypeName></Field>
              <Field Name="Score"><DataField>Score</DataField><TypeName>System.Int32</TypeName></Field>
            </Fields>
          </DataSet>
        </DataSets>
        <Variables>
          <Variable Name="Title"><Value>=Fields!Region.Value</Value></Variable>
          <Variable Name="Unused"><Value>=42</Value></Variable>
        </Variables>
        <Body>
          <ReportItems>
            <GaugePanel Name="G1">
              <GaugeMember>
                <Gauge>
                  <GaugeType>Radial</GaugeType>
                  <Scales><Scale><Minimum>0</Minimum><Maximum>100</Maximum></Scale></Scales>
                  <Pointers><Pointer><PointerValue>=Fields!Score.Value</PointerValue></Pointer></Pointers>
                </Gauge>
              </GaugeMember>
            </GaugePanel>
            <CustomReportItem Name="Custom1"><Type>ThirdParty.Control</Type></CustomReportItem>
          </ReportItems>
          <Height>100pt</Height>
        </Body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.variables.len(), 2, "{:?}", out.ir.variables);
    let mut kinds = Vec::new();
    out.ir
        .document
        .for_each_node(&mut |node| kinds.push(node.kind));
    assert!(kinds.contains(&NodeKind::Gauge), "{kinds:?}");
    assert!(
        losses_of(&out, "loss.formula.variables").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let custom = out
        .ir
        .losses
        .iter()
        .find(|loss| loss.source_ref.contains("Custom1"))
        .expect("the custom report item carries a ledger row");
    assert_eq!(custom.status, rpt_core::LossStatus::OutOfScope);
    assert!(
        custom
            .message
            .as_deref()
            .unwrap_or("")
            .starts_with("foreignRuntime:"),
        "{:?}",
        custom.message
    );
}
