mod common;

use rpt_core::v2::{ChartKind, FieldType};
use rpt_core::{NodeKind, PageSize, PresetSize, TotalKind};
use rpt_import_core::{ImportedProject, JrxmlImportOptions, import_jrxml, probe_jrxml};

fn opts() -> JrxmlImportOptions {
    JrxmlImportOptions {
        source_name: "test.jrxml".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_jrxml(xml.as_bytes(), &opts()).expect("valid JRXML fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// jrxml; every loss assertion goes through ir.losses by catalogId.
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

fn wrap(inner: &str) -> String {
    format!(r#"<jasperReport name="Test" pageWidth="612" pageHeight="792">{inner}</jasperReport>"#)
}

fn fields_catalog() -> &'static str {
    r#"<field name="Name" class="java.lang.String"/>
    <field name="Qty" class="java.lang.Integer"/>
    <field name="Price" class="java.math.BigDecimal"/>
    <field name="OrderedOn" class="java.util.Date"/>
    <field name="Flag" class="java.lang.Boolean"/>
    <field name="Blob" class="com.example.Custom"/>"#
}

#[test]
fn probe_accepts_jrxml_and_rejects_other_xml() {
    assert!(probe_jrxml(wrap("").as_bytes()).is_ok());
    assert!(!probe_jrxml("<html><body/></html>".as_bytes()).is_ok());
    let reason = probe_jrxml("<html><body/></html>".as_bytes()).unwrap_err();
    assert!(
        reason.contains("expected 'jasperReport'"),
        "reason: {reason}"
    );
    assert!(probe_jrxml(b"not xml at all").is_err());
    assert!(probe_jrxml(&[0x80]).is_err());
}

#[test]
fn probe_decodes_bom() {
    let bom = format!("\u{feff}{}", wrap(""));
    assert!(probe_jrxml(bom.as_bytes()).is_ok());
}

#[test]
fn imports_end_to_end() {
    let xml = wrap(&format!(
        r#"<queryString><![CDATA[SELECT Name, Qty, Price FROM OrderLines]]></queryString>
        {fields}
        <parameter name="Title" class="java.lang.String"/>
        <parameter name="REPORT_CONNECTION" class="java.sql.Connection"/>
        <variable name="TotalQty" class="java.lang.Double" calculation="Sum">
            <variableExpression>$F{{Qty}}</variableExpression>
        </variable>
        <style name="Base" fontName="Arial" fontSize="10"/>
        <style name="Heading" parent="Base" isBold="true" hTextAlign="Right" fontSize="16"/>
        <title>
            <band height="50">
                <staticText>
                    <reportElement key="DocTitle" x="0" y="0" width="552" height="30"/>
                    <text><![CDATA[Order summary]]></text>
                </staticText>
                <image><reportElement key="Logo" x="500" y="0" width="50" height="30"/></image>
            </band>
        </title>
        <pageHeader>
            <band height="30">
                <staticText><textElement><font size="9"/></textElement><text>Monthly</text></staticText>
                <textField>
                    <textElement textAlignment="Right"/>
                    <textFieldExpression>$P{{Title}}</textFieldExpression>
                </textField>
            </band>
        </pageHeader>
        <columnHeader>
            <band height="20">
                <staticText><reportElement key="LblName"/><textElement><font isBold="true"/></textElement><text>Name</text></staticText>
                <staticText><reportElement key="LblQty"/><textElement><font isBold="true"/></textElement><text>Qty</text></staticText>
            </band>
        </columnHeader>
        <detail>
            <band height="20">
                <textField>
                    <reportElement key="ValName"/>
                    <textFieldExpression class="java.lang.String">$F{{Name}}</textFieldExpression>
                </textField>
                <textField>
                    <reportElement key="ValQty"/>
                    <textElement textAlignment="Right"/>
                    <textFieldExpression>$F{{Qty}}</textFieldExpression>
                </textField>
                <textField>
                    <reportElement key="Compound"/>
                    <textFieldExpression>$F{{Qty}} * $F{{Price}}</textFieldExpression>
                </textField>
            </band>
        </detail>
        <summary>
            <band height="30">
                <staticText><reportElement key="LblTotal"/><text>Total</text></staticText>
                <textField>
                    <reportElement key="ValTotal"/>
                    <textFieldExpression>$V{{TotalQty}}</textFieldExpression>
                </textField>
            </band>
        </summary>
        <pageFooter>
            <band height="20">
                <textField>
                    <textFieldExpression>$V{{PAGE_NUMBER}}</textFieldExpression>
                </textField>
            </band>
        </pageFooter>"#,
        fields = fields_catalog()
    ));

    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: 612x792 px @72dpi snaps to Letter.
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));

    // Fields: typed from the class attribute + parameter; unknown class → string.
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "orderlines.Qty" && f.kind == FieldType::Number)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "orderlines.Price" && f.kind == FieldType::Number)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "orderlines.OrderedOn" && f.kind == FieldType::Date)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "orderlines.Flag" && f.kind == FieldType::Boolean)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "orderlines.Blob" && f.kind == FieldType::String)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "?Title" && f.kind == FieldType::String)
    );

    // Positioned layout (schema "2"): bands become framed sections, page bands
    // become role sections stamped on every page.
    assert_eq!(ir.layout, rpt_core::Layout::Positioned);
    assert_eq!(ir.schema_version, "2");

    // Body: title section (text + dropped image), page header role, column
    // header section, repeat, summary section.
    let children = ir.document.children.as_ref().unwrap();
    let page_header = &children[1];
    assert_eq!(page_header.role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(
        page_header.frame.as_ref().unwrap().height.as_f64(),
        10.583 // 30 px @72 = 10.5833… mm
    );
    // WP6: $V{PAGE_NUMBER} became the {page} template token (bool dead).
    assert_eq!(ir.page_setup.show_page_numbers, None);
    fn has_page_token(node: &rpt_core::v2::Node) -> bool {
        node.text.as_deref() == Some("{page}")
            || node
                .children
                .as_ref()
                .map(|cs| cs.iter().any(has_page_token))
                .unwrap_or(false)
    }
    assert!(
        ir.document
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(has_page_token)
    );
    assert!(ir.page_setup.running_header.is_none());

    // Golden frames: 552 px @72 = 194.733 mm; band height 30 px = 10.583 mm.
    let doc_title = &children[0].children.as_ref().unwrap()[0];
    let f = doc_title.frame.as_ref().unwrap();
    assert_eq!(f.width.as_f64(), 194.733);
    assert_eq!(f.height.as_f64(), 10.583);

    // Repeat: the detail band height (20 px = 7.056 mm) is the row stride.
    let repeat_node = &children[3];
    assert_eq!(repeat_node.frame.as_ref().unwrap().height.as_f64(), 7.056);

    // Body: title section (text + image node), page header role, column
    // header section, repeat, summary section.
    assert_eq!(children[0].kind, NodeKind::Section); // title
    // WP9 (docs/FORMAT.md §Images): the Logo `<image>` lowers to an image
    // node; the pinned source references a classpath expression, so it is a
    // placement without data (empty box, no row).
    assert_eq!(children[0].children.as_ref().unwrap().len(), 2);
    assert_eq!(
        children[0].children.as_ref().unwrap()[1].kind,
        NodeKind::Image
    );
    assert!(children[0].children.as_ref().unwrap()[1].image.is_none());
    let column_header = children[2].children.as_ref().unwrap();
    assert!(column_header.iter().all(|n| n.kind == NodeKind::Text));
    assert!(
        column_header
            .iter()
            .all(|n| n.style_hints.as_ref().unwrap().bold == Some(true))
    );
    assert_eq!(children[3].kind, NodeKind::Repeat);
    let repeat_children = children[3].children.as_ref().unwrap();
    // WP5: the `$F{Qty} * $F{Price}` compound lowers to a script binding, so
    // the repeat row holds three field nodes (two plain, one script).
    assert_eq!(repeat_children.len(), 3);
    assert!(repeat_children.iter().all(|n| n.kind == NodeKind::Field));
    assert!(repeat_children.iter().any(|n| {
        n.style_hints
            .as_ref()
            .is_some_and(|s| s.h_align == Some(rpt_core::HAlign::Right))
    }));
    assert_eq!(children[4].kind, NodeKind::Section); // summary

    // Repeat binds the queryString FROM table; alias sanitized.
    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "OrderLines");
    assert_eq!(repeat.alias, "orderlines");

    // Data sources: name/qty fields bound with the loop alias (the grand total
    // is a `totals[]` display node without data, WP4). The page-header
    // parameter binds as a field inside the role section.
    assert!(common::data_paths(ir).contains(&"orderlines.Name"));
    assert_eq!(
        common::data_paths(ir)
            .iter()
            .filter(|path| **path == "orderlines.Qty")
            .count(),
        1
    );
    assert!(common::data_paths(ir).contains(&"?Title"));
    assert_eq!(ir.totals.len(), 1);
    assert_eq!(ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(ir.totals[0].field_path, "Qty");
    let display = common::total_displays(ir, &ir.totals[0].id)[0].id.as_str();
    assert!(common::node_by_id(ir, display).unwrap().data.is_none());

    // Loss ledger.
    let connections = losses_of(&out, "loss.data.connections");
    assert!(
        connections.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("queryString execution stays with the host")),
        "{connections:?}"
    );
    // CE2: the framework-injected parameter is a first-class declaration (the
    // prompt is the parameter name), not a skipped construct.
    assert!(losses_of(&out, "loss.param.builtin").is_empty());
    let builtin = ir
        .fields
        .iter()
        .find(|f| f.path == "?REPORT_CONNECTION")
        .expect("built-in parameter declared");
    assert_eq!(builtin.prompt.as_deref(), Some("REPORT_CONNECTION"));
    assert_eq!(builtin.kind, FieldType::String);
    // WP4: the sample's only variable (TotalQty, calculation=Sum over $F{Qty})
    // lowers into totals[], so the declarations note retires.
    let variables = losses_of(&out, "loss.formula.variables");
    assert!(variables.is_empty(), "{variables:?}");
    // WP9: the Logo image lowers to a node without data — the kind rows are
    // gone.
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    // WP5: the `$F{Qty} * $F{Price}` compound lowers to a script binding — no
    // compound row (the construct is in the IR).
    let compound = losses_of(&out, "loss.formula.compound");
    assert!(
        !compound.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("'$F{Qty} * $F{Price}' dropped")),
        "{compound:?}"
    );
    // CE2: the repeat binds the declared main-dataset source — no inference
    // row; the source carries the model built from the declared fields.
    assert!(losses_of(&out, "loss.data.inference").is_empty());
    let source = &ir.data_sources[0];
    assert_eq!(source.id, "OrderLines");
    let model = source.model.as_ref().expect("main dataset model");
    assert_eq!(model.root.name, "OrderLines");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
    // The TotalQty summary lowers into totals[] (D014 / WP4): no summary row.
    let summaries = losses_of(&out, "loss.total.summary");
    assert!(summaries.is_empty(), "{summaries:?}");
    let types = losses_of(&out, "loss.format.field-types");
    assert!(
        types.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("field 'Blob' class 'com.example.Custom' treated as string")),
        "{types:?}"
    );
    // Geometry closes into frames (WP3): the flattening note no longer exists.
    assert!(losses_of(&out, "loss.geometry.positions").is_empty());
    assert!(losses_of(&out, "loss.band.page-joined").is_empty());
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
}

