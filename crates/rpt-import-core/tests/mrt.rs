mod common;

use rpt_core::v2::{BarcodeSymbology, ChartKind, FieldType};
use rpt_core::{NodeKind, PageSize, PresetSize, TotalKind};
use rpt_import_core::{ImportedProject, MrtImportOptions, import_mrt, probe_mrt};

fn opts() -> MrtImportOptions {
    MrtImportOptions {
        source_name: "test.mrt".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_mrt(xml.as_bytes(), &opts()).expect("valid MRT fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// mrt; every loss assertion goes through ir.losses by catalogId.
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

fn wrap(inner: &str) -> String {
    format!(
        r#"<StiSerializer version="1.02" type="Net" application="StiReport">{inner}</StiSerializer>"#
    )
}

#[test]
fn column_alias_names_the_model_column() {
    // D019 / DM4: Stimulsoft's `<Column Alias>` is the row property the report
    // binds, so it names the model segment and keeps the declared type.
    let xml = wrap(
        r#"<Dictionary>
          <DataSources isList="true" count="1">
            <Orders Ref="3" type="DataTableSource" isKey="true">
              <Alias>Orders</Alias>
              <Columns isList="true" count="2">
                <Column Name="CUSTOMER" Alias="Customer" Type="System.String"/>
                <Column Name="TOTAL" Alias="Amount" Type="System.Decimal"/>
              </Columns>
              <Name>Orders</Name>
            </Orders>
          </DataSources>
        </Dictionary>
        <Pages isList="true" count="1">
          <Page1 Ref="4" type="Page" isKey="true">
            <Components isList="true" count="1">
              <DataBand1 Ref="5" type="DataBand" isKey="true">
                <Name>DataBand1</Name>
                <DataSourceName>Orders</DataSourceName>
                <Components isList="true" count="1">
                  <Text1 type="Text" isKey="true">
                    <Name>T</Name>
                    <Text>{Orders.Customer}</Text>
                  </Text1>
                </Components>
              </DataBand1>
            </Components>
          </Page1>
        </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let model = out.ir.data_sources[0]
        .model
        .as_ref()
        .expect("dictionary model");
    let columns = model
        .root
        .item
        .as_ref()
        .expect("row item")
        .children
        .as_ref()
        .expect("columns");
    assert_eq!(columns[0].name, "Customer");
    assert_eq!(columns[0].kind, rpt_core::v2::ModelKind::String);
    assert_eq!(columns[1].name, "Amount");
    assert_eq!(columns[1].kind, rpt_core::v2::ModelKind::Number);
    let customer = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "orders.Customer")
        .expect("aliased column");
    assert_eq!(customer.model_path.as_deref(), Some("Orders.Customer"));
}

#[test]
fn probe_accepts_mrt_and_rejects_other_xml() {
    assert!(probe_mrt(wrap("<Pages/>").as_bytes()).is_ok());
    assert!(!probe_mrt("<html><body/></html>".as_bytes()).is_ok());
    let reason = probe_mrt("<html><body/></html>".as_bytes()).unwrap_err();
    assert!(
        reason.contains("neither XML StiSerializer nor JSON report"),
        "reason: {reason}"
    );
    // An XML container without the StiSerializer root is not a Stimulsoft file.
    let reason = probe_mrt("<Report><Pages/></Report>".as_bytes()).unwrap_err();
    assert!(
        reason.contains("neither XML StiSerializer nor JSON report"),
        "reason: {reason}"
    );
    assert!(probe_mrt(b"not xml at all").is_err());
    assert!(probe_mrt(&[0x80]).is_err());
}

#[test]
fn probe_decodes_bom() {
    let bom = format!("\u{feff}{}", wrap("<Pages/>"));
    assert!(probe_mrt(bom.as_bytes()).is_ok());
}

#[test]
fn imports_end_to_end() {
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
      <Dictionary Ref="1" type="Dictionary" isKey="true">
        <Databases isList="true" count="1">
          <Demo type="StiXmlDatabase" isKey="true"><Name>Demo</Name></Demo>
        </Databases>
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="5">
              <value>CompanyName,System.String</value>
              <value>ContactName,System.String</value>
              <value>Units,System.Int32</value>
              <value>Joined,System.DateTime</value>
              <value>Active,System.Boolean</value>
            </Columns>
          </Customers>
        </DataSources>
        <Variables isList="true" count="2">
          <value>Params,NameVar,NameVar,,System.String,_x0022_literal_x0022_,False,True,False,False</value>
          <Var2 type="StiVariable" isKey="true">
            <Name>Var2</Name>
            <Type>System.String</Type>
            <Value>{Customers.ContactName}</Value>
          </Var2>
        </Variables>
        <Relations isList="true" count="0" />
        <Resources isList="true" count="0" />
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 Ref="4" type="Page" isKey="true">
          <PageWidth>850</PageWidth>
          <PageHeight>1100</PageHeight>
          <Margins>40,40,40,40</Margins>
          <Components isList="true" count="6">
            <ReportTitleBand1 Ref="7" type="ReportTitleBand" isKey="true">
              <Name>ReportTitleBand1</Name>
              <Components isList="true" count="3">
                <Text20 Ref="8" type="Text" isKey="true">
                  <Name>Text20</Name>
                  <Font>Segoe UI,21.75,Bold,Point,False,204</Font>
                  <Text>Simple List</Text>
                  <TextBrush>[158:158:158]</TextBrush>
                  <HorAlignment>Right</HorAlignment>
                </Text20>
                <Text21 type="Text" isKey="true">
                  <Name>Text21</Name>
                  <Text>{NameVar}</Text>
                </Text21>
                <Image1 type="Image" isKey="true"><Name>Logo</Name></Image1>
              </Components>
            </ReportTitleBand1>
            <PageHeaderBand1 type="PageHeaderBand" isKey="true">
              <Name>PageHeaderBand1</Name>
              <Components isList="true" count="2">
                <Text1 type="Text" isKey="true"><Name>TextHdr</Name><Text>Monthly report</Text></Text1>
                <Text2 type="Text" isKey="true"><Name>TextPage</Name><Text>{PageNumber}</Text></Text2>
              </Components>
            </PageHeaderBand1>
            <HeaderBand1 type="HeaderBand" isKey="true">
              <Name>HeaderBand1</Name>
              <Components isList="true" count="1">
                <Text3 type="Text" isKey="true"><Name>TextCol</Name><Text>Company</Text><Brush>[77:182:172]</Brush></Text3>
              </Components>
            </HeaderBand1>
            <DataBand1 Ref="17" type="DataBand" isKey="true">
              <Name>DataBand1</Name>
              <DataSourceName>Customers</DataSourceName>
              <Components isList="true" count="5">
                <Text4 Ref="18" type="Text" isKey="true">
                  <Name>Text4</Name>
                  <Text>{Customers.CompanyName}</Text>
                </Text4>
                <Text5 type="Text" isKey="true">
                  <Name>Text5</Name>
                  <Text>{Sum(Customers.Units)}</Text>
                  <HorAlignment>Right</HorAlignment>
                </Text5>
                <Text6 type="Text" isKey="true">
                  <Name>Text6</Name>
                  <Text>{Var2}</Text>
                </Text6>
                <Text7 type="Text" isKey="true">
                  <Name>Text7</Name>
                  <Text>{Customers.Units} * {Customers.Units}</Text>
                </Text7>
                <Text8 type="Text" isKey="true">
                  <Name>Text8</Name>
                  <Text>{ReportDescription}</Text>
                </Text8>
              </Components>
            </DataBand1>
            <GroupHeaderBand1 type="GroupHeaderBand" isKey="true">
              <Name>GroupHeaderBand1</Name>
              <Condition>{Customers.CompanyName}</Condition>
              <Components isList="true" count="1">
                <Text9 type="Text" isKey="true"><Name>TextGroup</Name><Text>Group content</Text></Text9>
              </Components>
            </GroupHeaderBand1>
            <PageFooterBand1 Ref="5" type="PageFooterBand" isKey="true">
              <Name>PageFooterBand1</Name>
              <Components isList="true" count="2">
                <Text10 type="Text" isKey="true"><Name>TextFoot</Name><Text>{Customers.CompanyName}</Text></Text10>
                <Text11 type="Text" isKey="true"><Name>TextNofM</Name><Text>{PageNofM}</Text></Text11>
              </Components>
            </PageFooterBand1>
          </Components>
        </Page1>
      </Pages>"#,
    );

    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: 850x1100 hundredths of inch = 215.9x279.4mm → Letter; margins L,T,R,B.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 10.2);
    assert_eq!(ir.page_setup.margins.left.as_f64(), 10.2);

    // Fields: typed columns + alias-prefixed row fields.
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Units" && f.kind == FieldType::Number)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Joined" && f.kind == FieldType::Date)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Active" && f.kind == FieldType::Boolean)
    );
    assert!(ir.fields.iter().any(|f| f.path == "customers.CompanyName"));

    // Page bands → role sections; the WP6 `{page}` template token replaces the
    // bool (page-number tokens render via the runtime cursor).
    assert_eq!(ir.page_setup.show_page_numbers, None);
    assert!(ir.page_setup.running_header.is_none());

    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Customers");
    assert_eq!(repeat.alias, "customers");
    assert!(common::data_paths(ir).contains(&"customers.CompanyName"));
    // The `{Sum(Customers.Units)}` aggregate is a `totals[]` display node
    // without data (WP4).
    assert!(!common::data_paths(ir).contains(&"customers.Units"));
    // D018 / CE3: the `Var2` usage is the `variable("Var2")` engine call; the
    // definition itself carries the field reference.
    let var2 = ir
        .variables
        .iter()
        .find(|variable| variable.name == "Var2")
        .expect("Var2 is a first-class definition");
    assert!(var2.expr.source.contains("ContactName"), "{var2:?}");

    // Body order follows the page components: title section, page header role,
    // HeaderBand section, DataBand repeat, GroupHeader section, page footer role.
    let children = ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section); // ReportTitleBand
    let title = children[0].children.as_ref().unwrap();
    // WP5: the constant-value variable usage lowers to a script binding;
    // WP9: the Image component lowers to an image node (placement without
    // data — the fixture carries no bytes, no row).
    assert_eq!(title.len(), 3);
    assert_eq!(title[0].kind, NodeKind::Text);
    let hints = title[0].style_hints.as_ref().unwrap();
    assert_eq!(hints.font_family.as_deref(), Some("Segoe UI"));
    assert_eq!(hints.font_size, Some(21.8));
    assert_eq!(hints.bold, Some(true));
    assert_eq!(hints.color.as_deref(), Some("rgb(158, 158, 158)"));
    assert_eq!(
        hints.h_align.map(|a| match a {
            rpt_core::HAlign::Left => "left",
            rpt_core::HAlign::Center => "center",
            rpt_core::HAlign::Right => "right",
            rpt_core::HAlign::Justify => "justify",
        }),
        Some("right")
    );
    assert_eq!(children[1].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(children[2].kind, NodeKind::Section); // HeaderBand (data header)
    assert_eq!(
        children[2].children.as_ref().unwrap()[0]
            .style_hints
            .as_ref()
            .unwrap()
            .background
            .as_deref(),
        Some("rgb(77, 182, 172)")
    );
    assert_eq!(children[3].kind, NodeKind::Repeat);
    let repeat_children = children[3].children.as_ref().unwrap();
    // WP5: the compound text and the variable usage lower to bindings —
    // only the description token (no cursor alias) drops.
    assert_eq!(repeat_children.len(), 4);
    // WP8: the group band lowered into the repeat's groups — it is not a body
    // section anymore; the page footer follows the repeat directly.
    // Page footer → role section: the CompanyName binding survives, the
    // PageNofM token became the WP6 template.
    assert_eq!(children[4].role, Some(rpt_core::v2::Role::PageFooter));
    let footer_items = children[4].children.as_ref().unwrap();
    // WP6: the footer carries the binding and the {page} / {pages} token.
    assert_eq!(footer_items.len(), 2);
    assert!(
        footer_items
            .iter()
            .any(|n| n.text.as_deref() == Some("{page} / {pages}"))
    );
    // Outside a data band the binding keeps the declared source path
    // (`Customers.CompanyName`): the source head is part of the absolute path.
    assert!(common::data_paths(ir).contains(&"Customers.CompanyName"));

    let connections = losses_of(&out, "loss.data.connections");
    assert!(
        messages(&connections)
            .iter()
            .any(|m| m.contains("database connections and execution stay with the host")),
        "{connections:?}"
    );
    let variables = losses_of(&out, "loss.formula.variables");
    // WP5: usages resolve individually (Var2 → exact field, NameVar → script);
    // only unused definitions keep rows — both are used here.
    assert!(variables.is_empty(), "{variables:?}");
    // WP9: the Logo Image component lowers to an image node — the kind rows
    // are gone.
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    // WP8 (docs/FORMAT.md §Groups): the group key and band lower into the
    // repeat's `groups[]` — no ledger rows remain (the old "IR v0 has no
    // groups" rows are gone).
    let grouped = common::first_repeat(&out.ir).expect("the data band repeat lowers");
    assert_eq!(grouped.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(grouped.groups[0].key_path, "Customers.CompanyName");
    assert!(grouped.groups[0].header.is_some());
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
    // The Sum aggregate lowers into totals[] (D014 / WP4): no summary row.
    let summaries = losses_of(&out, "loss.total.summary");
    assert!(summaries.is_empty(), "{summaries:?}");
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(out.ir.totals[0].field_path, "Customers.Units");
    // WP5: both variable usages resolve into the IR — Var2 binds its field
    // exactly, NameVar lowers to a script; the variable family keeps no row.
    assert!(variables.is_empty(), "{variables:?}");
    let compound = losses_of(&out, "loss.formula.compound");
    // WP5: the compound text lowers to a script; only the description token
    // (print-state, no alias) keeps an Open row.
    assert!(compound.is_empty(), "{compound:?}");
    assert!(
        losses_of(&out, "loss.formula.print-state").iter().any(|m| m
            .message
            .as_deref()
            .unwrap_or("")
            .contains("'{ReportDescription}' dropped")),
        "{:?}",
        losses_of(&out, "loss.formula.print-state")
    );
    // D018 / CE3: the Var2 usage is the engine call; the definition carries
    // the field reference.
    assert!(
        ir.variables
            .iter()
            .any(|variable| variable.name == "Var2"
                && variable.expr.source.contains("ContactName")),
        "{:?}",
        ir.variables
    );
    let scripts: Vec<&rpt_core::Expr> = common::data_exprs(ir);
    assert!(
        scripts
            .iter()
            .any(|e| e.source.contains("field(\"customers.Units\")")),
        "{scripts:?}"
    );
    // Geometry closes into frames (WP3): the flattening note no longer exists.
    assert!(losses_of(&out, "loss.geometry.positions").is_empty());
    assert!(losses_of(&out, "loss.band.page-joined").is_empty());
    // ReportUnit present → no unit diagnostic.
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.code == "decode.unit-default"),
        "{:?}",
        out.diagnostics
    );
}

