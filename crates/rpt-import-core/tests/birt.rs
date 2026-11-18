mod common;

use rpt_core::v2::{ChartKind, FieldType};
use rpt_core::{NodeKind, PageSize, PresetSize};
use rpt_import_core::{BirtImportOptions, ImportedProject, import_birt, probe_birt};

fn opts() -> BirtImportOptions {
    BirtImportOptions {
        source_name: "test.rptdesign".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_birt(xml.as_bytes(), &opts()).expect("valid BIRT fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// birt; every loss assertion goes through ir.losses by catalogId.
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

const NS: &str = "http://www.eclipse.org/birt/2005/design";

fn wrap(inner: &str) -> String {
    format!(r#"<report xmlns="{NS}" version="3.2.26">{inner}</report>"#)
}

fn result_set() -> &'static str {
    r#"<list-property name="resultSet">
      <structure><property name="columnName">Name</property><property name="dataType">string</property></structure>
      <structure><property name="columnName">Qty</property><property name="dataType">integer</property></structure>
      <structure><property name="columnName">Price</property><property name="dataType">decimal</property></structure>
      <structure><property name="columnName">OrderedOn</property><property name="dataType">date-time</property></structure>
      <structure><property name="columnName">Flag</property><property name="dataType">boolean</property></structure>
      <structure><property name="columnName">Blob</property><property name="dataType">blob</property></structure>
    </list-property>"#
}

#[test]
fn probe_accepts_birt_and_rejects_other_xml() {
    assert!(probe_birt(wrap("<body/>").as_bytes()).is_ok());
    // No namespace, but a recognizable shape.
    assert!(probe_birt("<report><body/></report>".as_bytes()).is_ok());
    assert!(!probe_birt("<html><body/></html>".as_bytes()).is_ok());
    let reason = probe_birt("<html><body/></html>".as_bytes()).unwrap_err();
    assert!(reason.contains("expected 'report'"), "reason: {reason}");
    assert!(probe_birt(b"not xml at all").is_err());
    assert!(probe_birt(&[0x80]).is_err());
}

#[test]
fn probe_decodes_bom() {
    let bom = format!("\u{feff}{}", wrap("<body/>"));
    assert!(probe_birt(bom.as_bytes()).is_ok());
}

#[test]
fn imports_end_to_end() {
    let xml = wrap(&format!(
        r#"<property name="title">Neutral order sample</property>
        <data-sources>
          <oda-data-source name="Main" id="2"><property name="odaDriverClass">org.x.Driver</property></oda-data-source>
        </data-sources>
        <data-sets>
          <oda-data-set extensionID="x" name="Lines" id="3">
            <property name="dataSource">Main</property>
            <property name="queryText">SELECT Name, Qty FROM OrderLines</property>
            {result_set}
          </oda-data-set>
        </data-sets>
        <parameters>
          <scalar-parameter name="Title" id="5">
            <property name="dataType">string</property>
            <property name="paramType">simple</property>
            <property name="defaultValue">Hello</property>
          </scalar-parameter>
        </parameters>
        <styles>
          <style name="Head"><property name="font-weight">bold</property><property name="font-size">16pt</property></style>
        </styles>
        <page-setup>
          <simple-master-page name="Simple MasterPage">
            <property name="type">letter</property>
            <property name="margins">
              <property name="top">0.5in</property>
              <property name="bottom">0.5in</property>
              <property name="left">1in</property>
              <property name="right">1in</property>
            </property>
            <page-header>
              <label name="Hdr"><property name="text">Order summary</property></label>
              <auto-text><property name="type">page-number</property></auto-text>
            </page-header>
            <page-footer>
              <grid name="FooterGrid">
                <row><cell><data name="FootData"><property name="resultSetColumn">Name</property></data></cell></row>
              </grid>
            </page-footer>
          </simple-master-page>
        </page-setup>
        <body>
          <label name="DocTitle"><property name="text">Invoice</property><property name="styleName">Head</property></label>
          <table name="LineTable">
            <property name="dataSet">Lines</property>
            <list-property name="columnBindings">
              <structure><property name="columnName">Name</property><expression name="expression" type="javascript">dataSetRow["Name"]</expression></structure>
              <structure><property name="columnName">Qty</property><expression name="expression" type="javascript">dataSetRow["Qty"]</expression></structure>
              <structure><property name="columnName">Total</property><expression name="expression" type="javascript">Total.sum(dataSetRow["Qty"])</expression></structure>
            </list-property>
            <column id="10"/>
            <header>
              <row id="11"><cell id="12"><label name="LblName"><property name="text">Name</property><property name="font-weight">bold</property></label></cell></row>
            </header>
            <detail>
              <row id="20"><cell id="21"><data name="ValName"><property name="resultSetColumn">Name</property></data></cell></row>
              <row id="22"><cell id="23"><data name="ValQty"><property name="resultSetColumn">Qty</property><property name="text-align">right</property></data></cell></row>
            </detail>
            <footer>
              <row id="30"><cell id="31"><label name="LblTotal"><property name="text">Total</property></label><data name="ValTotal"><property name="resultSetColumn">Total</property></data></cell></row>
            </footer>
            <groups>
              <group name="Category">
                <property name="keyExpr">row["Category"]</property>
                <header>
                  <row><cell><data name="GHKey"><property name="resultSetColumn">Category</property></data></cell></row>
                </header>
              </group>
            </groups>
          </table>
          <extended-item extensionName="Chart" name="Chart1"><property name="height">3in</property></extended-item>
          <text name="HtmlBlock"><property name="contentType">html</property><property name="content"><![CDATA[<b>Notes</b> here]]></property></text>
        </body>"#,
        result_set = result_set()
    ));

    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: letter type, unit-converted margins.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 12.7);
    assert_eq!(ir.page_setup.margins.left.as_f64(), 25.4);

    // Meta: source name + report title.
    assert_eq!(ir.meta.name, "test.rptdesign");
    assert_eq!(ir.meta.description.as_deref(), Some("Neutral order sample"));

    // Fields: dataset catalog (blob → string) + parameter.
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "Qty" && f.kind == FieldType::Number)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "OrderedOn" && f.kind == FieldType::Date)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "Flag" && f.kind == FieldType::Boolean)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "Blob" && f.kind == FieldType::String)
    );
    let title = ir
        .fields
        .iter()
        .find(|f| f.path == "?Title")
        .expect("parameter field");
    assert_eq!(title.kind, FieldType::String);

    // Page header band → role section; auto-text → page numbers.
    // WP6: the auto-text page numbers became {page}/{pages} templates —
    // the bool sink is dead (importers never write showPageNumbers).
    assert_eq!(ir.page_setup.show_page_numbers, None);
    assert!(ir.page_setup.running_header.is_none());

    // Body: page header role, title label, header section, repeat, footer
    // section, html text, page footer role.
    let children = ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(
        children[0].children.as_ref().unwrap()[0].text.as_deref(),
        Some("Order summary")
    );
    assert_eq!(children[1].kind, NodeKind::Text);
    let title_hints = children[1].style_hints.as_ref().unwrap();
    assert_eq!(title_hints.bold, Some(true));
    assert_eq!(title_hints.font_size, Some(16.0));
    assert_eq!(children[2].kind, NodeKind::Section); // table header
    assert_eq!(children[3].kind, NodeKind::Repeat);
    let repeat_children = children[3].children.as_ref().unwrap();
    assert_eq!(repeat_children.len(), 2);
    assert!(repeat_children.iter().all(|n| n.kind == NodeKind::Field));
    assert!(repeat_children.iter().any(|n| {
        n.style_hints
            .as_ref()
            .is_some_and(|s| s.h_align == Some(rpt_core::HAlign::Right))
    }));
    assert_eq!(children[4].kind, NodeKind::Section); // table footer
    let footer_cells = children[4].children.as_ref().unwrap();
    assert_eq!(footer_cells[0].kind, NodeKind::Text); // "Total" label
    assert_eq!(footer_cells[1].kind, NodeKind::Field); // aggregate → Qty
    assert_eq!(children[5].kind, NodeKind::Text); // html block
    assert_eq!(children[5].text.as_deref(), Some("Notes here"));
    assert_eq!(children[6].role, Some(rpt_core::v2::Role::PageFooter));

    // Repeat binds the data set.
    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Lines");
    assert_eq!(repeat.alias, "lines");

    // Data sources: detail fields bound under the loop alias, footer grid
    // data (unbound → direct). The grand total is a `totals[]` display node
    // and carries no data (WP4).
    assert!(common::data_paths(ir).contains(&"lines.Name"));
    assert_eq!(
        common::data_paths(ir)
            .iter()
            .filter(|path| **path == "lines.Qty")
            .count(),
        1
    );

    // Loss ledger honesty.
    let connections = losses_of(&out, "loss.data.connections");
    assert!(
        messages(&connections)
            .iter()
            .any(|m| m.contains("data source connection(s) dropped")),
        "{connections:?}"
    );
    assert!(
        messages(&connections)
            .iter()
            .any(|m| m.contains("data set query execution stays with the host")),
        "{connections:?}"
    );
    // WP6 Parametri: the literal defaultValue attaches to the field —
    // no aggregate row.
    assert!(losses_of(&out, "loss.param.defaults").is_empty());
    let title = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "?Title")
        .expect("param");
    assert_eq!(
        title.default.as_ref(),
        Some(&serde_json::Value::String("Hello".to_string()))
    );
    // WP8 (docs/FORMAT.md §Groups): the table group lowers into the repeat's
    // `groups[]` — the `row["Category"]` keyExpr is a row-relative key; no
    // ledger row remains (the old "IR v0 has no groups" row is gone).
    let repeat = common::nodes(&out.ir)
        .into_iter()
        .find(|node| node.id.as_str().contains("LineTable"))
        .and_then(|node| node.repeat.as_ref())
        .or_else(|| common::first_repeat(&out.ir))
        .expect("the LineTable repeat lowers");
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(repeat.groups[0].key_path, "Category");
    assert_eq!(repeat.groups[0].sort_dir, rpt_core::SortDir::Asc);
    assert!(losses_of(&out, "loss.group.key").is_empty());
    // WP4 follow-up: the group header renders inside the repeat with the
    // boundary row active — its `data` binding carries the loop alias and
    // resolves per group instance.
    assert_eq!(
        common::node_data_path(&out.ir, "GHKey"),
        Some("lines.Category")
    );
    let charts = losses_of(&out, "loss.kind.chart");
    assert!(
        messages(&charts).iter().any(|m| {
            m.contains("chart 'Chart1' carries no chart model (no xmlRepresentation); nothing renders without inventing one")
        }),
        "{charts:?}"
    );
    // Header/footer rows → static content is the final flow mapping (LOSS-MAP
    // loss.band.static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.static").is_empty());
    // The grand total lowers into totals[] (D014 / WP4): no summary row, the
    // display node is the footer field without a binding.
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    let totals = &out.ir.totals;
    assert_eq!(totals.len(), 1, "{totals:?}");
    assert_eq!(totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(totals[0].field_path, "Qty");
    assert_eq!(totals[0].scope, rpt_core::TotalScope::Report);
    let display = common::total_displays(ir, &totals[0].id)[0].id.as_str();
    assert_eq!(footer_cells[1].id.as_str(), display);
    assert!(common::node_by_id(ir, display).unwrap().data.is_none());
    let types = losses_of(&out, "loss.format.field-types");
    assert!(
        messages(&types)
            .iter()
            .any(|m| m.contains("1 data set column(s) have an unsupported dataType")),
        "{types:?}"
    );
    let rich = losses_of(&out, "loss.kind.rich-text");
    assert!(
        messages(&rich)
            .iter()
            .any(|m| m.contains("HTML text blocks tag-stripped")),
        "{rich:?}"
    );
    // Page bands keep per-object frames: the grid footer band maps to a role
    // section, no band flip note.
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
}