#[test]
fn page_setup_units_and_fallbacks() {
    let out = import(&wrap(
        r#"<detail><band><staticText><text>Body</text></staticText></band></detail>"#,
    ));
    common::validate(&out.ir);
    assert_eq!(out.ir.page_setup.size, PageSize::Preset(PresetSize::Letter));

    let custom = import(
        r#"<jasperReport name="C" pageWidth="500" pageHeight="700" topMargin="20" leftMargin="72"><detail><band><staticText><text>Body</text></staticText></band></detail></jasperReport>"#,
    );
    let ps = &custom.ir.page_setup;
    match &ps.size {
        PageSize::Custom(c) => {
            assert_eq!(c.width.as_f64(), 176.389);
            assert_eq!(c.height.as_f64(), 246.944);
        }
        other => panic!("expected custom size, got {other:?}"),
    }
    assert_eq!(ps.margins.top.as_f64(), 7.1);
    assert_eq!(ps.margins.left.as_f64(), 25.4);
    assert_eq!(ps.margins.right.as_f64(), 0.0);

    // The DTD declares A4 defaults: absent attributes are a typed warning.
    let missing = import(
        "<jasperReport><detail><band><staticText><text>Body</text></staticText></band></detail></jasperReport>",
    );
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "decode.page-default"
                && d.message.contains("pageWidth attribute missing")),
        "{:?}",
        missing.diagnostics
    );
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "decode.page-default"
                && d.message.contains("pageHeight attribute missing")),
        "{:?}",
        missing.diagnostics
    );
    assert_eq!(missing.ir.page_setup.size, PageSize::Preset(PresetSize::A4));

    // A present but unparseable attribute is malformed: the import fails.
    let bad = import_jrxml(
        r#"<jasperReport pageWidth="wide" pageHeight="700"/>"#.as_bytes(),
        &opts(),
    )
    .expect_err("an unparseable width fails the import");
    assert_eq!(bad.code, "decode.value-unparseable");
    assert_eq!(bad.source_ref, "pageWidth");
}

#[test]
fn multi_column_maps_to_columns_and_new_page_flags_are_reported() {
    let xml = r#"<jasperReport name="Test" pageWidth="612" pageHeight="792" columnCount="2" columnSpacing="10" isTitleNewPage="true" isSummaryNewPage="true">
        <detail><band><staticText><text>x</text></staticText></band></detail>
    </jasperReport>"#;
    let out = import(xml);
    common::validate(&out.ir);
    // columnCount > 1 closes into pageSetup.columns (the paginator fills
    // down-then-across); the declared column spacing is dropped, noted.
    assert_eq!(out.ir.page_setup.columns, Some(2));
    let multi = losses_of(&out, "loss.geometry.multi-column");
    assert!(
        multi.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("columnSpacing dropped")),
        "{multi:?}"
    );
    let breaks = losses_of(&out, "loss.geometry.page-breaks");
    assert!(
        breaks.iter().any(|e| e.source_ref == "isTitleNewPage"
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("title new-page behavior dropped")),
        "{breaks:?}"
    );
    assert!(
        breaks.iter().any(|e| e.source_ref == "isSummaryNewPage"
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("summary new-page behavior dropped")),
        "{breaks:?}"
    );
}