#[test]
fn page_setup_units_and_fallbacks() {
    // Centimeters: A4 21.01x29.69cm snaps to A4.
    let cm = import(&wrap(
        r#"<ReportUnit>Centimeters</ReportUnit>
        <Pages><Page1 type="Page" isKey="true">
          <PageWidth>21.01</PageWidth><PageHeight>29.69</PageHeight>
          <Components isList="true" count="1">
            <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Body</Text></Text1>
          </Components>
        </Page1></Pages>"#,
    ));
    assert_eq!(cm.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert!(
        !messages(&losses_of(&cm, "loss.geometry.extra-pages"))
            .iter()
            .any(|m| m.contains("extra page(s)"))
    );

    // Missing ReportUnit → the format default (hundredths of inch) is a typed
    // warning, never a coverage row.
    let no_unit = import(&wrap(
        r#"<Pages><Page1 type="Page" isKey="true">
          <PageWidth>850</PageWidth><PageHeight>1100</PageHeight>
          <Components isList="true" count="1">
            <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Body</Text></Text1>
          </Components>
        </Page1></Pages>"#,
    ));
    assert!(
        no_unit
            .diagnostics
            .iter()
            .any(|d| d.code == "decode.unit-default"
                && d.message
                    .contains("ReportUnit missing; hundredths of inch assumed")),
        "{:?}",
        no_unit.diagnostics
    );

    // PaperSize when no width/height.
    let paper = import(&wrap(
        r#"<Pages><Page1 type="Page" isKey="true"><PaperSize>Letter</PaperSize>
          <Components isList="true" count="1">
            <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Body</Text></Text1>
          </Components></Page1></Pages>"#,
    ));
    assert_eq!(
        paper.ir.page_setup.size,
        PageSize::Preset(PresetSize::Letter)
    );

    // An unknown paper size is malformed: the import fails loudly.
    let bad_paper = import_mrt(
        wrap(
            r#"<Pages><Page1 type="Page" isKey="true"><PaperSize>Roll</PaperSize>
          <Components isList="true" count="1">
            <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Body</Text></Text1>
          </Components></Page1></Pages>"#,
        )
        .as_bytes(),
        &opts(),
    )
    .expect_err("an unknown paper size fails");
    assert_eq!(bad_paper.code, "decode.value-unsupported");

    // Extra pages flow into the same document (reported).
    let extras = import(&wrap(
        r#"<Pages>
          <Page1 type="Page" isKey="true"><Components isList="true" count="1">
            <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Body</Text></Text1>
          </Components></Page1>
          <Page2 type="Page" isKey="true"><Components isList="true" count="1">
            <Text2 type="Text" isKey="true"><Name>T2</Name><Text>More</Text></Text2>
          </Components></Page2>
        </Pages>"#,
    ));
    let extras_pages = losses_of(&extras, "loss.geometry.extra-pages");
    assert!(
        messages(&extras_pages)
            .iter()
            .any(|m| m.contains("1 extra page(s) flow into the same document")),
        "{extras_pages:?}"
    );
}

#[test]
fn loose_components_and_unknown_types() {
    let xml = wrap(
        r#"<Pages><Page1 type="Page" isKey="true">
        <Components isList="true" count="3">
          <Text1 type="Text" isKey="true"><Name>T1</Name><Text>Loose text</Text></Text1>
          <Chart1 type="Chart" isKey="true"><Name>Chart1</Name></Chart1>
          <Panel1 type="Panel" isKey="true"><Name>Panel1</Name>
            <Components isList="true" count="1">
              <Text2 type="Text" isKey="true"><Name>T2</Name><Text>Panel text</Text></Text2>
            </Components>
          </Panel1>
        </Components>
      </Page1></Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // Loose components collect into one page-content section (panel nests inside).
    assert_eq!(children[0].kind, NodeKind::Section);
    let loose = children[0].children.as_ref().unwrap();
    assert_eq!(loose.len(), 3); // text + empty chart + panel section
    assert_eq!(loose[0].kind, NodeKind::Text);
    assert_eq!(loose[1].kind, NodeKind::Chart); // empty shell lowers (CE6)
    assert_eq!(loose[2].kind, NodeKind::Section);
    // Loose components → body section is the final flow mapping (LOSS-MAP
    // loss.band.static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.static").is_empty());
    let charts = losses_of(&out, "loss.kind.chart");
    assert!(charts.is_empty(), "{charts:?}");
    assert!(
        out.diagnostics
            .iter()
            .all(|d| d.code == "decode.unit-default"
                || d.code == "decode.page-default"
                || d.code == "decode.chart-empty"),
        "{:?}",
        out.diagnostics
    );

    // D018 / CE4: an unknown component type is malformed — the import fails
    // with a precise code, never a silent drop.
    let unknown = wrap(
        r#"<Pages><Page1 type="Page" isKey="true">
        <Components isList="true" count="1">
          <Mystery type="UnknownThing" isKey="true"><Name>G1</Name></Mystery>
        </Components>
      </Page1></Pages>"#,
    );
    let error = import_mrt(unknown.as_bytes(), &opts()).expect_err("an unknown component fails");
    assert_eq!(error.code, "decode.construct-unknown");

    // D018 / CE3: a gauge with no value fails the import loudly.
    let empty_gauge = wrap(
        r#"<Pages isList="true" count="1"><Page1 type="Page" isKey="true">
          <PageWidth>850</PageWidth><PageHeight>1100</PageHeight>
          <Components isList="true" count="1">
            <Mystery type="Gauge" isKey="true"><Name>G1</Name></Mystery>
          </Components>
        </Page1></Pages>"#,
    );
    let error = import_mrt(empty_gauge.as_bytes(), &opts()).unwrap_err();
    assert!(error.to_string().contains("gauge 'G1'"), "{error}");
}

#[test]
fn conditional_styles_and_expressions_are_reported() {
    let xml = wrap(
        r#"<Pages><Page1 type="Page" isKey="true">
        <Components isList="true" count="1">
          <DataBand1 type="DataBand" isKey="true">
            <Name>DataBand1</Name>
            <DataSourceName>Customers</DataSourceName>
            <Sort isList="true" count="1"><value>Customers.Name,Ascending</value></Sort>
            <Components isList="true" count="1">
              <Text1 type="Text" isKey="true">
                <Name>T1</Name>
                <Text>{Customers.CompanyName}</Text>
                <Conditions isList="true" count="1">
                  <Condition1 type="StiCondition" isKey="true"><Expression>1 == 1</Expression></Condition1>
                </Conditions>
                <Expressions isList="true" count="1">
                  <value>Value</value>
                </Expressions>
              </Text1>
            </Components>
          </DataBand1>
        </Components>
      </Page1></Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let conditional = losses_of(&out, "loss.style.conditional");
    assert!(
        messages(&conditional)
            .iter()
            .any(|m| m.contains("conditional styling (Conditions) ignored")),
        "{conditional:?}"
    );
    let print_state = losses_of(&out, "loss.formula.print-state");
    assert!(
        messages(&print_state)
            .iter()
            .any(|m| m.contains("per-token expressions (Expressions) ignored")),
        "{print_state:?}"
    );
    let sorts = losses_of(&out, "loss.group.sort");
    assert!(
        messages(&sorts)
            .iter()
            .any(|m| m.contains("data band sorting dropped")),
        "{sorts:?}"
    );
}

#[test]
fn undeclared_sources_declare_their_columns() {
    let xml = wrap(
        r#"<Pages><Page1 type="Page" isKey="true">
        <Components isList="true" count="1">
          <DataBand1 type="DataBand" isKey="true">
            <Name>DataBand1</Name>
            <DataSourceName>Orders</DataSourceName>
            <Components isList="true" count="2">
              <Text1 type="Text" isKey="true"><Name>T1</Name><Text>{Orders.Ghost}</Text></Text1>
              <Text2 type="Text" isKey="true"><Name>T2</Name><Text>{Orders.Lines.Ghost}</Text></Text2>
            </Components>
          </DataBand1>
        </Components>
      </Page1></Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    // CE2: an undeclared source and its columns are declared from usage; the
    // relation path stays whole (`orders.Lines.Ghost`) and nests in the model.
    assert!(out.ir.fields.iter().any(|f| f.path == "orders.Ghost"));
    let nested = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "orders.Lines.Ghost")
        .expect("relation field");
    assert_eq!(nested.model_path.as_deref(), Some("Orders.Lines.Ghost"));
    assert!(losses_of(&out, "loss.data.relations").is_empty());
    assert!(losses_of(&out, "loss.param.inference").is_empty());
    let model = out.ir.data_sources[0].model.as_ref().expect("usage model");
    let item = model.root.item.as_ref().expect("row item");
    let lines = item
        .children
        .as_ref()
        .unwrap()
        .iter()
        .find(|n| n.name == "Lines")
        .expect("relation object");
    assert_eq!(lines.kind, rpt_core::v2::ModelKind::Object);
}

#[test]
fn imports_json_serialization() {
    let json = r#"{
      "ReportVersion": "2024.1.3.0",
      "ReportGuid": "f03a980d5f894a3a94b9a217d9a39cfa",
      "ReportName": "Simple List",
      "ReportDescription": "Neutral JSON sample",
      "Dictionary": {
        "DataSources": {
          "0": {
            "Ident": "StiDataTableSource",
            "Name": "Customers",
            "Alias": "Customers",
            "Columns": {
              "0": { "Name": "CompanyName", "Type": "System.String" },
              "1": { "Name": "Units", "Type": "System.Int32" },
              "2": { "Name": "Joined", "Type": "System.DateTime" }
            }
          }
        },
        "Variables": {
          "0": {
            "Ident": "StiVariable",
            "Name": "Var1",
            "Type": "System.String",
            "Value": "{Customers.CompanyName}"
          }
        }
      },
      "Pages": {
        "0": {
          "Ident": "StiPage",
          "Name": "Page1",
          "PageWidth": 21.0,
          "PageHeight": 29.7,
          "Margins": { "Left": 1.0, "Right": 1.0, "Top": 1.0, "Bottom": 1.0 },
          "Components": {
            "0": {
              "Ident": "StiPageHeaderBand",
              "Name": "PageHeaderBand1",
              "Components": {
                "0": {
                  "Ident": "StiText",
                  "Name": "Text1",
                  "Text": { "Value": "{PageNofM}" },
                  "Font": ";9;;",
                  "TextBrush": "solid:102,77,38"
                }
              }
            },
            "1": {
              "Ident": "StiDataBand",
              "Name": "DataBand1",
              "DataSourceName": "Customers",
              "Components": {
                "0": {
                  "Ident": "StiText",
                  "Name": "Text2",
                  "Text": { "Value": "{Customers.CompanyName}" },
                  "Font": ";9;;",
                  "TextBrush": "solid:102,77,38"
                },
                "1": {
                  "Ident": "StiText",
                  "Name": "Text3",
                  "Text": { "Value": "{Sum(Customers.Units)}" },
                  "HorAlignment": "Right"
                },
                "2": {
                  "Ident": "StiText",
                  "Name": "Text5",
                  "Text": { "Value": "{Var1}" }
                }
              }
            },
            "2": {
              "Ident": "StiGroupHeaderBand",
              "Name": "GroupHeaderBand1",
              "Condition": { "Value": "{Customers.CompanyName}" },
              "Components": {
                "0": { "Ident": "StiText", "Name": "Text4", "Text": { "Value": "Group" } }
              }
            }
          }
        }
      }
    }"#;

    let out = import(json);
    let ir = &out.ir;
    common::validate(ir);

    // JSON geometry is centimeters: 21x29.7cm snaps to A4; margins 1cm.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 10.0);

    // Fields typed from the JSON columns; alias-prefixed inside the repeat.
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Units" && f.kind == FieldType::Number)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Joined" && f.kind == FieldType::Date)
    );
    assert!(ir.fields.iter().any(|f| f.path == "customers.CompanyName"));
    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Customers");
    assert_eq!(repeat.alias, "customers");
    assert!(common::data_paths(ir).contains(&"customers.CompanyName"));
    // The {Sum(Customers.Units)} aggregate is a totals[] display node
    // without data (WP4).
    assert!(!common::data_paths(ir).contains(&"customers.Units"));
    // Variable with a field value binds to it.
    assert!(common::data_paths(ir).contains(&"customers.CompanyName"));

    // Page header is text-only: {PageNofM} → the WP6 template; font size from the JSON form.
    assert_eq!(ir.page_setup.show_page_numbers, None);

    let children = ir.document.children.as_ref().unwrap();
    // The page header now carries the {page} / {pages} template (WP6), so
    // the role section precedes the repeat.
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(children[1].kind, NodeKind::Repeat);
    let repeat_children = children[1].children.as_ref().unwrap();
    assert_eq!(repeat_children.len(), 3); // Sum approximated, variable resolved
    let hints = repeat_children[0].style_hints.as_ref().unwrap();
    assert_eq!(hints.font_size, Some(9.0));
    assert_eq!(hints.color.as_deref(), Some("rgb(102, 77, 38)"));
    // WP8: the group band lowered into the repeat's groups — not a body
    // section anymore (the JSON form lowers the same way).

    // The JSON serialization form is a supported decode path: the source's
    // own ReportUnit is carried through, so no stage diagnostic and no
    // coverage row exist (D018 / CE4).
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.code == "decode.stage" || d.code == "decode.unit-default"),
        "{:?}",
        out.diagnostics
    );
    assert!(
        !out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id.starts_with("loss.decode")),
        "{:?}",
        out.ir.losses
    );
    // WP8: the JSON-form fixture lowers the same group as the XML form.
    let grouped = common::first_repeat(&out.ir).expect("the data band repeat lowers");
    assert_eq!(grouped.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(grouped.groups[0].key_path, "Customers.CompanyName");
    assert!(grouped.groups[0].header.is_some());
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
    // The Sum aggregate lowers into totals[] (D014 / WP4): no summary row.
    let summaries = losses_of(&out, "loss.total.summary");
    assert!(summaries.is_empty(), "{summaries:?}");
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(out.ir.totals[0].field_path, "Customers.Units");
    // WP5: the Var1 variable usage binds its field exactly — the variable
    // family keeps no row.
    let variables = losses_of(&out, "loss.formula.variables");
    assert!(variables.is_empty(), "{variables:?}");
    assert!(common::data_paths(ir).contains(&"customers.CompanyName"));
}