#[test]
fn page_setup_types_and_fallbacks() {
    let a4 = import(&wrap(
        r#"<page-setup><simple-master-page><property name="type">a4</property></simple-master-page></page-setup><body/>"#,
    ));
    assert_eq!(a4.ir.page_setup.size, PageSize::Preset(PresetSize::A4));

    let custom = import(&wrap(
        r#"<page-setup><simple-master-page>
            <property name="type">custom</property>
            <property name="height">5in</property>
            <property name="width">7in</property>
            <property name="columns">2</property>
        </simple-master-page></page-setup><body/>"#,
    ));
    match &custom.ir.page_setup.size {
        PageSize::Custom(c) => {
            assert_eq!(c.width.as_f64(), 177.8);
            assert_eq!(c.height.as_f64(), 127.0);
        }
        other => panic!("expected custom size, got {other:?}"),
    }
    // Columns > 1 closes into pageSetup.columns (down-then-across).
    assert_eq!(custom.ir.page_setup.columns, Some(2));

    let missing = import(&wrap("<body/>"));
    let missing_fallback = losses_of(&missing, "loss.decode.fallback");
    assert!(
        messages(&missing_fallback)
            .iter()
            .any(|m| m.contains("no page setup found; letter (BIRT default) assumed")),
        "{missing_fallback:?}"
    );
    assert_eq!(
        missing.ir.page_setup.size,
        PageSize::Preset(PresetSize::Letter)
    );

    let bad_type = import(&wrap(
        r#"<page-setup><simple-master-page><property name="type">a3</property></simple-master-page></page-setup><body/>"#,
    ));
    let bad_fallback = losses_of(&bad_type, "loss.decode.fallback");
    assert!(
        messages(&bad_fallback)
            .iter()
            .any(|m| m.contains("page type 'a3' unsupported; letter assumed")),
        "{bad_fallback:?}"
    );

    let extra_masters = import(&wrap(
        r#"<page-setup>
            <simple-master-page name="First"><property name="type">a4</property></simple-master-page>
            <simple-master-page name="Second"><property name="type">legal</property></simple-master-page>
        </page-setup><body/>"#,
    ));
    let extras = losses_of(&extra_masters, "loss.geometry.extra-pages");
    assert!(
        messages(&extras)
            .iter()
            .any(|m| m.contains("1 extra master page(s) dropped")),
        "{extras:?}"
    );
}