#[test]
fn expressions_lower_to_scripts() {
    let xml = wrap(&format!(
        r#"{fields}
        <detail>
            <band height="20">
                <staticText><text>Invoice</text></staticText>
                <textField><textFieldExpression>"Total"</textFieldExpression></textField>
                <textField><textFieldExpression>"a" + "b"</textFieldExpression></textField>
                <textField><textFieldExpression>"Prefix: " + $F{{Name}}</textFieldExpression></textField>
                <textField><textFieldExpression>new java.util.Date()</textFieldExpression></textField>
                <textField><textFieldExpression>$V{{REPORT_COUNT}}</textFieldExpression></textField>
                <textField><textFieldExpression>$P!{{Sql}}</textFieldExpression></textField>
                <textField><textFieldExpression>$F{{Ghost}} + $P{{Extra}}</textFieldExpression></textField>
                <textField pattern="0.00"><textFieldExpression>$F{{Price}}</textFieldExpression></textField>
                <textField>
                    <reportElement key="Hidden"><printWhenExpression>$F{{Flag}}</printWhenExpression></reportElement>
                    <textFieldExpression>"never"</textFieldExpression>
                </textField>
            </band>
        </detail>"#,
        fields = fields_catalog()
    ));

    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();

    let quoted = children
        .iter()
        .find(|n| n.id.as_str() == "text-2")
        .expect("quoted literal becomes a text node");
    assert_eq!(quoted.text.as_deref(), Some("Total"));

    // WP5: compounds lower to whole Rhai. `"a" + "b"` and `"Prefix: " +
    // $F{Name}` are scripts now — the compound family emits no rows for them.
    let compound = losses_of(&out, "loss.formula.compound");
    assert!(
        !compound
            .iter()
            .any(|e| e.message.as_deref().unwrap_or("").contains("\"a\" + \"b\"")),
        "{compound:?}"
    );
    assert!(
        !compound
            .iter()
            .any(|e| e.message.as_deref().unwrap_or("").contains("Prefix: ")),
        "{compound:?}"
    );
    // Ring 3: a JDK class call is OutOfScope (foreignRuntime), not a dropped
    // formula and not a silent blank.
    let foreign = losses_of(&out, "loss.kind.foreign");
    assert!(
        foreign.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("new java.util.Date()")
            && e.message
                .as_deref()
                .unwrap_or("")
                .starts_with("foreignRuntime:")),
        "{foreign:?}"
    );
    assert!(
        !compound.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("$F{Ghost} + $P{Extra}")),
        "{compound:?}"
    );
    // Script bindings for the lowered compounds (no fallback fieldPath).
    let scripts = common::data_exprs(&out.ir);
    assert_eq!(scripts.len(), 3, "{:?}", common::data_exprs(&out.ir));
    assert!(
        common::data_nodes(&out.ir)
            .iter()
            .filter(|node| node.data.as_ref().is_some_and(|data| data.expr.is_some()))
            .all(|node| node.data.as_ref().unwrap().field_path.is_none())
    );
    // WP4: the row counter REPORT_COUNT lowers into totals[] (report-scope
    // record count); COLUMN_NUMBER/COLUMN_COUNT keep their print-state rows.
    assert!(losses_of(&out, "loss.formula.print-state").is_empty());
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    let counts: Vec<_> = out
        .ir
        .totals
        .iter()
        .filter(|t| t.kind == rpt_core::TotalKind::Count)
        .collect();
    assert_eq!(counts.len(), 1, "{:?}", out.ir.totals);
    assert_eq!(counts[0].scope, rpt_core::TotalScope::Report);
    assert!(
        losses_of(&out, "loss.data.connections").iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("$P!{Sql}")
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("string-injection")),
        "{:?}",
        losses_of(&out, "loss.data.connections")
    );
    // WP6 Formato: the pattern attribute attaches to the bound field —
    // no row for a recognized token. The detail band binds the placeholder
    // collection (`data`: no queryString), so the field carries its alias head.
    assert!(losses_of(&out, "loss.format.patterns").is_empty());
    let price = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "test.Price")
        .expect("Price field");
    assert_eq!(
        price
            .format
            .as_ref()
            .map(|f| (f.kind.clone(), f.pattern.as_str())),
        Some((rpt_core::v2::FormatKind::Number, "0.00"))
    );
    // WP7 (docs/FORMAT.md §Visibility): the print-when expression lowers to the
    // visibility guard — show-when-true negates to hide-when (`!(field(…))`).
    // No Open row, never an always-visible object.
    assert!(losses_of(&out, "loss.cond.suppress").is_empty());
    let guard = common::node_guard(&out.ir, "Hidden")
        .expect("the print-when element carries a visibility guard");
    let script = guard.as_ref().expect("the guard lowers to Rhai");
    assert_eq!(script.lang, "rhai");
    assert_eq!(
        script.source, "!(field(\"test.Flag\"))",
        "{:?}",
        script.source
    );
    // WP5: the compound's usages join fields[] from usage (Ghost, ?Extra);
    // the main dataset's alias heads the detail-bound field.
    assert!(out.ir.fields.iter().any(|f| f.path == "test.Ghost"));
    assert!(out.ir.fields.iter().any(|f| f.path == "?Extra"));
}