#[test]
fn probe_accepts_json_form() {
    let json = r#"{
      "ReportGuid": "x",
      "ReportUnit": "Millimeters",
      "Pages": { "0": { "Ident": "StiPage", "Components": {
        "0": { "Ident": "StiText", "Name": "T1", "Text": "Body" }
      } } }
    }"#;
    assert!(probe_mrt(json.as_bytes()).is_ok());
    let out = import(json);
    common::validate(&out.ir);
    // The JSON stage is implemented, not a diagnostic: the declared unit is
    // carried through and no stage/unit diagnostic fires.
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.code == "decode.stage" || d.code == "decode.unit-default"),
        "{:?}",
        out.diagnostics
    );
    assert!(out.ir.document.children.is_some());
}

#[test]
fn invalid_xml_fails_with_reason() {
    let err = import_mrt(b"<StiSerializer>", &opts())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("neither XML StiSerializer nor JSON report"),
        "err: {err}"
    );
    let err = import_mrt("<foo/>".as_bytes(), &opts())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("neither XML StiSerializer nor JSON report"),
        "err: {err}"
    );
}

#[test]
fn empty_body_fails_the_import() {
    let error = import_mrt(wrap("<Dictionary/>").as_bytes(), &opts()).expect_err("no Pages fails");
    assert_eq!(error.code, "import.no-body");
}