#[test]
fn expressions_map_honestly() {
    let xml = wrap(&format!(
        r#"<data-sets>
          <oda-data-set name="Lines" id="3">{result_set}</oda-data-set>
        </data-sets>
        <parameters>
          <scalar-parameter name="Title" id="5"><property name="dataType">string</property></scalar-parameter>
        </parameters>
        <body>
          <table name="T">
            <property name="dataSet">Lines</property>
            <list-property name="columnBindings">
              <structure><property name="columnName">Name</property><expression name="expression" type="javascript">dataSetRow["Name"]</expression></structure>
              <structure><property name="columnName">Sum</property><expression name="expression" type="javascript">Total.sum(dataSetRow["Qty"])</expression></structure>
              <structure><property name="columnName">Title</property><expression name="expression" type="javascript">params["Title"].value</expression></structure>
              <structure><property name="columnName">Compound</property><expression name="expression" type="javascript">dataSetRow["Qty"] + dataSetRow["Price"]</expression></structure>
              <structure><property name="columnName">Lit</property><expression name="expression" type="javascript">"Fixed"</expression></structure>
              <structure><property name="columnName">Script</property><expression name="expression" type="javascript">new Date().toString()</expression></structure>
            </list-property>
            <detail>
              <row>
                <cell><data name="VName"><property name="resultSetColumn">Name</property></data></cell>
                <cell><data name="VSum"><property name="resultSetColumn">Sum</property></data></cell>
                <cell><data name="VTitle"><property name="resultSetColumn">Title</property></data></cell>
                <cell><data name="VCompound"><property name="resultSetColumn">Compound</property></data></cell>
                <cell><data name="VLit"><property name="resultSetColumn">Lit</property></data></cell>
                <cell><data name="VScript"><property name="resultSetColumn">Script</property></data></cell>
                <cell><data name="VGhost"><property name="resultSetColumn">Ghost</property></data></cell>
                <cell><auto-text><property name="type">page-number</property></auto-text></cell>
              </row>
            </detail>
          </table>
        </body>"#,
        result_set = result_set()
    ));

    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    let kinds: Vec<_> = children.iter().map(|n| n.kind).collect();
    assert_eq!(kinds[0], NodeKind::Field); // plain binding (no note)
    assert_eq!(kinds[1], NodeKind::Field); // aggregate  Qty
    assert_eq!(kinds[2], NodeKind::Field); // param  ?Title
    assert_eq!(kinds[3], NodeKind::Field); // WP5 compound → script binding
    assert_eq!(kinds[4], NodeKind::Text); // literal "Fixed"
    assert_eq!(kinds[5], NodeKind::Field); // WP5 `new Date().toString()` → script
    assert_eq!(kinds[6], NodeKind::Field); // Ghost added from usage

    let summaries = losses_of(&out, "loss.total.summary");
    assert!(summaries.is_empty(), "{summaries:?}");
    // The aggregate lowers into totals[] (D014 / WP4): a display node inside
    // the detail repeat, no binding.
    assert_eq!(out.ir.totals.len(), 1);
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    let display = common::total_displays(&out.ir, &out.ir.totals[0].id)[0]
        .id
        .as_str();
    assert!(
        out.ir.document.children.as_ref().unwrap()[0]
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|n| n.id.as_str() == display && n.kind == NodeKind::Field)
    );
    // Declared parameter: no inference note.
    assert!(
        !messages(&losses_of(&out, "loss.param.inference"))
            .iter()
            .any(|m| m.contains("parameter 'Title' is not declared"))
    );
    // WP5: the compound lowers to a script binding — no compound row; the JS
    // `new Date()` builtin aliases to the cursor clock, so the whole thing is
    // a script too.
    let compound = losses_of(&out, "loss.formula.compound");
    assert!(compound.is_empty(), "{compound:?}");
    let scripts: Vec<_> = common::data_exprs(&out.ir);
    assert_eq!(scripts.len(), 2, "{:?}", common::data_exprs(&out.ir));
    assert!(
        scripts
            .iter()
            .any(|e| e.source.contains("field(\"lines.Qty\")"))
    );
    assert!(
        scripts
            .iter()
            .any(|e| e.source.contains("to_string(now())"))
    );
    // WP6: the body auto-text became a {page} template text node — no row.
    assert!(losses_of(&out, "loss.format.page-numbers").is_empty());
    fn has_page_token(node: &rpt_core::v2::Node) -> bool {
        node.text.as_deref() == Some("{page}")
            || node
                .children
                .as_ref()
                .map(|cs| cs.iter().any(has_page_token))
                .unwrap_or(false)
    }
    assert!(
        out.ir
            .document
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(has_page_token)
    );
    assert!(out.ir.fields.iter().any(|f| f.path == "?Title"));
    assert!(out.ir.fields.iter().any(|f| f.path == "lines.Ghost"));
}