#[test]
fn field_copy_variables_bind_to_their_field() {
    let xml = wrap(&format!(
        r#"{fields}
        <variable name="Copy" class="java.lang.String">
            <variableExpression>$F{{Name}}</variableExpression>
        </variable>
        <detail><band height="20">
            <textField><textFieldExpression>$F{{Name}}</textFieldExpression></textField>
            <textField><textFieldExpression>"N: " + $V{{Copy}}</textFieldExpression></textField>
        </band></detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    assert_eq!(children.len(), 2);
    // WP4: a `calculation`-less variable over a plain field is an exact alias.
    // WP5: the `"N: " + $V{Copy}` compound inlines the variable's expression
    // as a script binding (no fallback fieldPath next to the script).
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    assert_eq!(
        common::data_paths(&out.ir)
            .iter()
            .filter(|path| **path == "test.Name")
            .count(),
        1
    );
    let script = common::data_exprs(&out.ir)
        .into_iter()
        .next()
        .expect("the variable compound lowers to a script");
    assert!(script.source.contains("field(\"test.Name\")"));

    // D018 / CE4: an undeclared `$V{X}` usage is a dangling reference — the
    // import fails with a precise code, never a silent drop.
    let missing = wrap(&format!(
        r#"{fields}
        <detail><band height="20">
            <textField><textFieldExpression>$V{{Missing}}</textFieldExpression></textField>
        </band></detail>"#,
        fields = fields_catalog()
    ));
    let error =
        import_jrxml(missing.as_bytes(), &opts()).expect_err("an undeclared variable fails");
    assert_eq!(error.code, "decode.reference-unknown");
}

#[test]
fn builtin_parameters_bind_like_declared_parameters() {
    let xml = wrap(
        r#"<parameter name="REPORT_LOCALE" class="java.util.Locale"/>
        <detail><band height="20">
            <textField><textFieldExpression>$P{REPORT_LOCALE}</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let field = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "?REPORT_LOCALE")
        .expect("built-in parameter declared");
    assert_eq!(field.prompt.as_deref(), Some("REPORT_LOCALE"));
    assert!(common::data_paths(&out.ir).contains(&"?REPORT_LOCALE"));
    assert!(losses_of(&out, "loss.param.builtin").is_empty());
}

#[test]
fn unrepresentable_column_names_keep_the_field_without_a_model_path() {
    // CE2: a column the model grammar cannot name keeps its bindable field
    // (sourceId) but no modelPath — never a dangling reference.
    let xml = wrap(
        r#"<field name="2ndQty" class="java.lang.Integer"/>
        <detail><band><staticText><text>Body</text></staticText></band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let field = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "test.2ndQty")
        .expect("declared column");
    assert_eq!(field.source_id.as_deref(), Some("Test"));
    assert_eq!(field.model_path, None);
    assert!(out.ir.data_sources[0].model.is_none());
}

#[test]
fn duplicate_field_declarations_in_one_source_merge_to_mixed() {
    // CE2 (D019): a repeated declaration inside one source is the same column
    // declared twice; a kind conflict becomes the explicit `mixed` leaf — no
    // first-wins and no row.
    let xml = wrap(
        r#"<field name="Qty" class="java.lang.Integer"/>
        <field name="Qty" class="java.lang.String"/>
        <detail><band height="20">
            <textField><textFieldExpression>$F{Qty}</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(losses_of(&out, "loss.format.dup-fields").is_empty());
    let field = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "test.Qty")
        .expect("merged column");
    assert_eq!(field.kind, FieldType::String);
    let model = out.ir.data_sources[0]
        .model
        .as_ref()
        .expect("dataset model");
    let item = model.root.item.as_ref().expect("row item");
    let leaf = item
        .children
        .as_ref()
        .unwrap()
        .iter()
        .find(|node| node.name == "Qty")
        .expect("Qty leaf");
    assert_eq!(leaf.kind, rpt_core::v2::ModelKind::Mixed);
}

#[test]
fn static_only_detail_maps_to_static_content() {
    let xml = wrap(
        r#"<queryString><![CDATA[SELECT a FROM OrderLines]]></queryString>
        <detail><band height="20"><staticText><text>Just text</text></staticText></band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(common::repeats(&out.ir).is_empty());
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section);
    // Detail with no field refs → static content is the final flow mapping
    // (LOSS-MAP loss.band.detail-static, closure flow): no ledger entry.
    assert!(losses_of(&out, "loss.band.detail-static").is_empty());
}

#[test]
fn missing_from_table_binds_the_report_dataset() {
    let xml = wrap(&format!(
        r#"<queryString><![CDATA[/orders/order[@id]]]></queryString>
        {fields}
        <detail><band height="20">
            <textField><textFieldExpression>$F{{Name}}</textFieldExpression></textField>
        </band></detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    // CE2: a query without a FROM table binds the report's own dataset (the
    // declared `<jasperReport name>`), never a placeholder collection.
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "Test"
    );
    assert!(losses_of(&out, "loss.data.inference").is_empty());
    let model = out.ir.data_sources[0]
        .model
        .as_ref()
        .expect("dataset model");
    assert_eq!(model.root.name, "Test");
}

#[test]
fn no_query_binds_the_report_dataset() {
    let xml = wrap(&format!(
        r#"{fields}
        <detail><band height="20">
            <textField><textFieldExpression>$F{{Name}}</textFieldExpression></textField>
        </band></detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "Test"
    );
    assert!(losses_of(&out, "loss.data.inference").is_empty());
}

#[test]
fn groups_lower_with_their_bands() {
    let xml = wrap(&format!(
        r#"{fields}
        <group name="Category">
            <groupExpression><![CDATA[$F{{Category}}]]></groupExpression>
            <groupHeader>
                <band height="20">
                    <staticText><reportElement key="GH"/><text>Category header</text></staticText>
                    <textField><reportElement key="GHKey"/><textFieldExpression>$F{{Category}}</textFieldExpression></textField>
                </band>
            </groupHeader>
            <groupFooter>
                <band height="20"><staticText><reportElement key="GF"/><text>Category footer</text></staticText></band>
            </groupFooter>
        </group>
        <detail><band height="20">
            <textField><textFieldExpression>$F{{Name}}</textFieldExpression></textField>
        </band></detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    // WP8 (docs/FORMAT.md §Groups): the group key and its bands lower into
    // `repeats[].groups` — the bands print at the group boundaries the
    // paginator emits, not as static body sections; no ledger rows remain.
    let repeat = common::first_repeat(&out.ir).unwrap();
    assert_eq!(repeat.groups.len(), 1);
    let group = &repeat.groups[0];
    assert_eq!(group.key_path, "Category");
    assert_eq!(
        group.header.as_ref().unwrap().children.as_ref().unwrap()[0]
            .text
            .as_deref(),
        Some("Category header")
    );
    // WP4 follow-up: the group band renders inside the repeat with the
    // boundary row active — its `$F{}` binding carries the loop alias (the
    // placeholder `data` here: no queryString in the fixture) and resolves
    // per group instance.
    assert_eq!(
        common::node_data_path(&out.ir, "GHKey"),
        Some("test.Category")
    );
    assert_eq!(
        group.footer.as_ref().unwrap().children.as_ref().unwrap()[0]
            .text
            .as_deref(),
        Some("Category footer")
    );
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
}

#[test]
fn last_page_footer_falls_back_or_is_dropped() {
    let xml = wrap(
        r#"<lastPageFooter>
            <band height="20"><staticText><text>The End</text></staticText></band>
        </lastPageFooter>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    let last_page = losses_of(&out, "loss.band.last-page");
    assert!(
        last_page.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("lastPageFooter mapped as the page footer")),
        "{last_page:?}"
    );

    let both = wrap(
        r#"<pageFooter>
            <band height="20"><staticText><text>Every page</text></staticText></band>
        </pageFooter>
        <lastPageFooter>
            <band height="20"><staticText><text>The End</text></staticText></band>
        </lastPageFooter>"#,
    );
    let out2 = import(&both);
    common::validate(&out2.ir);
    let roles: Vec<_> = out2
        .ir
        .document
        .children
        .as_ref()
        .unwrap()
        .iter()
        .filter(|n| n.role == Some(rpt_core::v2::Role::PageFooter))
        .collect();
    assert_eq!(roles.len(), 1);
    assert_eq!(
        roles[0].children.as_ref().unwrap()[0].text.as_deref(),
        Some("Every page")
    );
    let dropped = losses_of(&out2, "loss.band.last-page");
    assert!(
        dropped.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("lastPageFooter dropped")),
        "{dropped:?}"
    );
}

#[test]
fn mixed_page_band_maps_to_role_section() {
    let xml = wrap(
        r#"<pageHeader>
            <band height="30">
                <staticText><text>Header</text></staticText>
                <subreport><subreportExpression>"orders.jasper"</subreportExpression></subreport>
            </band>
        </pageHeader>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The page band keeps the pageHeader role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    let section = children[0].children.as_ref().unwrap();
    assert_eq!(section[0].kind, NodeKind::Text);
    assert_eq!(
        section[1].text.as_deref(),
        Some("[subreport: orders.jasper]")
    );
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    assert!(out.ir.page_setup.running_header.is_none());
}

#[test]
fn decorative_drawings_drop_from_role_bands() {
    let xml = wrap(
        r#"<pageFooter>
            <band height="20">
                <line><reportElement key="Rule"/></line>
                <staticText><text>Footer</text></staticText>
            </band>
        </pageFooter>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    assert_eq!(children[0].children.as_ref().unwrap().len(), 1); // line dropped
    let shapes = losses_of(&out, "loss.geometry.shapes");
    assert!(
        shapes.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("object 'Rule' (line) dropped")),
        "{shapes:?}"
    );
}

#[test]
fn negative_coordinates_stay_signed() {
    // Overlap/out-of-band art is a coordinate, not a loss (FORMAT.md): x/y
    // import as signed millimetres; extents stay non-negative.
    let xml = wrap(
        r#"<detail><band height="20">
            <staticText>
                <reportElement key="Art" x="-10" y="-5" width="100" height="10"/>
                <text>out of band</text>
            </staticText>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let node = &out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap()[0];
    let f = node.frame.as_ref().unwrap();
    assert_eq!(f.x.as_f64(), -3.528); // -10 px @72
    assert_eq!(f.y.as_f64(), -1.764); // -5 px @72
    assert_eq!(f.width.as_f64(), 35.278);
    assert_eq!(f.height.as_f64(), 3.528);
}

#[test]
fn styles_resolve_parent_chain_and_report_problems() {
    let xml = wrap(
        r#"<style name="Base" fontName="Arial" fontSize="10" isBold="true"/>
        <style name="Child" parent="Base" isBold="false" isItalic="true"/>
        <style name="Cond"><conditionalStyle><conditionExpression><![CDATA[$F{Flag}]]></conditionExpression><style/></conditionalStyle></style>
        <detail><band height="20">
            <textField style="Child"><textFieldExpression>$F{Name}</textFieldExpression></textField>
            <textField style="Cond"><textFieldExpression>$F{OrderedOn}</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    let hints = |i: usize| children[i].style_hints.clone().unwrap_or_default();
    // Child: parent font/size inherited, explicit bold=false overrides, italic own.
    assert_eq!(hints(0).font_family.as_deref(), Some("Arial"));
    assert_eq!(hints(0).font_size, Some(10.0));
    assert!(hints(0).bold.is_none());
    assert_eq!(
        hints(0).italic.map(|b| if b { "italic" } else { "normal" }),
        Some("italic")
    );
    let conditional = losses_of(&out, "loss.style.conditional");
    assert!(
        conditional.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("conditional styles ignored")),
        "{conditional:?}"
    );

    // D018 / CE4: the three style-reference failures are typed errors — a
    // cyclic parent chain, a dangling parent and an undeclared element style.
    let cycle = wrap(
        r#"<style name="Cycle" parent="Cycle"/>
        <detail><band height="20"><textField style="Cycle"><textFieldExpression>$F{Name}</textFieldExpression></textField></band></detail>"#,
    );
    let error = import_jrxml(cycle.as_bytes(), &opts()).expect_err("a cyclic chain fails");
    assert_eq!(error.code, "style.cycle");
    assert_eq!(error.source_ref, "Cycle");

    let orphan = wrap(
        r#"<style name="Orphan" parent="Ghost"/>
        <detail><band height="20"><textField style="Orphan"><textFieldExpression>$F{Name}</textFieldExpression></textField></band></detail>"#,
    );
    let error = import_jrxml(orphan.as_bytes(), &opts()).expect_err("a dangling parent fails");
    assert_eq!(error.code, "style.parent-unknown");
    assert_eq!(error.source_ref, "Orphan");

    let unknown = wrap(
        r#"<detail><band height="20"><textField style="Unknown"><textFieldExpression>$F{Flag}</textFieldExpression></textField></band></detail>"#,
    );
    let error = import_jrxml(unknown.as_bytes(), &opts()).expect_err("an undeclared style fails");
    assert_eq!(error.code, "style.reference-unknown");
    assert_eq!(error.source_ref, "Unknown");

    // A `<template>` supplies styles the file does not declare: the same
    // reference becomes a typed warning, never a coverage row.
    let templated = wrap(
        r#"<template class="net.sf.jasperreports.engine.design.JRDesignStyle"><style name="FromTemplate"/></template>
        <detail><band height="20"><textField style="FromTemplate"><textFieldExpression>$F{Flag}</textFieldExpression></textField></band></detail>"#,
    );
    let templated_out = import(&templated);
    assert!(
        templated_out
            .diagnostics
            .iter()
            .any(|d| d.code == "style.external" && d.source_ref == "FromTemplate"),
        "{:?}",
        templated_out.diagnostics
    );

    // A duplicate declaration dedupes to the first with a typed warning.
    let duplicate = wrap(
        r#"<style name="Base" fontName="Arial"/><style name="Base" fontName="Times"/>
        <detail><band height="20"><textField style="Base"><textFieldExpression>$F{Name}</textFieldExpression></textField></band></detail>"#,
    );
    let duplicate_out = import(&duplicate);
    assert!(
        duplicate_out
            .diagnostics
            .iter()
            .any(|d| d.code == "style.duplicate" && d.source_ref == "Base"),
        "{:?}",
        duplicate_out.diagnostics
    );
}

#[test]
fn main_dataset_declarations_merge() {
    let xml = wrap(
        r#"<mainDataset>
            <field name="Name" class="java.lang.String"/>
            <field name="Qty" class="java.lang.Integer"/>
            <parameter name="Title" class="java.lang.String"/>
            <queryString><![CDATA[SELECT Name, Qty FROM OrderLines]]></queryString>
        </mainDataset>
        <detail><band height="20">
            <textField><textFieldExpression>$F{Name}</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(
        out.ir
            .fields
            .iter()
            .any(|f| f.path == "orderlines.Qty" && f.kind == FieldType::Number)
    );
    assert!(out.ir.fields.iter().any(|f| f.path == "?Title"));
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "OrderLines"
    );
}

#[test]
fn sub_datasets_declare_sources_and_models() {
    // D019 / DM4: a report-level `<subDataset>` is a declared data contract of
    // its own — source, fields and model — while the detail repeat keeps
    // binding the main dataset. A subdataset without fields keeps its source
    // (query only) and no invented model.
    let xml = wrap(
        r#"<queryString><![CDATA[SELECT Name, Qty FROM OrderLines]]></queryString>
        <field name="Name" class="java.lang.String"/>
        <field name="Qty" class="java.lang.Integer"/>
        <subDataset name="Summary">
            <queryString><![CDATA[SELECT Region, Total FROM RegionTotals]]></queryString>
            <field name="Region" class="java.lang.String"/>
            <field name="Total" class="java.math.BigDecimal"/>
        </subDataset>
        <subDataset name="Empty"><queryString><![CDATA[SELECT 1]]></queryString></subDataset>
        <detail><band height="20">
            <textField><textFieldExpression>$F{Name}</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::first_repeat(&out.ir).unwrap().collection_path,
        "OrderLines"
    );
    let summary = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Summary")
        .expect("subdataset source");
    assert_eq!(
        summary.query.as_deref(),
        Some("SELECT Region, Total FROM RegionTotals")
    );
    let model = summary.model.as_ref().expect("subdataset model");
    assert_eq!(model.root.name, "Summary");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
    let item = model.root.item.as_ref().expect("array item");
    let children = item.children.as_ref().expect("subdataset columns");
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].name, "Region");
    assert_eq!(children[0].kind, rpt_core::v2::ModelKind::String);
    assert_eq!(children[1].name, "Total");
    assert_eq!(children[1].kind, rpt_core::v2::ModelKind::Number);
    let total = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "summary.Total")
        .expect("subdataset field");
    assert_eq!(total.kind, FieldType::Number);
    assert_eq!(total.source_id.as_deref(), Some("Summary"));
    assert_eq!(total.model_path.as_deref(), Some("Summary.Total"));
    let empty = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Empty")
        .expect("fieldless subdataset source");
    assert!(empty.model.is_none());
    assert!(losses_of(&out, "loss.kind.table-cell").is_empty());
}

#[test]
fn sweep_reports_dropped_definitions() {
    let xml = wrap(
        r#"<import value="java.util.*"/>
        <template><![CDATA[styles.jrtx]]></template>
        <scriptlet name="S" class="com.example.S"/>
        <filterExpression><![CDATA[$F{Flag}]]></filterExpression>
        <dataset name="Sub"><queryString/></dataset>
        <noData><band height="20"><staticText><text>None</text></staticText></band></noData>
        <background><band height="20"><staticText><text>BG</text></staticText></band></background>
        <detail><band height="20"><staticText><text>x</text></staticText></band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let foreign = losses_of(&out, "loss.kind.foreign");
    assert!(
        foreign.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("1 import declaration(s) dropped")),
        "{foreign:?}"
    );
    assert!(
        foreign.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("scriptlets dropped")),
        "{foreign:?}"
    );
    let templates = losses_of(&out, "loss.style.templates");
    assert!(
        templates.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("style template imports dropped")),
        "{templates:?}"
    );
    let filter = losses_of(&out, "loss.filter.expression");
    assert!(
        filter.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("filterExpression lowered but the report has no detail repeat")),
        "{filter:?}"
    );
    let datasets = losses_of(&out, "loss.kind.table-cell");
    assert!(
        datasets.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("component <dataset> declarations dropped")),
        "{datasets:?}"
    );
    let nodata = losses_of(&out, "loss.band.nodata-background");
    assert!(
        nodata.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("noData band dropped (IR has no empty-data branch)")),
        "{nodata:?}"
    );
    assert!(
        nodata.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("background band dropped (IR carries no page background)")),
        "{nodata:?}"
    );
}