#[test]
fn checkbox_components_lower_to_boolean_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Checkbox): a plain data token keeps the
    // fieldPath binding, a `Checked` literal lowers to a constant script, and
    // a static text value keeps the Open row (placement stays unchecked).
    let xml = wrap(
        r#"<Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="1">
              <value>Paid,System.Boolean</value>
            </Columns>
          </Customers>
        </DataSources>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 type="Page" isKey="true">
          <Components isList="true" count="3">
            <CB1 type="CheckBox" isKey="true"><Name>CB1</Name><Text>{Customers.Paid}</Text></CB1>
            <CB2 type="CheckBox" isKey="true"><Name>CB2</Name><Checked>true</Checked></CB2>
            <CB3 type="CheckBox" isKey="true"><Name>CB3</Name><Text>Paid</Text></CB3>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let loose = children[0].children.as_ref().unwrap();
    let boxes: Vec<_> = loose
        .iter()
        .filter(|n| n.kind == NodeKind::Checkbox)
        .collect();
    assert_eq!(boxes.len(), 3, "{loose:#?}");
    assert_eq!(
        common::node_data_path(&out.ir, boxes[0].id.as_str()),
        Some("Customers.Paid")
    );
    assert_eq!(
        common::node_data_expr(&out.ir, boxes[1].id.as_str())
            .expect("CB2 binds the constant script")
            .source,
        "true"
    );
    assert!(
        common::node_by_id(&out.ir, boxes[2].id.as_str())
            .unwrap()
            .data
            .is_none(),
        "the static value stays unbound"
    );
    let rows = losses_of(&out, "loss.kind.checkbox");
    assert!(
        messages(&rows)
            .iter()
            .any(|m| m.contains("checkbox 'CB3' value could not be lowered to a boolean binding")),
        "{rows:?}"
    );
    let payload = rows.iter().find_map(|e| e.payload.as_deref());
    assert_eq!(payload, Some("Paid"));
}
// --- Barcodes (WP10, docs/FORMAT.md §Barcode) ---------------------------------