#[test]
fn list_maps_to_repeat_or_static() {
    let with_fields = wrap(&format!(
        r#"<data-sets><oda-data-set name="Lines" id="3">{result_set}</oda-data-set></data-sets>
        <body>
          <list name="L">
            <property name="dataSet">Lines</property>
            <list-property name="columnBindings">
              <structure><property name="columnName">Name</property><expression name="expression" type="javascript">dataSetRow["Name"]</expression></structure>
            </list-property>
            <header><label name="H"><property name="text">Items</property></label></header>
            <detail><data name="D"><property name="resultSetColumn">Name</property></data></detail>
          </list>
        </body>"#,
        result_set = result_set()
    ));
    let out = import(&with_fields);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section); // header content
    assert_eq!(children[1].kind, NodeKind::Repeat);
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "Lines"
    );
    // List header → static content is the final flow mapping (LOSS-MAP
    // loss.band.static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.static").is_empty());

    let static_list = wrap(
        r#"<body>
          <list name="Static">
            <detail><label name="H"><property name="text">Just text</property></label></detail>
          </list>
        </body>"#,
    );
    let out2 = import(&static_list);
    common::validate(&out2.ir);
    assert!(common::repeats(&out2.ir).is_empty());
    // List with no field refs → static content is final (LOSS-MAP
    // loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out2, "loss.band.detail-static").is_empty());
}