#[test]
fn frames_become_sections_and_breaks_are_dropped() {
    let xml = wrap(
        r#"<detail><band height="40">
            <frame>
                <reportElement key="Box"/>
                <staticText><text>Inside</text></staticText>
            </frame>
            <break/>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    assert_eq!(children[0].kind, NodeKind::Section);
    assert_eq!(
        children[0].children.as_ref().unwrap()[0].text.as_deref(),
        Some("Inside")
    );
    let breaks = losses_of(&out, "loss.geometry.page-breaks");
    assert!(
        breaks.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("page break dropped")),
        "{breaks:?}"
    );
}

#[test]
fn element_group_flattens() {
    let xml = wrap(
        r#"<detail><band height="40">
            <elementGroup>
                <textField><textFieldExpression>$F{Name}</textFieldExpression></textField>
                <textField><textFieldExpression>$F{Qty}</textFieldExpression></textField>
            </elementGroup>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    assert_eq!(children.len(), 2);
    assert!(children.iter().all(|n| n.kind == NodeKind::Field));
}

#[test]
fn invalid_xml_and_encoding_fail_with_reason() {
    let err = import_jrxml(b"<jasperReport>", &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_jrxml(&[0x80], &opts()).unwrap_err().to_string();
    assert!(err.contains("unsupported encoding"), "err: {err}");
    let err = import_jrxml("<foo/>".as_bytes(), &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("expected 'jasperReport'"), "err: {err}");
}

#[test]
fn empty_body_fails_the_import() {
    let error = import_jrxml(wrap("").as_bytes(), &opts()).expect_err("an empty report fails");
    assert_eq!(error.code, "import.empty-body");
}

#[test]
fn jdk_class_calls_are_out_of_scope_not_dropped_formulas() {
    // WP5 acceptance (d): a JDK class call (beyond the aliases) is a ring-3
    // construct — the ledger carries OutOfScope `foreignRuntime`, never a
    // silently dropped formula.
    let xml = wrap(
        r#"<field name="Name" class="java.lang.String"/>
        <detail><band height="20">
            <staticText><text>Body</text></staticText>
            <textField><textFieldExpression>com.acme.Formatting.name($F{Name})</textFieldExpression></textField>
            <textField><textFieldExpression>new java.util.Date()</textFieldExpression></textField>
        </band></detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let foreign = losses_of(&out, "loss.kind.foreign");
    assert!(
        foreign.iter().any(|e| {
            e.status == rpt_core::LossStatus::OutOfScope
                && e.message
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("foreignRuntime:")
        }),
        "{foreign:?}"
    );
    assert_eq!(
        foreign.len(),
        2,
        "both class calls are identified: {foreign:?}"
    );
    // No script binding was produced for a ring-3 formula.
    assert!(common::data_exprs(&out.ir).is_empty());
}

// --- Groups (WP8, docs/FORMAT.md §Groups) ------------------------------------

#[test]
fn compound_group_keys_stay_open() {
    let xml = wrap(&format!(
        r#"<queryString>SELECT * FROM OrderLines</queryString>
        {}
        <group name="Compound">
            <groupExpression><![CDATA[$F{{Region}}.substring(0, 2)]]></groupExpression>
        </group>
        <detail>
            <band height="16">
                <textField>
                    <reportElement x="0" y="0" width="80" height="14"/>
                    <textFieldExpression><![CDATA[$F{{Name}}]]></textFieldExpression>
                </textField>
            </band>
        </detail>"#,
        fields_catalog()
    ));
    let out = import(&xml);
    let repeat = common::first_repeat(&out.ir).expect("the detail repeat lowers");
    assert!(repeat.groups.is_empty());
    let keys = losses_of(&out, "loss.group.key");
    assert_eq!(keys.len(), 1);
    assert!(keys[0].payload.as_deref().unwrap().contains("substring"));
}

// --- Images (WP9, docs/FORMAT.md §Images) ------------------------------------

fn find_node<'a>(node: &'a rpt_core::v2::Node, id: &str) -> Option<&'a rpt_core::v2::Node> {
    if node.id.as_str() == id {
        return Some(node);
    }
    node.children
        .iter()
        .flatten()
        .find_map(|c| find_node(c, id))
}

#[test]
fn image_expressions_lower_to_assets() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let xml = wrap(&format!(
        r#"<title>
          <band height="30">
            <image>
              <reportElement key="Pic1" x="0" y="0" width="20" height="10"/>
              <imageExpression><![CDATA[data:image/png;base64,{png}]]></imageExpression>
            </image>
            <image>
              <reportElement key="Pic2" x="100" y="0" width="20" height="10"/>
              <imageExpression><![CDATA[data:image/png;base64,{png}]]></imageExpression>
            </image>
            <image>
              <reportElement key="Pic3" x="200" y="0" width="20" height="10"/>
              <imageExpression>"logo.png"</imageExpression>
            </image>
          </band>
        </title>"#
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    // The two data-URI expressions decode into ONE data URI (dedup); the
    // classpath expression carries no bytes — placement without data.
    assert_eq!(common::image_sources(&out.ir).len(), 1);
    assert_eq!(
        common::data_uri_media_type(common::image_sources(&out.ir)[0]),
        Some("image/png")
    );
    let pic1 = find_node(&out.ir.document, "Pic1").expect("Pic1 lowers");
    assert_eq!(pic1.kind, NodeKind::Image);
    assert_eq!(
        pic1.image.as_ref().unwrap().source.as_deref().unwrap(),
        common::image_sources(&out.ir)[0]
    );
    let pic2 = find_node(&out.ir.document, "Pic2").expect("Pic2 lowers");
    assert_eq!(
        pic2.image.as_ref().unwrap().source.as_deref().unwrap(),
        pic1.image.as_ref().unwrap().source.as_deref().unwrap()
    );
    let pic3 = find_node(&out.ir.document, "Pic3").expect("Pic3 lowers");
    assert_eq!(pic3.kind, NodeKind::Image);
    assert!(pic3.image.is_none());
    assert!(losses_of(&out, "loss.kind.image").is_empty());
}

#[test]
fn bar_chart_lowers_the_closed_shape_and_outliers_stay_open() {
    // `<barChart>` with a `<categoryDataset>`: two series over one category
    // field, each value a plain `$F{…}` — the closed chart shape lowers (the
    // aggregation is Sum: the Jasper dataset accumulates per row). A dynamic
    // series key and a compound value keep their Open rows.
    let xml = wrap(&format!(
        r#"<queryString><![CDATA[SELECT Name, Qty, Price FROM OrderLines]]></queryString>
        {fields}
        <detail>
          <band height="20">
            <barChart>
              <chart isShowLegend="true"/>
              <categoryDataset>
                <dataset/>
                <categorySeries>
                  <seriesExpression><![CDATA[Qty by month]]></seriesExpression>
                  <categoryExpression><![CDATA[$F{{Name}}]]></categoryExpression>
                  <valueExpression><![CDATA[$F{{Qty}}]]></valueExpression>
                </categorySeries>
                <categorySeries>
                  <seriesExpression><![CDATA[Price by month]]></seriesExpression>
                  <categoryExpression><![CDATA[$F{{Name}}]]></categoryExpression>
                  <valueExpression><![CDATA[$F{{Price}}]]></valueExpression>
                </categorySeries>
              </categoryDataset>
            </barChart>
            <barChart>
              <chart isShowLegend="true"/>
              <categoryDataset>
                <dataset/>
                <categorySeries>
                  <seriesExpression><![CDATA[$F{{Name}}]]></seriesExpression>
                  <categoryExpression><![CDATA[$F{{Name}}]]></categoryExpression>
                  <valueExpression><![CDATA[$F{{Qty}}]]></valueExpression>
                </categorySeries>
              </categoryDataset>
            </barChart>
          </band>
        </detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);
    // The chart rides inside the detail band's framed section — search by
    // kind through the subtree (the first barChart's id speaks the element
    // kind).
    fn chart_of(node: &rpt_core::v2::Node) -> Option<&rpt_core::v2::Node> {
        if node.kind == NodeKind::Chart {
            return Some(node);
        }
        node.children.iter().flatten().find_map(chart_of)
    }
    let chart = chart_of(&ir.document).expect("the closed chart lowers");
    let def = chart.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, ChartKind::Bar);
    assert_eq!(def.category_path, "Name");
    assert_eq!(def.series.len(), 2);
    assert_eq!(def.series[0].path, "Qty");
    assert_eq!(def.series[1].path, "Price");
    assert!(def.series.iter().all(|s| s.agg == TotalKind::Sum));
    // The dynamic series key keeps its Open row (the literal names
    // are display metadata the legend skips).
    let rows = losses_of(&out, "loss.kind.chart");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("dynamic field reference")),
        "{rows:?}"
    );
}