#[test]
fn barcode_components_lower_to_symbol_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Barcode): a plain data token keeps the
    // fieldPath binding, a literal value lowers to the constant script, an
    // out-of-set symbology keeps the Open row, and a component without
    // a value source is an unbound placement (no row).
    let xml = wrap(
        r#"<Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Items type="DataTableSource" isKey="true">
            <Name>Items</Name>
            <Columns isList="true" count="1">
              <value>Code,System.String</value>
            </Columns>
          </Items>
        </DataSources>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 type="Page" isKey="true">
          <Components isList="true" count="4">
            <BAR1 type="BarCode" isKey="true"><Name>BAR1</Name><BarCodeType>Code128</BarCodeType><Text>{Items.Code}</Text></BAR1>
            <BAR2 type="BarCode" isKey="true"><Name>BAR2</Name><BarCodeType>EAN13</BarCodeType><Text>4006381333931</Text></BAR2>
            <BAR3 type="BarCode" isKey="true"><Name>BAR3</Name><BarCodeType>PostNet</BarCodeType><Text>12345</Text></BAR3>
            <BAR4 type="BarCode" isKey="true"><Name>BAR4</Name><BarCodeType>Code39</BarCodeType></BAR4>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let loose = children[0].children.as_ref().unwrap();
    let bars: Vec<_> = loose
        .iter()
        .filter(|n| n.kind == NodeKind::Barcode)
        .collect();
    assert_eq!(bars.len(), 4, "{loose:#?}");
    let def1 = bars[0]
        .barcode
        .as_ref()
        .expect("the closed def rides the node");
    assert!(matches!(def1.symbology, BarcodeSymbology::Code128));
    assert_eq!(
        common::node_data_path(&out.ir, bars[0].id.as_str()),
        Some("Items.Code")
    );
    assert!(matches!(
        bars[1].barcode.as_ref().unwrap().symbology,
        BarcodeSymbology::Ean13
    ));
    assert_eq!(
        common::node_data_expr(&out.ir, bars[1].id.as_str())
            .expect("BAR2 binds the constant script")
            .source,
        "\"4006381333931\""
    );
    let rows = losses_of(&out, "loss.kind.barcode");
    assert!(
        messages(&rows).iter().any(|m| m
            .contains("barcode 'BAR3' uses symbology \"PostNet\" which is outside the closed set")),
        "{rows:?}"
    );
    let payload = rows.iter().find_map(|e| e.payload.as_deref());
    assert_eq!(payload, Some("PostNet"));
    assert!(
        common::node_by_id(&out.ir, bars[2].id.as_str())
            .unwrap()
            .data
            .is_none(),
        "the out-of-set symbology never encodes"
    );
    assert!(
        common::node_by_id(&out.ir, bars[3].id.as_str())
            .unwrap()
            .data
            .is_none(),
        "the placement without a value stays unbound"
    );
    assert_eq!(rows.len(), 1, "{rows:?}");
}

#[test]
fn chart_lowers_the_closed_shape_and_shells_stay_open() {
    // The closed shape (D014 / WP10, docs/FORMAT.md §Chart): one plain
    // argument column, one value column per series, the plain series kinds
    // and the series Summary aggregate (sum when absent). The empty shell,
    // the stacked variant and the multi-series pie stay Open.
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
        <Dictionary Ref="1" type="Dictionary" isKey="true">
          <DataSources isList="true" count="1">
            <Data type="DataTableSource" isKey="true">
              <Name>Data</Name>
              <Columns isList="true" count="2">
                <value>Units,System.Double</value>
                <value>Year,System.String</value>
              </Columns>
            </Data>
          </DataSources>
        </Dictionary>
        <Pages isList="true" count="1">
          <Page1 type="Page" isKey="true">
            <PaperSize>A4</PaperSize>
            <Components isList="true" count="1">
              <DataBand1 type="DataBand" isKey="true">
                <Name>Detail</Name>
                <DataSourceName>Data</DataSourceName>
                <Components isList="true" count="4">
                  <Chart1 type="Chart" isKey="true">
                    <Name>Revenue</Name>
                    <ClientRectangle>0,0,300,200</ClientRectangle>
                    <Series isList="true" count="2">
                      <ClusteredColumnSeries1 type="ClusteredColumnSeries" isKey="true">
                        <ValueDataColumn>Data.Units</ValueDataColumn>
                        <ArgumentDataColumn>Data.Year</ArgumentDataColumn>
                      </ClusteredColumnSeries1>
                      <ClusteredColumnSeries2 type="ClusteredColumnSeries" isKey="true">
                        <ValueDataColumn>Data.Units</ValueDataColumn>
                        <ArgumentDataColumn>Data.Year</ArgumentDataColumn>
                        <Summary>Average</Summary>
                      </ClusteredColumnSeries2>
                    </Series>
                  </Chart1>
                  <Chart2 type="Chart" isKey="true"><Name>Shell</Name></Chart2>
                  <Chart3 type="Chart" isKey="true">
                    <Name>Stacked</Name>
                    <Series isList="true" count="1">
                      <StackedColumnSeries1 type="StackedColumnSeries" isKey="true">
                        <ValueDataColumn>Data.Units</ValueDataColumn>
                        <ArgumentDataColumn>Data.Year</ArgumentDataColumn>
                      </StackedColumnSeries1>
                    </Series>
                  </Chart3>
                  <Chart4 type="Chart" isKey="true">
                    <Name>PieMix</Name>
                    <Series isList="true" count="2">
                      <PieSeries1 type="PieSeries" isKey="true">
                        <ValueDataColumn>Data.Units</ValueDataColumn>
                        <ArgumentDataColumn>Data.Year</ArgumentDataColumn>
                      </PieSeries1>
                      <PieSeries2 type="PieSeries" isKey="true">
                        <ValueDataColumn>Data.Units</ValueDataColumn>
                        <ArgumentDataColumn>Data.Year</ArgumentDataColumn>
                      </PieSeries2>
                    </Series>
                  </Chart4>
                </Components>
              </DataBand1>
            </Components>
          </Page1>
        </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    fn chart_of(node: &rpt_core::v2::Node) -> Option<&rpt_core::v2::Node> {
        if node.kind == NodeKind::Chart {
            return Some(node);
        }
        node.children.iter().flatten().find_map(chart_of)
    }
    let chart = chart_of(&out.ir.document).expect("the closed chart lowers");
    let def = chart.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, ChartKind::Bar);
    assert_eq!(def.category_path, "data.Year");
    assert_eq!(def.series.len(), 2);
    assert_eq!(def.series[0].path, "data.Units");
    assert_eq!(def.series[0].agg, TotalKind::Sum);
    assert_eq!(def.series[1].agg, TotalKind::Avg);
    let rows = losses_of(&out, "loss.kind.chart");
    assert_eq!(rows.len(), 2, "{rows:?}");
    let msgs = messages(&rows);
    assert!(
        msgs.iter().any(|m| m.contains("outside the closed set")),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("pie with 2 series")),
        "{msgs:?}"
    );
    // The empty shell lowers to the explicit empty chart (D018 / CE6).
    let shell = common::node_by_id(&out.ir, "Shell").expect("the empty shell lowers");
    assert_eq!(shell.kind, NodeKind::Chart);
    assert!(
        shell.chart.as_ref().is_some_and(|def| def.empty),
        "{:?}",
        shell.chart
    );
}