#[test]
fn nested_table_becomes_nested_repeat() {
    let xml = wrap(&format!(
        r#"<data-sets><oda-data-set name="Lines" id="3">{result_set}</oda-data-set></data-sets>
        <body>
          <table name="Outer">
            <property name="dataSet">Lines</property>
            <list-property name="columnBindings">
              <structure><property name="columnName">Name</property><expression name="expression" type="javascript">dataSetRow["Name"]</expression></structure>
            </list-property>
            <detail>
              <row><cell>
                <table name="Inner">
                  <property name="dataSet">Lines</property>
                  <list-property name="columnBindings">
                    <structure><property name="columnName">Qty</property><expression name="expression" type="javascript">dataSetRow["Qty"]</expression></structure>
                  </list-property>
                  <detail>
                    <row><cell><data name="InnerQty"><property name="resultSetColumn">Qty</property></data></cell></row>
                  </detail>
                </table>
              </cell></row>
              <row><cell><data name="OuterName"><property name="resultSetColumn">Name</property></data></cell></row>
            </detail>
          </table>
        </body>"#,
        result_set = result_set()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(common::repeats(&out.ir).len(), 2);
    assert!(
        common::repeats(&out.ir)
            .into_iter()
            .all(|r| r.collection_path == "Lines")
    );
    // Nested data regions → nested repeats is final (LOSS-MAP
    // loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.detail-static").is_empty());
}

#[test]
fn missing_data_set_binds_placeholder() {
    let xml = wrap(
        r#"<body>
          <table name="T">
            <detail>
              <row><cell><data name="V"><property name="resultSetColumn">Name</property></data></cell></row>
            </detail>
          </table>
        </body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "data"
    );
    let inference = losses_of(&out, "loss.data.inference");
    assert!(
        messages(&inference)
            .iter()
            .any(|m| m.contains("data region 'T' has no dataSet")),
        "{inference:?}"
    );
}

#[test]
fn static_only_table_maps_to_static_content() {
    let xml = wrap(
        r#"<body>
          <table name="Layout">
            <header><row><cell><label name="L"><property name="text">Just text</property></label></cell></row></header>
          </table>
        </body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(common::repeats(&out.ir).is_empty());
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section);
    // Static-only table → static content is final (LOSS-MAP
    // loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.detail-static").is_empty());
}

#[test]
fn highlight_rules_and_format_strings_are_reported() {
    let xml = wrap(&format!(
        r#"<data-sets><oda-data-set name="Lines" id="3">{result_set}</oda-data-set></data-sets>
        <body>
          <table name="T">
            <property name="dataSet">Lines</property>
            <list-property name="columnBindings">
              <structure><property name="columnName">Qty</property><expression name="expression" type="javascript">dataSetRow["Qty"]</expression></structure>
            </list-property>
            <detail>
              <row><cell>
                <data name="V">
                  <property name="resultSetColumn">Qty</property>
                  <property name="format">0.00</property>
                  <list-property name="highlightRules">
                    <structure><expression name="testExpression" type="javascript">true</expression><property name="backgroundColor">#FF0000</property></structure>
                  </list-property>
                </data>
              </cell></row>
            </detail>
          </table>
        </body>"#,
        result_set = result_set()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    let conditional = losses_of(&out, "loss.style.conditional");
    assert!(
        messages(&conditional)
            .iter()
            .any(|m| m.contains("highlight rules (conditional styling) ignored")),
        "{conditional:?}"
    );
    // WP6 Formato: the recognized ormat token attaches to the field.
    assert!(losses_of(&out, "loss.format.patterns").is_empty());
    let qty = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "lines.Qty")
        .expect("Qty field");
    assert_eq!(
        qty.format
            .as_ref()
            .map(|f| (f.kind.clone(), f.pattern.as_str())),
        Some((rpt_core::v2::FormatKind::Number, "0.00"))
    );
}

#[test]
fn grid_free_form_and_unknown_items() {
    let xml = wrap(
        r#"<body>
          <grid name="Layout">
            <row><cell><label name="G"><property name="text">Grid text</property></label></cell></row>
          </grid>
          <free-form name="FF"><label name="F"><property name="text">Free text</property></label></free-form>
          <image name="Logo"/>
          <mystery name="M"/>
        </body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section);
    assert_eq!(children[1].kind, NodeKind::Section);
    // WP9 (docs/FORMAT.md §Images): the `<image>` item lowers to an image
    // node; the source carries no bytes, so it is a placement without data
    // (honest empty box, no row).
    assert_eq!(children[2].kind, NodeKind::Image);
    assert!(children[2].image.is_none());
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    let fallback = losses_of(&out, "loss.decode.fallback");
    assert!(
        messages(&fallback)
            .iter()
            .any(|m| m.contains("object 'M' (unsupported item 'mystery') dropped")),
        "{fallback:?}"
    );
}

#[test]
fn style_name_resolution_and_missing_style() {
    let xml = wrap(
        r#"<styles>
          <style name="Base"><property name="font-family">Arial</property><property name="text-align">right</property></style>
        </styles>
        <body>
          <label name="L1"><property name="text">One</property><property name="styleName">Base</property><property name="text-align">left</property></label>
          <label name="L2"><property name="text">Two</property><property name="styleName">Ghost</property></label>
        </body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let hints = children[0].style_hints.as_ref().unwrap();
    assert_eq!(hints.font_family.as_deref(), Some("Arial"));
    assert_eq!(
        hints
            .h_align
            .map(|a| match a {
                rpt_core::HAlign::Left => "left",
                rpt_core::HAlign::Center => "center",
                rpt_core::HAlign::Right => "right",
                rpt_core::HAlign::Justify => "justify",
            })
            .as_deref(),
        Some("left")
    );
    let refs = losses_of(&out, "loss.style.refs");
    assert!(
        messages(&refs)
            .iter()
            .any(|m| m.contains("style 'Ghost' is not declared")),
        "{refs:?}"
    );
}

#[test]
fn mixed_page_band_maps_to_role_section() {
    let xml = wrap(
        r#"<page-setup>
          <simple-master-page>
            <page-header>
              <label name="H"><property name="text">Header</property></label>
              <image name="Logo"/>
            </page-header>
          </simple-master-page>
        </page-setup>
        <body><label name="T"><property name="text">Body</property></label></body>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The page band keeps the pageHeader role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(children[1].kind, NodeKind::Text); // body label
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    // WP9 (docs/FORMAT.md §Images): the band's `<image>` lowers to an image
    // node inside the role section (placement without data — no row).
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    let band_children = children[0].children.as_ref().unwrap();
    assert!(
        band_children
            .iter()
            .any(|n| n.kind == NodeKind::Image && n.image.is_none()),
        "{band_children:?}"
    );
    assert!(out.ir.page_setup.running_header.is_none());
}

#[test]
fn invalid_xml_and_encoding_fail_with_reason() {
    let err = import_birt(b"<report>", &opts()).unwrap_err();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_birt(&[0x80], &opts()).unwrap_err();
    assert!(err.contains("unsupported encoding"), "err: {err}");
    let err = import_birt("<foo/>".as_bytes(), &opts()).unwrap_err();
    assert!(err.contains("expected 'report'"), "err: {err}");
}

#[test]
fn missing_body_is_reported() {
    let out = import(&wrap(
        r#"<page-setup><simple-master-page><property name="type">a4</property></simple-master-page></page-setup>"#,
    ));
    common::validate(&out.ir);
    let no_body = losses_of(&out, "loss.decode.no-body");
    assert!(
        messages(&no_body)
            .iter()
            .any(|m| m.contains("no <body> found")),
        "{no_body:?}"
    );
    assert!(out.ir.document.children.is_none());
}

#[test]
fn chart_model_lowers_the_closed_shape_and_shells_stay_open() {
    // A `<extended-item extensionName="Chart">` whose xmlRepresentation model
    // parses to the closed shape (ChartWithAxes/Bar: the first Text axis is
    // the category over one plain row field, the Linear axis carries one
    // series aggregating one field) lowers; the corpus's shell (no
    // xmlRepresentation at all) keeps its honest Open row.
    let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<model:ChartWithAxes xmlns:model="http://www.eclipse.org/birt/2005/chart/model">
  <Type>Bar</Type>
  <Axis>
    <Type>Text</Type>
    <SeriesDefinitions>
      <SeriesDefinition>
        <Series>
          <DataDefinition>
            <Definition>row["Category"]</Definition>
          </DataDefinition>
        </Series>
      </SeriesDefinition>
    </SeriesDefinitions>
  </Axis>
  <Axis>
    <Type>Linear</Type>
    <SeriesDefinitions>
      <SeriesDefinition>
        <Series>
          <DataDefinition>
            <Definition>row["Qty"]</Definition>
            <AggregateFunction>Sum</AggregateFunction>
          </DataDefinition>
        </Series>
      </SeriesDefinition>
    </SeriesDefinitions>
  </Axis>
</model:ChartWithAxes>"#;
    let xml = wrap(&format!(
        r#"<data-sets>
          <oda-data-set extensionID="x" name="Lines" id="3">
            <property name="dataSource">Main</property>
            <property name="queryText">SELECT Name, Qty FROM OrderLines</property>
            {result_set}
          </oda-data-set>
        </data-sets>
        <body>
          <extended-item extensionName="Chart" name="QtyChart" id="23">
            <property name="height">3in</property>
            <property name="xmlRepresentation"><![CDATA[{model}]]></property>
          </extended-item>
          <extended-item extensionName="Chart" name="Shell" id="24">
            <property name="height">3in</property>
          </extended-item>
        </body>"#,
        result_set = result_set(),
        model = model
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
        .expect("the modeled chart lowers");
    let def = node.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, ChartKind::Bar);
    assert_eq!(def.category_path, "Category");
    assert_eq!(def.series.len(), 1);
    assert_eq!(def.series[0].path, "Qty");
    assert_eq!(def.series[0].agg, rpt_core::TotalKind::Sum);
    for path in ["Category", "Qty"] {
        assert!(ir.fields.iter().any(|f| f.path == path), "{path}");
    }
    // The shell keeps its honest Open row.
    let charts = losses_of(&out, "loss.kind.chart");
    assert_eq!(charts.len(), 1, "{charts:?}");
    assert!(
        messages(&charts)[0].contains("chart 'Shell' carries no chart model"),
        "{charts:?}"
    );
}