#[test]
fn filter_expression_lowers_into_the_detail_repeat() {
    // WP11 (docs/FORMAT.md §Filters): `<filterExpression>` lowers (Java
    // dialect) into the detail repeat's row filter — the source condition is
    // the keep condition; no Open row remains.
    let xml = wrap(&format!(
        r#"<queryString><![CDATA[SELECT Name, Flag FROM OrderLines]]></queryString>
        {fields}
        <filterExpression><![CDATA[$F{{Flag}}]]></filterExpression>
        <detail>
          <band height="20">
            <textField><textFieldExpression><![CDATA[$F{{Name}}]]></textFieldExpression></textField>
          </band>
        </detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.filter.expression").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    let filter = repeat
        .filter
        .as_ref()
        .expect("filterExpression lowers onto the repeat");
    assert_eq!(filter.lang, "rhai");
    assert!(
        filter.source.contains("field(\"orderlines.Flag\")"),
        "{}",
        filter.source
    );
}

#[test]
fn a_filter_expression_that_does_not_lower_keeps_its_open_row() {
    let xml = wrap(&format!(
        r#"<queryString><![CDATA[SELECT Name, Flag FROM OrderLines]]></queryString>
        {fields}
        <filterExpression><![CDATA[$F{{Flag}} &&& ]]></filterExpression>
        <detail>
          <band height="20">
            <textField><textFieldExpression><![CDATA[$F{{Name}}]]></textFieldExpression></textField>
          </band>
        </detail>"#,
        fields = fields_catalog()
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    let rows = losses_of(&out, "loss.filter.expression");
    assert_eq!(rows.len(), 1, "{:?}", out.ir.losses);
    assert!(
        rows[0]
            .payload
            .as_deref()
            .unwrap_or("")
            .contains("$F{Flag}"),
        "{rows:?}"
    );
    assert!(
        common::first_repeat(&out.ir).unwrap().filter.is_none(),
        "the repeat renders the full collection"
    );
}

// --- Case sensitivity (JasperReports/JRXML field names are case-sensitive) --

#[test]
fn case_sensitive_references_preserve_declared_case_and_dedupe_exact_fields() {
    // JasperReports resolves `$F{...}` against an exact name-keyed field map;
    // exact references keep the declared spelling and project one entry.
    let xml = wrap(
        r#"<queryString><![CDATA[SELECT Name, Qty, Category FROM OrderLines]]></queryString>
        <field name="Name" class="java.lang.String"/>
        <field name="Qty" class="java.lang.Integer"/>
        <field name="Category" class="java.lang.String"/>
        <group name="ByCategory">
            <groupExpression><![CDATA[$F{Category}]]></groupExpression>
        </group>
        <detail><band height="20">
            <textField><reportElement key="VName"/><textFieldExpression><![CDATA[$F{Name}]]></textFieldExpression></textField>
            <textField><reportElement key="VQty"/><textFieldExpression><![CDATA[$F{Qty}]]></textFieldExpression></textField>
            <textField><reportElement key="VQty2"/><textFieldExpression><![CDATA[$F{Qty}]]></textFieldExpression></textField>
        </band></detail>
        <summary><band height="20">
            <textField><reportElement key="RootQty"/><textFieldExpression><![CDATA[$F{Qty}]]></textFieldExpression></textField>
        </band></summary>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.collection_path, "OrderLines");
    assert_eq!(repeat.alias, "orderlines");
    assert_eq!(
        common::node_data_path(&out.ir, "VName"),
        Some("orderlines.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "VQty"),
        Some("orderlines.Qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "VQty2"),
        Some("orderlines.Qty")
    );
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
        .filter(|f| f.path.eq_ignore_ascii_case("orderlines.Qty"))
        .collect();
    assert_eq!(qty_fields.len(), 1, "{:?}", out.ir.fields);
    assert_eq!(qty_fields[0].path, "orderlines.Qty");
    assert_eq!(qty_fields[0].kind, FieldType::Number);
    assert_eq!(qty_fields[0].source_id.as_deref(), Some("OrderLines"));
    assert_eq!(qty_fields[0].model_path.as_deref(), Some("OrderLines.Qty"));
}

#[test]
fn case_sensitive_field_references_are_not_canonicalized_onto_declared_columns() {
    // `Qty` and `qty` are distinct declared fields; `QTY` matches neither and
    // stays a usage-declared field under its authored spelling.
    let xml = wrap(
        r#"<queryString><![CDATA[SELECT Qty, qty FROM OrderLines]]></queryString>
        <field name="Qty" class="java.lang.Integer"/>
        <field name="qty" class="java.lang.String"/>
        <detail><band height="20">
            <textField><reportElement key="ExactUpper"/><textFieldExpression><![CDATA[$F{Qty}]]></textFieldExpression></textField>
            <textField><reportElement key="ExactLower"/><textFieldExpression><![CDATA[$F{qty}]]></textFieldExpression></textField>
            <textField><reportElement key="WrongCase"/><textFieldExpression><![CDATA[$F{QTY}]]></textFieldExpression></textField>
        </band></detail>
        <summary><band height="20">
            <textField><reportElement key="RootExact"/><textFieldExpression><![CDATA[$F{Qty}]]></textFieldExpression></textField>
            <textField><reportElement key="RootWrong"/><textFieldExpression><![CDATA[$F{QTY}]]></textFieldExpression></textField>
        </band></summary>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::node_data_path(&out.ir, "ExactUpper"),
        Some("orderlines.Qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "ExactLower"),
        Some("orderlines.qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "WrongCase"),
        Some("orderlines.QTY")
    );
    assert_eq!(common::node_data_path(&out.ir, "RootExact"), Some("Qty"));
    assert_eq!(common::node_data_path(&out.ir, "RootWrong"), Some("QTY"));

    let field = |path: &str| out.ir.fields.iter().find(|f| f.path == path);
    let upper = field("orderlines.Qty").expect("declared upper field");
    assert_eq!(upper.kind, FieldType::Number);
    assert_eq!(upper.source_id.as_deref(), Some("OrderLines"));
    assert_eq!(upper.model_path.as_deref(), Some("OrderLines.Qty"));
    let lower = field("orderlines.qty").expect("declared lower field");
    assert_eq!(lower.kind, FieldType::String);
    assert_eq!(lower.source_id.as_deref(), Some("OrderLines"));
    assert_eq!(lower.model_path.as_deref(), Some("OrderLines.qty"));
    // The wrong-case usage is its own field — never folded onto Qty/qty.
    let wrong = field("orderlines.QTY").expect("usage-declared wrong-case field");
    assert_eq!(wrong.kind, FieldType::String);
    assert_eq!(wrong.source_id.as_deref(), Some("OrderLines"));
    assert_eq!(wrong.model_path.as_deref(), Some("OrderLines.QTY"));
    assert_eq!(field("Qty").expect("root exact").kind, FieldType::Number);
    assert_eq!(
        field("QTY").expect("root wrong-case").kind,
        FieldType::String
    );
    assert_eq!(field("QTY").unwrap().source_id, None);

    // The model keeps all three case-distinct columns.
    let model = out.ir.data_sources[0]
        .model
        .as_ref()
        .expect("dataset model");
    let names: Vec<&str> = model
        .root
        .item
        .as_ref()
        .expect("row item")
        .children
        .as_ref()
        .expect("columns")
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(names, ["Qty", "qty", "QTY"]);
}

#[test]
fn ce3_variables_and_group_options_lower() {
    let xml = wrap(
        r#"<field name="Region" class="java.lang.String"/>
      <variable name="Title" class="java.lang.String">
        <variableExpression>$F{Region}</variableExpression>
      </variable>
      <variable name="Unused" class="java.lang.String">
        <variableExpression>"literal"</variableExpression>
      </variable>
      <group name="ByRegion" isStartNewPage="true" isResetPageNumber="true" minHeightToStartNewPage="20">
        <groupExpression>$F{Region}</groupExpression>
        <groupHeader><band height="10"/></groupHeader>
      </group>
      <detail>
        <band height="20">
          <textField>
            <reportElement x="0" y="0" width="100" height="20"/>
            <textFieldExpression>$F{Region}</textFieldExpression>
          </textField>
          <textField>
            <reportElement x="0" y="0" width="100" height="20"/>
            <textFieldExpression>$V{Title}</textFieldExpression>
          </textField>
        </band>
      </detail>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.variables.len(), 2, "{:?}", out.ir.variables);
    assert!(
        losses_of(&out, "loss.formula.variables").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1);
    let group = &repeat.groups[0];
    assert_eq!(group.start_new_page, Some(true));
    assert_eq!(group.reset_page_number, Some(true));
    assert!(group.min_height_to_start_new_page.is_some());
}