#[test]
fn chart_json_serialization_lowers_through_the_converted_model() {
    // The JSON form carries the same property model (`Ident`-tagged series);
    // the conversion path feeds the same chart parser.
    let json = r#"{
      "Pages": {
        "0": {
          "Ident": "StiPage",
          "Name": "P",
          "Components": {
            "0": {
              "Ident": "StiChart",
              "Name": "Share",
              "ClientRectangle": "1,1,10,5",
              "Series": {
                "0": {
                  "Ident": "StiPieSeries",
                  "ValueDataColumn": "Data.Units",
                  "ArgumentDataColumn": "Data.Year"
                }
              }
            }
          }
        }
      }
    }"#;
    let out = import(json);
    common::validate(&out.ir);
    fn chart_of(node: &rpt_core::v2::Node) -> Option<&rpt_core::v2::Node> {
        if node.kind == NodeKind::Chart {
            return Some(node);
        }
        node.children.iter().flatten().find_map(chart_of)
    }
    let chart = chart_of(&out.ir.document).expect("the JSON chart lowers");
    let def = chart.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, ChartKind::Pie);
    assert_eq!(def.series.len(), 1);
    assert_eq!(def.category_path, "Data.Year");
    assert_eq!(def.series[0].path, "Data.Units");
    assert!(losses_of(&out, "loss.kind.chart").is_empty());
}

#[test]
fn data_band_filter_lowers_into_the_repeat() {
    // WP11 (docs/FORMAT.md §Filters): the data band's `Filter` expression
    // lowers (.NET dialect) into the band's repeat record selection.
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
      <Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="2">
              <value>CompanyName,System.String</value>
              <value>Units,System.Int32</value>
            </Columns>
          </Customers>
        </DataSources>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 Ref="4" type="Page" isKey="true">
          <PageWidth>850</PageWidth>
          <PageHeight>1100</PageHeight>
          <Margins>40,40,40,40</Margins>
          <Components isList="true" count="1">
            <DataBand1 Ref="17" type="DataBand" isKey="true">
              <Name>DataBand1</Name>
              <DataSourceName>Customers</DataSourceName>
              <Filter Enabled="true" Expression="Customers.Units > 10"/>
              <Components isList="true" count="1">
                <Text4 Ref="18" type="Text" isKey="true">
                  <Name>Text4</Name>
                  <Text>{Customers.CompanyName}</Text>
                </Text4>
              </Components>
            </DataBand1>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.filter.expression").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let repeat = common::first_repeat(&out.ir).expect("data band repeat");
    let filter = repeat
        .filter
        .as_ref()
        .expect("the filter lowers onto the repeat");
    assert_eq!(filter.lang, "rhai");
    assert!(filter.source.contains("field("), "{}", filter.source);
}

#[test]
fn a_data_band_filter_without_expression_keeps_its_open_row() {
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
      <Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="1">
              <value>CompanyName,System.String</value>
            </Columns>
          </Customers>
        </DataSources>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 Ref="4" type="Page" isKey="true">
          <PageWidth>850</PageWidth>
          <PageHeight>1100</PageHeight>
          <Margins>40,40,40,40</Margins>
          <Components isList="true" count="1">
            <DataBand1 Ref="17" type="DataBand" isKey="true">
              <Name>DataBand1</Name>
              <DataSourceName>Customers</DataSourceName>
              <Filter Enabled="true"/>
              <Components isList="true" count="1">
                <Text4 Ref="18" type="Text" isKey="true">
                  <Name>Text4</Name>
                  <Text>{Customers.CompanyName}</Text>
                </Text4>
              </Components>
            </DataBand1>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    let rows = losses_of(&out, "loss.filter.expression");
    assert_eq!(rows.len(), 1, "{:?}", out.ir.losses);
    assert!(
        common::first_repeat(&out.ir).unwrap().filter.is_none(),
        "the repeat renders the full collection"
    );
}

#[test]
fn group_band_content_binds_the_loop_alias() {
    // WP23 (D014): the group shell content lowers with the loop alias of the
    // data band it pairs with. The header follows its DataBand here (the
    // serializer order in the corpus), so the backward fallback resolves it.
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
      <Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="2">
              <value>CompanyName,System.String</value>
              <value>Joined,System.DateTime</value>
            </Columns>
          </Customers>
        </DataSources>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 type="Page" isKey="true">
          <PageWidth>850</PageWidth>
          <PageHeight>1100</PageHeight>
          <Margins>40,40,40,40</Margins>
          <Components isList="true" count="3">
            <DataBand1 type="DataBand" isKey="true">
              <Name>DataBand1</Name>
              <DataSourceName>Customers</DataSourceName>
              <Components isList="true" count="1">
                <Text1 type="Text" isKey="true"><Name>TextRow</Name><Text>{Customers.CompanyName}</Text></Text1>
              </Components>
            </DataBand1>
            <GroupHeaderBand1 type="GroupHeaderBand" isKey="true">
              <Name>GroupHeaderBand1</Name>
              <Condition>{Customers.CompanyName}</Condition>
              <Components isList="true" count="1">
                <Text2 type="Text" isKey="true"><Name>TextHeader</Name><Text>{Customers.Joined}</Text></Text2>
              </Components>
            </GroupHeaderBand1>
            <GroupFooterBand1 type="GroupFooterBand" isKey="true">
              <Name>GroupFooterBand1</Name>
              <Components isList="true" count="1">
                <Text3 type="Text" isKey="true"><Name>TextFooter</Name><Text>{Customers.Joined}</Text></Text3>
              </Components>
            </GroupFooterBand1>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    let header = repeat.groups[0].header.as_ref().expect("group header band");
    assert_eq!(
        common::node_data_paths(header),
        vec!["customers.Joined"],
        "the header binds the paired data band's loop alias"
    );
    let footer = repeat.groups[0].footer.as_ref().expect("group footer band");
    assert_eq!(
        common::node_data_paths(footer),
        vec!["customers.Joined"],
        "the footer binds the paired data band's loop alias"
    );
}

#[test]
fn ce3_variables_and_visual_kinds_lower() {
    let xml = wrap(
        r#"<ReportUnit>HundredthsOfInch</ReportUnit>
      <Dictionary Ref="1" type="Dictionary" isKey="true">
        <DataSources isList="true" count="1">
          <Customers type="DataTableSource" isKey="true">
            <Name>Customers</Name>
            <Columns isList="true" count="3">
              <value>Region,System.String</value>
              <value>Units,System.Int32</value>
              <value>Score,System.Int32</value>
            </Columns>
          </Customers>
        </DataSources>
        <Variables isList="true" count="2">
          <Var1 type="StiVariable" isKey="true">
            <Name>Title</Name>
            <Value>{Customers.Region}</Value>
          </Var1>
          <Var2 type="StiVariable" isKey="true">
            <Name>Unused</Name>
            <Value>42</Value>
          </Var2>
        </Variables>
      </Dictionary>
      <Pages isList="true" count="1">
        <Page1 type="Page" isKey="true">
          <PageWidth>850</PageWidth>
          <PageHeight>1100</PageHeight>
          <Margins>40,40,40,40</Margins>
          <Components isList="true" count="1">
            <DataBand1 type="DataBand" isKey="true">
              <Name>DataBand1</Name>
              <DataSourceName>Customers</DataSourceName>
              <Components isList="true" count="4">
                <Text1 type="Text" isKey="true"><Name>Text1</Name><Text>{Title}</Text></Text1>
                <Gauge1 type="Gauge" isKey="true">
                  <Name>Gauge1</Name>
                  <Value>{Customers.Score}</Value>
                  <Minimum>0</Minimum>
                  <Maximum>100</Maximum>
                </Gauge1>
                <Spark1 type="Sparkline" isKey="true">
                  <Name>Spark1</Name>
                  <Argument>{Customers.Region}</Argument>
                  <Value>{Customers.Units}</Value>
                </Spark1>
                <Map1 type="Map" isKey="true">
                  <Name>Map1</Name>
                  <KeyDataColumn>{Customers.Region}</KeyDataColumn>
                  <ValueDataColumn>{Customers.Units}</ValueDataColumn>
                </Map1>
              </Components>
            </DataBand1>
          </Components>
        </Page1>
      </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.variables.len(), 2, "{:?}", out.ir.variables);
    let title = out
        .ir
        .variables
        .iter()
        .find(|variable| variable.name == "Title")
        .expect("the used definition is preserved");
    assert_eq!(title.scope, rpt_core::v2::VariableScope::Report);
    let unused = out
        .ir
        .variables
        .iter()
        .find(|variable| variable.name == "Unused")
        .expect("the unused definition is preserved and executable");
    assert!(!unused.expr.source.is_empty());
    assert!(
        losses_of(&out, "loss.formula.variables").is_empty(),
        "{:?}",
        out.ir.losses
    );

    let mut kinds = Vec::new();
    out.ir
        .document
        .for_each_node(&mut |node| kinds.push(node.kind));
    assert!(kinds.contains(&NodeKind::Gauge), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::Sparkline), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::Map), "{kinds:?}");
}

#[test]
fn vb_script_language_canonicalizes_case_insensitive_references() {
    // Stimulsoft docs: VB.NET report language makes names case-insensitive
    // (C# makes them case-sensitive). The .mrt serializes the language in
    // <ScriptLanguage>; VB references canonicalize to the declared source id
    // and declared column case, sharing one fields[] entry per declared column.
    let xml = wrap(
        r#"<ScriptLanguage>VB</ScriptLanguage>
        <ReportUnit>HundredthsOfInch</ReportUnit>
        <Dictionary Ref="1" type="Dictionary" isKey="true">
          <DataSources isList="true" count="1">
            <OrderLines type="DataTableSource" isKey="true">
              <Name>OrderLines</Name>
              <Columns isList="true" count="4">
                <value>CompanyName,System.String</value>
                <value>Units,System.Int32</value>
                <value>Region,System.String</value>
                <value>Score,System.Int32</value>
              </Columns>
            </OrderLines>
          </DataSources>
          <Variables isList="true" count="1">
            <Var1 type="StiVariable" isKey="true">
              <Name>TitleVar</Name>
              <Value>{orderlines.companyname}</Value>
            </Var1>
          </Variables>
        </Dictionary>
        <Pages isList="true" count="1">
          <Page1 type="Page" isKey="true">
            <PageWidth>850</PageWidth>
            <PageHeight>1100</PageHeight>
            <Margins>40,40,40,40</Margins>
            <Components isList="true" count="3">
              <DataBand1 type="DataBand" isKey="true">
                <Name>Detail</Name>
                <DataSourceName>orderlines</DataSourceName>
                <Components isList="true" count="7">
                  <Text1 type="Text" isKey="true"><Name>Company</Name><Text>{ORDERLINES.companyname}</Text></Text1>
                  <Text2 type="Text" isKey="true"><Name>UnitsText</Name><Text>{orderlines.UNITS}</Text></Text2>
                  <Text3 type="Text" isKey="true"><Name>TotalText</Name><Text>{Sum(orderlines.units)}</Text></Text3>
                  <Text4 type="Text" isKey="true"><Name>VarText</Name><Text>{titlevar}</Text></Text4>
                  <Gauge1 type="Gauge" isKey="true">
                    <Name>Gauge1</Name>
                    <Value>{orderlines.SCORE}</Value>
                  </Gauge1>
                  <Spark1 type="Sparkline" isKey="true">
                    <Name>Spark1</Name>
                    <Argument>{orderlines.REGION}</Argument>
                    <Value>{ORDERLINES.units}</Value>
                  </Spark1>
                  <Chart1 type="Chart" isKey="true">
                    <Name>Revenue</Name>
                    <Series isList="true" count="1">
                      <ClusteredColumnSeries1 type="ClusteredColumnSeries" isKey="true">
                        <ValueDataColumn>orderlines.UNITS</ValueDataColumn>
                        <ArgumentDataColumn>orderlines.region</ArgumentDataColumn>
                      </ClusteredColumnSeries1>
                    </Series>
                  </Chart1>
                </Components>
              </DataBand1>
              <GroupHeaderBand1 type="GroupHeaderBand" isKey="true">
                <Name>GroupHeader1</Name>
                <Condition>{orderlines.companyname}</Condition>
                <Components isList="true" count="1">
                  <Text5 type="Text" isKey="true"><Name>GroupText</Name><Text>Group</Text></Text5>
                </Components>
              </GroupHeaderBand1>
              <PageFooterBand1 type="PageFooterBand" isKey="true">
                <Name>Footer</Name>
                <Components isList="true" count="1">
                  <Text6 type="Text" isKey="true"><Name>Foot</Name><Text>{orderlines.companyname}</Text></Text6>
                </Components>
              </PageFooterBand1>
            </Components>
          </Page1>
        </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);

    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.collection_path, "OrderLines");
    assert_eq!(repeat.alias, "orderlines");

    assert_eq!(
        common::node_data_path(&out.ir, "Company"),
        Some("orderlines.CompanyName")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "UnitsText"),
        Some("orderlines.Units")
    );
    // Root/page-band binding keeps the existing absolute Source.Column form,
    // canonicalized to the declared id and declared column case.
    assert_eq!(
        common::node_data_path(&out.ir, "Foot"),
        Some("OrderLines.CompanyName")
    );

    let gauge = common::node_by_id(&out.ir, "Gauge1").expect("gauge node");
    assert_eq!(
        gauge.gauge.as_ref().expect("gauge def").value_path,
        "orderlines.Score"
    );
    let spark = common::node_by_id(&out.ir, "Spark1").expect("sparkline node");
    let spark_def = spark.sparkline.as_ref().expect("sparkline def");
    assert_eq!(spark_def.category_path, "orderlines.Region");
    assert_eq!(spark_def.value_path, "orderlines.Units");
    let chart = common::node_by_id(&out.ir, "Revenue").expect("chart node");
    let chart_def = chart.chart.as_ref().expect("chart def");
    assert_eq!(chart_def.category_path, "orderlines.Region");
    assert_eq!(chart_def.series.len(), 1);
    assert_eq!(chart_def.series[0].path, "orderlines.Units");

    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(repeat.groups[0].key_path, "OrderLines.CompanyName");
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].field_path, "OrderLines.Units");

    // One canonical catalog entry for the declared column across detail,
    // group and page-footer references; no lowercase duplicates.
    let company_fields: Vec<_> = out
        .ir
        .fields
        .iter()
        .filter(|field| field.path.eq_ignore_ascii_case("orderlines.CompanyName"))
        .collect();
    assert_eq!(company_fields.len(), 1, "{:?}", out.ir.fields);
    assert_eq!(company_fields[0].path, "orderlines.CompanyName");
    assert_eq!(company_fields[0].source_id.as_deref(), Some("OrderLines"));
    assert_eq!(
        company_fields[0].model_path.as_deref(),
        Some("OrderLines.CompanyName")
    );
    assert!(
        out.ir
            .fields
            .iter()
            .all(|field| field.path != "orderlines.companyname"
                && field.path != "OrderLines.CompanyName"),
        "{:?}",
        out.ir.fields
    );

    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "OrderLines")
        .expect("declared source");
    let columns: Vec<&str> = source
        .model
        .as_ref()
        .expect("model")
        .root
        .item
        .as_ref()
        .expect("row")
        .children
        .as_ref()
        .expect("columns")
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(columns, vec!["CompanyName", "Units", "Region", "Score"]);

    let variable = out
        .ir
        .variables
        .iter()
        .find(|variable| variable.name == "TitleVar")
        .expect("variable definition");
    assert!(
        variable
            .expr
            .source
            .contains("field(\"OrderLines.CompanyName\")"),
        "{:?}",
        variable.expr
    );
    let var_node = common::node_by_id(&out.ir, "VarText").expect("variable usage node");
    let var_script = var_node
        .data
        .as_ref()
        .and_then(|data| data.expr.as_ref())
        .map(|expr| expr.source.as_str())
        .expect("variable script binding");
    assert!(
        var_script.contains("variable(\"TitleVar\")"),
        "{var_script}"
    );
}

#[test]
fn csharp_script_language_keeps_case_sensitive_references() {
    // C# is Stimulsoft's default and exact: a case-mismatched column or source
    // reference is never silently mapped onto a declaration; it stays a
    // usage-declared/unresolved path (IR remains exact-canonical).
    let xml = wrap(
        r#"<ScriptLanguage>CSharp</ScriptLanguage>
        <ReportUnit>HundredthsOfInch</ReportUnit>
        <Dictionary Ref="1" type="Dictionary" isKey="true">
          <DataSources isList="true" count="1">
            <Customers type="DataTableSource" isKey="true">
              <Name>Customers</Name>
              <Columns isList="true" count="2">
                <value>CompanyName,System.String</value>
                <value>Units,System.Int32</value>
              </Columns>
            </Customers>
          </DataSources>
        </Dictionary>
        <Pages isList="true" count="1">
          <Page1 type="Page" isKey="true">
            <PageWidth>850</PageWidth>
            <PageHeight>1100</PageHeight>
            <Margins>40,40,40,40</Margins>
            <Components isList="true" count="4">
              <GroupHeaderBand1 type="GroupHeaderBand" isKey="true">
                <Name>GroupHeader1</Name>
                <Condition>{Customers.companyname}</Condition>
                <Components isList="true" count="1">
                  <Text1 type="Text" isKey="true"><Name>GroupText</Name><Text>Group</Text></Text1>
                </Components>
              </GroupHeaderBand1>
              <DataBand1 type="DataBand" isKey="true">
                <Name>Detail</Name>
                <DataSourceName>Customers</DataSourceName>
                <Components isList="true" count="4">
                  <Text2 type="Text" isKey="true"><Name>Exact</Name><Text>{Customers.CompanyName}</Text></Text2>
                  <Text3 type="Text" isKey="true"><Name>Mismatch</Name><Text>{Customers.companyname}</Text></Text3>
                  <Text4 type="Text" isKey="true"><Name>TotalText</Name><Text>{Sum(Customers.units)}</Text></Text4>
                  <Text7 type="Text" isKey="true"><Name>OwnBandMismatch</Name><Text>{customers.CompanyName}</Text></Text7>
                </Components>
              </DataBand1>
              <DataBand2 type="DataBand" isKey="true">
                <Name>MismatchBand</Name>
                <DataSourceName>customers</DataSourceName>
                <Components isList="true" count="1">
                  <Text5 type="Text" isKey="true"><Name>LowerBandText</Name><Text>{customers.CompanyName}</Text></Text5>
                </Components>
              </DataBand2>
              <PageFooterBand1 type="PageFooterBand" isKey="true">
                <Name>Footer</Name>
                <Components isList="true" count="1">
                  <Text6 type="Text" isKey="true"><Name>RootMismatch</Name><Text>{CUSTOMERS.CompanyName}</Text></Text6>
                </Components>
              </PageFooterBand1>
            </Components>
          </Page1>
        </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);

    assert_eq!(
        common::node_data_path(&out.ir, "Exact"),
        Some("customers.CompanyName")
    );
    // The mismatched column is usage-declared under its authored case, not
    // canonicalized to the declared CompanyName.
    assert_eq!(
        common::node_data_path(&out.ir, "Mismatch"),
        Some("customers.companyname")
    );
    // A case-mismatched source head inside its own DataBand is NOT stripped:
    // the synthesized lowercase loop alias must not mask a C# case mismatch.
    assert_eq!(
        common::node_data_path(&out.ir, "OwnBandMismatch"),
        Some("customers.customers.CompanyName")
    );
    assert_ne!(
        common::node_data_path(&out.ir, "OwnBandMismatch"),
        Some("customers.CompanyName")
    );
    let exact_field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "customers.CompanyName")
        .expect("exact declared field");
    assert_eq!(
        exact_field.model_path.as_deref(),
        Some("Customers.CompanyName")
    );
    let mismatched_field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "customers.companyname")
        .expect("usage-declared case variant");
    assert_eq!(mismatched_field.source_id.as_deref(), Some("Customers"));
    assert_eq!(
        mismatched_field.model_path.as_deref(),
        Some("Customers.companyname")
    );

    // Totals keep the authored mismatched column spelling.
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].field_path, "Customers.units");

    // The group condition keeps the mismatched column spelling too.
    let detail = common::repeat(&out.ir, "Detail").expect("detail repeat");
    assert_eq!(detail.groups.len(), 1);
    assert_eq!(detail.groups[0].key_path, "Customers.companyname");

    // A case-mismatched DataMember is not mapped onto Customers; it declares
    // its own source with its own alias.
    let lower = common::repeat(&out.ir, "MismatchBand").expect("mismatch band repeat");
    assert_eq!(lower.collection_path, "customers");
    assert_ne!(lower.collection_path, "Customers");
    assert_eq!(lower.alias, "customers2");
    assert_eq!(
        common::node_data_path(&out.ir, "LowerBandText"),
        Some("customers2.CompanyName")
    );

    // A case-mismatched root source head stays verbatim (no declared source
    // resolution and no silent canonicalization).
    assert_eq!(
        common::node_data_path(&out.ir, "RootMismatch"),
        Some("CUSTOMERS.CompanyName")
    );
    let root_field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "CUSTOMERS.CompanyName")
        .expect("unresolved root field");
    assert!(root_field.source_id.is_none());
    assert!(root_field.model_path.is_none());
}

#[test]
fn vb_script_language_refuses_case_only_column_ambiguity() {
    // Exact matches win; when two declarations differ only by case and the
    // reference matches neither exactly, VB resolution refuses to guess.
    let xml = wrap(
        r#"<ScriptLanguage>VB</ScriptLanguage>
        <ReportUnit>HundredthsOfInch</ReportUnit>
        <Dictionary Ref="1" type="Dictionary" isKey="true">
          <DataSources isList="true" count="1">
            <Orders type="DataTableSource" isKey="true">
              <Name>Orders</Name>
              <Columns isList="true" count="2">
                <value>Name,System.String</value>
                <value>name,System.String</value>
              </Columns>
            </Orders>
          </DataSources>
        </Dictionary>
        <Pages isList="true" count="1">
          <Page1 type="Page" isKey="true">
            <PageWidth>850</PageWidth>
            <PageHeight>1100</PageHeight>
            <Margins>40,40,40,40</Margins>
            <Components isList="true" count="1">
              <DataBand1 type="DataBand" isKey="true">
                <Name>Detail</Name>
                <DataSourceName>ORDERS</DataSourceName>
                <Components isList="true" count="3">
                  <Text1 type="Text" isKey="true"><Name>Ambiguous</Name><Text>{orders.NAME}</Text></Text1>
                  <Text2 type="Text" isKey="true"><Name>ExactUpper</Name><Text>{orders.Name}</Text></Text2>
                  <Text3 type="Text" isKey="true"><Name>ExactLower</Name><Text>{orders.name}</Text></Text3>
                </Components>
              </DataBand1>
            </Components>
          </Page1>
        </Pages>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);

    assert_eq!(
        common::node_data_path(&out.ir, "ExactUpper"),
        Some("orders.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "ExactLower"),
        Some("orders.name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "Ambiguous"),
        Some("orders.NAME")
    );
    let ambiguous = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "orders.NAME")
        .expect("unresolved ambiguous field");
    assert!(ambiguous.source_id.is_none());
    assert!(ambiguous.model_path.is_none());
    let diagnostic = out
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "decode.field-ambiguous")
        .expect("ambiguous reference emits a typed diagnostic");
    assert_eq!(diagnostic.source_ref, "orders.NAME");
    assert_eq!(
        diagnostic.severity,
        rpt_import_core::DiagnosticSeverity::Warning
    );
    assert!(
        diagnostic.message.contains("ambiguous"),
        "{}",
        diagnostic.message
    );
    assert!(
        out.ir.losses.iter().all(|loss| {
            !loss.catalog_id.contains("ambiguous") && !loss.catalog_id.starts_with("loss.decode")
        }),
        "{:?}",
        out.ir.losses
    );
    assert!(
        out.ir
            .fields
            .iter()
            .all(|field| field.model_path.as_deref() != Some("Orders.NAME")),
        "{:?}",
        out.ir.fields
    );
    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Orders")
        .expect("declared source");
    let columns: Vec<&str> = source
        .model
        .as_ref()
        .expect("model")
        .root
        .item
        .as_ref()
        .expect("row")
        .children
        .as_ref()
        .expect("columns")
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(columns, vec!["Name", "name"]);
}
