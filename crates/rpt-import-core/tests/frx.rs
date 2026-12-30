mod common;

use rpt_core::v2::{BarcodeSymbology, FieldType};
use rpt_core::{NodeKind, PageSize, PresetSize};
use rpt_import_core::{FrxImportOptions, ImportedProject, import_frx, probe_frx};

fn opts() -> FrxImportOptions {
    FrxImportOptions {
        source_name: "test.frx".to_string(),
    }
}

fn import(xml: &str) -> ImportedProject {
    import_frx(xml.as_bytes(), &opts()).expect("valid FRX fixture")
}

// Ledger assertions (WP2): the import report's string lists are retired for
// frx; every loss assertion goes through ir.losses by catalogId.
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
    format!(r#"<Report ScriptLanguage="CSharp">{inner}</Report>"#)
}

#[test]
fn column_alias_names_the_model_column() {
    // D019 / DM4: FastReport's column alias is the row property the report
    // binds, so it names the model segment and keeps the declared type.
    let xml = wrap(
        r#"<Dictionary>
          <TableDataSource Name="Orders" ReferenceName="Data.Orders" DataType="System.Int32">
            <Column Name="CUSTOMER" Alias="Customer" DataType="System.String"/>
            <Column Name="TOTAL" Alias="Amount" DataType="System.Decimal"/>
          </TableDataSource>
        </Dictionary>
        <ReportPage Name="Page1">
          <DataBand Name="D" DataSource="Orders">
            <TextObject Name="T" Text="[Orders.Customer]"/>
          </DataBand>
        </ReportPage>"#,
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
fn probe_accepts_frx_and_rejects_other_xml() {
    assert!(probe_frx(wrap("<Dictionary/>").as_bytes()).is_ok());
    assert!(probe_frx(wrap("<ReportPage/>").as_bytes()).is_ok());
    // RDL files share the 'Report' root name but have no FRX shape.
    assert!(probe_frx("<Report><Body/></Report>".as_bytes()).is_err());
    assert!(!probe_frx("<html><body/></html>".as_bytes()).is_ok());
    let reason = probe_frx("<html><body/></html>".as_bytes()).unwrap_err();
    assert!(reason.contains("expected 'Report'"), "reason: {reason}");
    assert!(probe_frx(b"not xml at all").is_err());
    assert!(probe_frx(&[0x80]).is_err());
}

#[test]
fn probe_decodes_bom() {
    let bom = format!("\u{feff}{}", wrap("<Dictionary/>"));
    assert!(probe_frx(bom.as_bytes()).is_ok());
}

#[test]
fn imports_end_to_end() {
    let xml = wrap(
        r#"<Styles>
        <Style Name="EvenRows" Font="Segoe UI, 9pt" TextFill.Color="DimGray" Fill.Color="WhiteSmoke"/>
      </Styles>
      <Dictionary>
        <TableDataSource Name="Customers" ReferenceName="NorthWind.Customers" DataType="System.Int32" Enabled="true">
          <Column Name="CompanyName" DataType="System.String"/>
          <Column Name="ContactName" DataType="System.String"/>
          <Column Name="Units" DataType="System.Int32"/>
          <Column Name="Joined" DataType="System.DateTime"/>
          <Column Name="Active" DataType="System.Boolean"/>
          <Column Name="Blob" DataType="System.Byte[]"/>
        </TableDataSource>
        <Parameter Name="Title" DataType="System.String"/>
        <Total Name="TotalUnits" TotalType="Sum" Expression="[Customers.Units]" Evaluator="Data1"/>
        <Total Name="TotalCount" TotalType="Count" Evaluator="Data1"/>
      </Dictionary>
      <ReportPage Name="Page1" PaperWidth="215.9" PaperHeight="279.4" LeftMargin="25.4" TopMargin="12.7" RightMargin="25.4" BottomMargin="12.7">
        <ReportTitleBand Name="ReportTitle1" Height="56.7">
          <TextObject Name="Text25" Text="CUSTOMERS ADDRESS BOOK" Font="Segoe UI, 24pt, style=Bold"/>
          <TextObject Name="TextTitle" Text="[Title]" HorzAlign="Right"/>
          <TextObject Name="TextCount" Text="[TotalCount]"/>
          <PictureObject Name="Logo"/>
        </ReportTitleBand>
        <PageHeaderBand Name="PageHeader1" Height="18.9">
          <TextObject Name="TextHdr" Text="Monthly report"/>
        </PageHeaderBand>
        <GroupHeaderBand Name="GroupHeader1" Height="75.6" Condition="[Customers.CompanyName]">
          <TextObject Name="TextHeader" Text="Group content" TextFill.Color="Gainsboro"/>
        </GroupHeaderBand>
        <DataBand Name="Data1" Height="18.9" DataSource="Customers">
          <TextObject Name="Text2" Text="[Customers.CompanyName]" EvenStyle="EvenRows"/>
          <TextObject Name="Text4" Text="[Customers.ContactName]" HorzAlign="Right"/>
          <TextObject Name="Text5" Text="[Customers.Units]" Font="Segoe UI, 9pt, style=Bold, Underline"/>
          <TextObject Name="Text7" Text="[Customers.Units] * [Customers.Units]"/>
          <TextObject Name="Text8" Text="Total: [TotalUnits]"/>
        </DataBand>
        <GroupFooterBand Name="GroupFooter1" Height="18.9"/>
        <PageFooterBand Name="PageFooter1" Height="28.35">
          <TextObject Name="Text9" Text="[PageN]" HorzAlign="Right"/>
          <TextObject Name="Text12" Text="Generated by rpt-studio"/>
        </PageFooterBand>
      </ReportPage>
      <ReportPage Name="Page2"/>"#,
    );

    let out = import(&xml);
    let ir = &out.ir;
    common::validate(ir);

    // Page setup: 215.9x279.4mm snaps to Letter; margins verbatim (mm).
    assert_eq!(ir.page_setup.size, PageSize::Preset(PresetSize::Letter));
    assert_eq!(ir.page_setup.margins.top.as_f64(), 12.7);
    assert_eq!(ir.page_setup.margins.left.as_f64(), 25.4);

    // Fields: typed columns + parameter; unknown DataType → string.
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
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "customers.Blob" && f.kind == FieldType::String)
    );
    assert!(
        ir.fields
            .iter()
            .any(|f| f.path == "?Title" && f.kind == FieldType::String)
    );
    // D019 / DM4: the data dictionary projects into the source model — an
    // array root named after the source whose item carries the declared
    // columns with their .NET types.
    let source = ir
        .data_sources
        .iter()
        .find(|source| source.id == "Customers")
        .expect("dictionary source");
    let model = source.model.as_ref().expect("dictionary model");
    assert_eq!(model.root.name, "Customers");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
    let columns = model
        .root
        .item
        .as_ref()
        .expect("row item")
        .children
        .as_ref()
        .expect("columns");
    let kind_of = |name: &str| {
        columns
            .iter()
            .find(|node| node.name == name)
            .map(|node| node.kind)
            .expect(name)
    };
    assert_eq!(kind_of("Units"), rpt_core::v2::ModelKind::Number);
    assert_eq!(kind_of("Joined"), rpt_core::v2::ModelKind::Date);
    assert_eq!(kind_of("Active"), rpt_core::v2::ModelKind::Boolean);
    assert_eq!(kind_of("Blob"), rpt_core::v2::ModelKind::String);

    // Repeat binds the DataSource; alias sanitized; fields alias-prefixed.
    let repeat = common::first_repeat(ir).unwrap();
    assert_eq!(repeat.collection_path, "Customers");
    assert_eq!(repeat.alias, "customers");
    assert!(common::data_paths(ir).contains(&"customers.CompanyName"));
    assert!(common::data_paths(ir).contains(&"customers.ContactName"));
    assert!(common::data_paths(ir).contains(&"customers.Units"));
    // TotalCount (TotalType="Count", no expression) has no catalogued kind (the
    // IR count counts rows; FastReport's Count semantics are undocumented) —
    // it keeps an Open row with the payload.
    let count_totals = losses_of(&out, "loss.total.summary");
    assert!(
        messages(&count_totals)
            .iter()
            .any(|m| m.contains("total 'TotalCount' (TotalType Count)")),
        "{count_totals:?}"
    );
    // TotalUnits lowers into totals[] (D014 / WP4). WP5: the squared token and
    // the mixed literal text lower to script bindings — no compound rows, no
    // lost literals.
    assert_eq!(ir.totals.len(), 1);
    assert_eq!(ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(ir.totals[0].field_path, "Customers.Units");
    let compound = losses_of(&out, "loss.formula.compound");
    assert!(compound.is_empty(), "{compound:?}");
    let scripts: Vec<_> = common::data_exprs(ir);
    assert_eq!(scripts.len(), 2, "{:?}", common::data_exprs(ir));
    assert!(
        scripts.iter().any(|e| e.source.contains("c_str(field(")),
        "{:?}",
        scripts.iter().map(|e| &e.source).collect::<Vec<_>>()
    );
    // A TextObject is a display template: `*` between tokens is literal text,
    // so the script concatenates the rendered parts (no arithmetic rewrite).
    assert!(
        scripts.iter().any(|e| e.source.contains("*")),
        "{:?}",
        scripts.iter().map(|e| &e.source).collect::<Vec<_>>()
    ); // The alias-prefixed row fields are registered too.
    assert!(ir.fields.iter().any(|f| f.path == "customers.CompanyName"));

    // Page bands → role sections; [PageN] → the WP6 `{page}` template token
    // (the bool sink is dead).
    assert_eq!(ir.page_setup.show_page_numbers, None);
    assert!(ir.page_setup.running_header.is_none());
    assert!(ir.page_setup.running_footer.is_none());

    // Body order: page header role, title section, group header section,
    // repeat, page footer role.
    let children = ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    assert_eq!(children[1].kind, NodeKind::Section); // ReportTitleBand
    let title = children[1].children.as_ref().unwrap();
    assert_eq!(title.len(), 3);
    assert_eq!(title[0].kind, NodeKind::Text);
    assert_eq!(
        title[0]
            .style_hints
            .as_ref()
            .unwrap()
            .font_family
            .as_deref(),
        Some("Segoe UI")
    );
    assert_eq!(title[0].style_hints.as_ref().unwrap().bold, Some(true));
    assert_eq!(title[1].kind, NodeKind::Field); // [Title] parameter
    // WP9 (docs/FORMAT.md §Images): the Logo PictureObject lowers to an image
    // node; the pinned source carries no bytes, so it is a placement without
    // data (empty box, no row).
    assert_eq!(title[2].kind, NodeKind::Image);
    assert!(title[2].image.is_none());
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    // WP8: the group header band lowers into the repeat's groups (the
    // [Customers.CompanyName] condition is a row-relative key); it is not a
    // body section anymore.
    assert_eq!(children[2].kind, NodeKind::Repeat);

    // Style hints: EvenStyle resolved (font/size/colors) + item align overrides.
    let repeat_children = children[2].children.as_ref().unwrap();
    let hints = repeat_children[0].style_hints.as_ref().unwrap();
    assert_eq!(hints.font_family.as_deref(), Some("Segoe UI"));
    assert_eq!(hints.font_size, Some(9.0));
    assert_eq!(hints.color.as_deref(), Some("DimGray"));
    assert_eq!(hints.background.as_deref(), Some("WhiteSmoke"));
    let hints4 = repeat_children[1].style_hints.as_ref().unwrap();
    assert_eq!(
        hints4.h_align.map(|a| match a {
            rpt_core::HAlign::Left => "left",
            rpt_core::HAlign::Center => "center",
            rpt_core::HAlign::Right => "right",
            rpt_core::HAlign::Justify => "justify",
        }),
        Some("right")
    );
    let hints5 = repeat_children[2].style_hints.as_ref().unwrap();
    assert_eq!(hints5.bold, Some(true));
    assert_eq!(
        hints5
            .underline
            .map(|b| if b { "underline" } else { "none" }),
        Some("underline")
    );

    // Loss ledger: the Logo picture lowers to an image node (WP9) -
    // the kind rows are gone.
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    // WP8 (docs/FORMAT.md §Groups): the group key and band lower into the
    // repeat — no ledger rows remain (the old "IR v0 has no groups" rows are
    // gone).
    let repeat = common::repeats(&out.ir)[0];
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(repeat.groups[0].key_path, "Customers.CompanyName");
    assert!(repeat.groups[0].header.is_some());
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
    let extras = losses_of(&out, "loss.geometry.extra-pages");
    assert!(
        messages(&extras)
            .iter()
            .any(|m| m.contains("1 extra report page(s) dropped")),
        "{extras:?}"
    );
    // WP4: every Total definition is either in totals[] (TotalUnits) or carries
    // its per-usage row (TotalCount) — the definitions note retires.
    let definitions = losses_of(&out, "loss.total.definitions");
    assert!(definitions.is_empty(), "{definitions:?}");
    // Geometry closes into frames (WP3): the flattening note no longer exists.
    assert!(losses_of(&out, "loss.geometry.positions").is_empty());
    // Blob is declared (unknown type → string note), so no usage note.
    assert!(
        !messages(&losses_of(&out, "loss.param.inference"))
            .iter()
            .any(|m| m.contains("field 'Blob' is not declared"))
    );
}

#[test]
fn page_setup_defaults_and_columns() {
    // The ReportPage element is required; the attributes are optional and
    // the documented letter default is a typed warning (D018 / CE4).
    let missing = import(&wrap(
        r#"<ReportPage Name="Page1"><ReportTitleBand Name="Title" Height="10"><TextObject Name="T" Text="Hello"/></ReportTitleBand></ReportPage>"#,
    ));
    assert_eq!(missing.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "decode.page-default"
                && d.message.contains("PaperWidth attribute missing")),
        "{:?}",
        missing.diagnostics
    );

    let columns = import(&wrap(
        r#"<ReportPage Name="Page1" Columns="2" PaperWidth="100" PaperHeight="200"><ReportTitleBand Name="Title" Height="10"><TextObject Name="T" Text="Hello"/></ReportTitleBand></ReportPage>"#,
    ));
    match &columns.ir.page_setup.size {
        PageSize::Custom(c) => {
            assert_eq!(c.width.as_f64(), 100.0);
            assert_eq!(c.height.as_f64(), 200.0);
        }
        other => panic!("expected custom size, got {other:?}"),
    }
    // Columns > 1 closes into pageSetup.columns.
    assert_eq!(columns.ir.page_setup.columns, Some(2));

    // A present but unparseable value is malformed: the import fails loudly.
    let bad = import_frx(
        wrap(r#"<ReportPage PaperWidth="wide" PaperHeight="297"/>"#).as_bytes(),
        &opts(),
    )
    .expect_err("an unparseable width fails the import");
    assert_eq!(bad.code, "decode.value-unparseable");
    assert_eq!(bad.source_ref, "PaperWidth");
}

#[test]
fn mixed_page_band_maps_to_role_section() {
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Customers" Enabled="true">
          <Column Name="CompanyName" DataType="System.String"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1">
        <PageHeaderBand Name="PageHeader1">
          <TextObject Name="TextHdr" Text="Header"/>
          <SubreportObject Name="Sub1" ReportFile="orders.frx"/>
        </PageHeaderBand>
        <DataBand Name="Data1" DataSource="Customers">
          <TextObject Name="Text2" Text="[Customers.CompanyName]"/>
        </DataBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    // The page band keeps the pageHeader role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    let section = children[0].children.as_ref().unwrap();
    assert_eq!(section[0].kind, NodeKind::Text);
    assert_eq!(section[1].text.as_deref(), Some("[subreport: orders.frx]"));
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
    assert!(out.ir.page_setup.running_header.is_none());
}

#[test]
fn decorative_drawings_drop_from_role_bands() {
    let xml = wrap(
        r#"<ReportPage Name="Page1">
        <PageFooterBand Name="PageFooter1">
          <ShapeObject Name="Shape1"/>
          <TextObject Name="TextFooter" Text="Footer"/>
        </PageFooterBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageFooter));
    assert_eq!(children[0].children.as_ref().unwrap().len(), 1); // shape dropped
    let shapes = losses_of(&out, "loss.geometry.shapes");
    assert!(
        messages(&shapes)
            .iter()
            .any(|m| m.contains("object 'Shape1' (shape) dropped")),
        "{shapes:?}"
    );
}

#[test]
fn page_number_tokens_in_body_are_dropped() {
    let xml = wrap(
        r#"<ReportPage Name="Page1">
        <DataBand Name="Data1">
          <TextObject Name="TextPage" Text="[PageN]"/>
        </DataBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(out.ir.page_setup.show_page_numbers, None);
    // WP6: the body token became a {page} template text node — no row.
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
}

#[test]
fn undeclared_usage_and_unknown_tokens() {
    let xml = wrap(
        r#"<ReportPage Name="Page1">
        <DataBand Name="Data1" DataSource="Orders">
          <TextObject Name="Text1" Text="[Orders.Ghost]"/>
          <TextObject Name="Text2" Text="[Now()]"/>
        </DataBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    // CE2: the usage declares the source and its column — no inference row.
    let ghost = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "orders.Ghost")
        .expect("usage field");
    assert_eq!(ghost.source_id.as_deref(), Some("Orders"));
    assert!(losses_of(&out, "loss.param.inference").is_empty());
    let fieldless = losses_of(&out, "loss.formula.fieldless");
    assert!(
        fieldless.is_empty(),
        "WP5 lowers fieldless tokens (the sink dies): {fieldless:?}"
    );
    // `[Now()]` lowers to a script binding on the engine.
    let scripts: Vec<&rpt_core::Expr> = common::data_exprs(&out.ir);
    assert!(
        scripts
            .iter()
            .any(|e| e.lang == "rhai" && e.source == "c_str((now()))"),
        "{scripts:?}"
    );
}

#[test]
fn invalid_xml_fails_with_reason() {
    let err = import_frx(b"<Report><Dictionary>", &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("XML parse error"), "err: {err}");
    let err = import_frx("<foo/>".as_bytes(), &opts())
        .unwrap_err()
        .to_string();
    assert!(err.contains("expected 'Report'"), "err: {err}");
    let err = import_frx("<Report/>".as_bytes(), &opts())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("neither a Dictionary nor a ReportPage"),
        "err: {err}"
    );
}

#[test]
fn empty_body_fails_the_import() {
    // A Dictionary without a ReportPage is not a printable report.
    let error = import_frx(wrap("<Dictionary/>").as_bytes(), &opts())
        .expect_err("no ReportPage is not a report");
    assert_eq!(error.code, "import.no-body");
}

// --- Images (WP9, docs/FORMAT.md §Images) ------------------------------------

#[test]
fn picture_objects_lower_to_assets() {
    // A real 1×1 PNG (magic-sniffed by the importer).
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let xml = wrap(&format!(
        r#"<ReportPage Name="Page1" PaperWidth="210" PaperHeight="297">
        <ReportTitleBand Name="Title" Height="20">
          <PictureObject Name="Logo" Image="{png}"/>
          <PictureObject Name="Logo2" Image="{png}"/>
          <PictureObject Name="Empty"/>
        </ReportTitleBand>
      </ReportPage>"#
    ));
    let out = import(&xml);
    common::validate(&out.ir);
    // The two payloads decode into ONE data URI (dedup); the picture without
    // an Image attribute is a placement without data (no row).
    assert_eq!(common::image_sources(&out.ir).len(), 1);
    assert_eq!(
        common::data_uri_media_type(common::image_sources(&out.ir)[0]),
        Some("image/png")
    );
    let title = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    assert_eq!(title.len(), 3);
    assert!(title.iter().all(|n| n.kind == NodeKind::Image));
    assert_eq!(
        title[0].image.as_ref().unwrap().source.as_deref().unwrap(),
        common::image_sources(&out.ir)[0]
    );
    assert_eq!(
        title[1].image.as_ref().unwrap().source.as_deref().unwrap(),
        title[0].image.as_ref().unwrap().source.as_deref().unwrap()
    );
    assert!(title[2].image.is_none());
    assert!(losses_of(&out, "loss.kind.image").is_empty());
}

#[test]
fn checkbox_objects_lower_to_boolean_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Checkbox): a plain data token keeps the
    // fieldPath binding, a `Checked` literal lowers to a constant script, and
    // a static text value keeps the Open row (placement stays unchecked).
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Customers" Enabled="true">
          <Column Name="Paid" DataType="System.Boolean"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1">
        <DataBand Name="Data1" DataSource="Customers">
          <TextObject Name="Text1" Text="x"/>
          <CheckBoxObject Name="CB1" Text="[Customers.Paid]"/>
          <CheckBoxObject Name="CB2" Checked="true"/>
          <CheckBoxObject Name="CB3" Text="Paid"/>
        </DataBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let band = children[0].children.as_ref().unwrap();
    assert_eq!(band.len(), 4, "{band:#?}");
    assert_eq!(band[1].kind, NodeKind::Checkbox);
    assert_eq!(
        common::node_data_path(&out.ir, band[1].id.as_str()),
        Some("customers.Paid")
    );
    assert_eq!(band[2].kind, NodeKind::Checkbox);
    assert_eq!(
        common::node_data_expr(&out.ir, band[2].id.as_str())
            .expect("CB2 binds the constant script")
            .source,
        "true"
    );
    assert_eq!(band[3].kind, NodeKind::Checkbox);
    assert!(
        common::node_by_id(&out.ir, band[3].id.as_str())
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
fn barcode_objects_lower_to_symbol_leaves() {
    // D014 / WP10 (docs/FORMAT.md §Barcode): a plain data token keeps the
    // fieldPath binding, a literal value lowers to the constant script, an
    // out-of-set symbology keeps the Open row, and a component without
    // a value source is an unbound placement (no row).
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Items" Enabled="true">
          <Column Name="Code" DataType="System.String"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1">
        <DataBand Name="Data1" DataSource="Items">
          <BarcodeObject Name="BAR1" Barcode="Code128" Text="[Items.Code]"/>
          <BarcodeObject Name="BAR2" Barcode="EAN13" Text="4006381333931"/>
          <BarcodeObject Name="BAR3" Barcode="PostNet" Text="12345"/>
          <BarcodeObject Name="BAR4" Barcode="Code39"/>
        </DataBand>
      </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let children = out.ir.document.children.as_ref().unwrap();
    let band = children[0].children.as_ref().unwrap();
    let bars: Vec<_> = band
        .iter()
        .filter(|n| n.kind == NodeKind::Barcode)
        .collect();
    assert_eq!(bars.len(), 4, "{band:#?}");
    // BAR1 binds its value with the declared symbology.
    let def1 = bars[0]
        .barcode
        .as_ref()
        .expect("the closed def rides the node");
    assert!(matches!(def1.symbology, BarcodeSymbology::Code128));
    assert_eq!(
        common::node_data_path(&out.ir, bars[0].id.as_str()),
        Some("items.Code")
    );
    // BAR2: the literal becomes the constant script.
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
    // BAR3: a postal symbology is outside the closed set — Open row.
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
    // BAR4: no value source → unbound placement, no row (image-without-bytes).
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
fn data_band_filter_lowers_into_the_repeat() {
    // WP11 (docs/FORMAT.md §Filters): the data band's `Filter` expression
    // lowers (.NET dialect, `[token]` refs) into the band's repeat record
    // selection.
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Customers" ReferenceName="NorthWind.Customers" DataType="System.Int32" Enabled="true">
          <Column Name="CompanyName" DataType="System.String"/>
          <Column Name="Units" DataType="System.Int32"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1" PaperWidth="215.9" PaperHeight="279.4" LeftMargin="25.4" TopMargin="12.7" RightMargin="25.4" BottomMargin="12.7">
        <DataBand Name="Data1" Height="18.9" DataSource="Customers">
          <Filter Enabled="true" Expression="[Customers.Units] > 10"/>
          <TextObject Name="Text2" Text="[Customers.CompanyName]"/>
        </DataBand>
      </ReportPage>"#,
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
    // The data sources stay with the host (D010): the consolidated
    // OutOfScope row is emitted (the old silent drop is closed).
    let connections = out
        .ir
        .losses
        .iter()
        .filter(|e| e.catalog_id == "loss.data.connections")
        .count();
    assert_eq!(connections, 1, "{:?}", out.ir.losses);
}

#[test]
fn a_data_band_filter_without_expression_keeps_its_open_row() {
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Customers" ReferenceName="NorthWind.Customers" DataType="System.Int32" Enabled="true">
          <Column Name="CompanyName" DataType="System.String"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1" PaperWidth="215.9" PaperHeight="279.4" LeftMargin="25.4" TopMargin="12.7" RightMargin="25.4" BottomMargin="12.7">
        <DataBand Name="Data1" Height="18.9" DataSource="Customers">
          <Filter Enabled="true"/>
          <TextObject Name="Text2" Text="[Customers.CompanyName]"/>
        </DataBand>
      </ReportPage>"#,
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
    // WP23 (D014): a group shell lowers its content with the loop alias of
    // the data band it pairs with, so row-shaped data (`Customers` = rows)
    // resolves the header/footer fields instead of falling through to the
    // root as unbound.
    let xml = wrap(
        r#"<Dictionary>
        <TableDataSource Name="Customers" ReferenceName="NorthWind.Customers" DataType="System.Int32" Enabled="true">
          <Column Name="CompanyName" DataType="System.String"/>
          <Column Name="Joined" DataType="System.DateTime"/>
        </TableDataSource>
      </Dictionary>
      <ReportPage Name="Page1" PaperWidth="210" PaperHeight="297">
        <GroupHeaderBand Name="GroupHeader1" Height="10" Condition="[Customers.CompanyName]">
          <TextObject Name="TextHeader" Text="[Customers.Joined]"/>
        </GroupHeaderBand>
        <DataBand Name="Data1" Height="10" DataSource="Customers">
          <TextObject Name="TextRow" Text="[Customers.CompanyName]"/>
        </DataBand>
        <GroupFooterBand Name="GroupFooter1" Height="10">
          <TextObject Name="TextFooter" Text="[Customers.Joined]"/>
        </GroupFooterBand>
      </ReportPage>"#,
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
fn mixed_case_source_and_field_refs_canonicalize_to_declared_case() {
    // FastReport resolves data source aliases, columns, parameters and totals
    // case-insensitively (`Dictionary.FindByAlias` / `ColumnCollection.FindByAlias`
    // compare ignoring case; `Report.cachedDataItems` uses an ignore-case table).
    // The importer canonicalizes every reference to the declared case at import
    // so the case-sensitive IR engine resolves it exactly.
    let xml = wrap(
        r#"<Dictionary>
          <TableDataSource Name="Customers" Enabled="true">
            <Column Name="CompanyName" DataType="System.String"/>
            <Column Name="Units" DataType="System.Int32"/>
            <Column Name="Paid" DataType="System.Boolean"/>
          </TableDataSource>
          <Parameter Name="Title" DataType="System.String"/>
          <Total Name="TotalUnits" TotalType="Sum" Expression="[customers.units]" Evaluator="Data1"/>
        </Dictionary>
        <ReportPage Name="Page1">
          <ReportTitleBand Name="TitleBand" Height="10">
            <TextObject Name="RootRef" Text="[customers.companyname]"/>
          </ReportTitleBand>
          <GroupHeaderBand Name="GroupHeader1" Height="10" Condition="[CUSTOMERS.companyname]">
            <TextObject Name="GroupText" Text="[customers.companyname]"/>
          </GroupHeaderBand>
          <DataBand Name="Data1" Height="10" DataSource="customers">
            <TextObject Name="TextName" Text="[CUSTOMERS.companyname]"/>
            <TextObject Name="TextUnits" Text="[Customers.UNITS]"/>
            <TextObject Name="TextParam" Text="[title]"/>
            <TextObject Name="TextTotal" Text="[totalunits]"/>
            <CheckBoxObject Name="CB" Text="[customers.paid]"/>
            <TextObject Name="TextGhost" Text="[customers.ghost]"/>
          </DataBand>
          <GroupFooterBand Name="GroupFooter1" Height="10"/>
        </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("data band repeat");
    assert_eq!(repeat.collection_path, "Customers");
    assert_eq!(repeat.alias, "customers");
    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(repeat.groups[0].key_path, "Customers.CompanyName");
    // Root-scope reference uses the declared model root; repeat-scoped
    // references use the loop alias, both with declared column case.
    assert_eq!(
        common::node_data_path(&out.ir, "RootRef"),
        Some("Customers.CompanyName")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "TextName"),
        Some("customers.CompanyName")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "TextUnits"),
        Some("customers.Units")
    );
    assert_eq!(common::node_data_path(&out.ir, "TextParam"), Some("?Title"));
    assert_eq!(
        common::node_data_path(&out.ir, "CB"),
        Some("customers.Paid")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "TextGhost"),
        Some("customers.ghost")
    );
    let group = repeat.groups[0].header.as_ref().expect("group header");
    assert_eq!(
        common::node_data_paths(group),
        vec!["customers.CompanyName"]
    );
    // Totals canonicalize the lowercase definition expression and the lowercase
    // usage token hits the declared TotalUnits.
    assert_eq!(out.ir.totals.len(), 1, "{:?}", out.ir.totals);
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(out.ir.totals[0].field_path, "Customers.Units");
    let display = common::total_displays(&out.ir, &out.ir.totals[0].id);
    assert_eq!(display.len(), 1, "{:?}", out.ir.totals);
    assert!(losses_of(&out, "loss.total.definitions").is_empty());
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    // One catalog entry per declared column with declared case, sourceId and
    // modelPath; the root reference shares the projected alias entry.
    for (path, source_id, model_path, kind) in [
        (
            "customers.CompanyName",
            "Customers",
            "Customers.CompanyName",
            FieldType::String,
        ),
        (
            "customers.Units",
            "Customers",
            "Customers.Units",
            FieldType::Number,
        ),
        (
            "customers.Paid",
            "Customers",
            "Customers.Paid",
            FieldType::Boolean,
        ),
        (
            "customers.ghost",
            "Customers",
            "Customers.ghost",
            FieldType::String,
        ),
    ] {
        let entries: Vec<_> = out
            .ir
            .fields
            .iter()
            .filter(|field| field.path.eq_ignore_ascii_case(path))
            .collect();
        assert_eq!(entries.len(), 1, "{path}: {:?}", out.ir.fields);
        let field = entries[0];
        assert_eq!(field.path, path);
        assert_eq!(field.kind, kind, "{path}");
        assert_eq!(field.source_id.as_deref(), Some(source_id), "{path}");
        assert_eq!(field.model_path.as_deref(), Some(model_path), "{path}");
    }
    let param = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "?Title")
        .expect("parameter field");
    assert_eq!(param.kind, FieldType::String);
    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Customers")
        .expect("declared source");
    assert_eq!(source.model.as_ref().expect("model").root.name, "Customers");
}

#[test]
fn case_only_ambiguous_columns_are_never_guessed() {
    let xml = wrap(
        r#"<Dictionary>
          <TableDataSource Name="Items" Enabled="true">
            <Column Name="Qty" DataType="System.Int32"/>
            <Column Name="QTY" DataType="System.String"/>
          </TableDataSource>
        </Dictionary>
        <ReportPage Name="Page1">
          <DataBand Name="Data1" Height="10" DataSource="items">
            <TextObject Name="ExactQty" Text="[Items.Qty]"/>
            <TextObject Name="ExactUpper" Text="[ITEMS.QTY]"/>
            <TextObject Name="Ambiguous" Text="[items.qty]"/>
          </DataBand>
        </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("data band repeat");
    assert_eq!(repeat.collection_path, "Items");
    assert_eq!(repeat.alias, "items");
    // Exact spellings win (case-sensitive first); the case-only ambiguous
    // reference keeps its raw spelling and stays unbound to a source column.
    assert_eq!(
        common::node_data_path(&out.ir, "ExactQty"),
        Some("items.Qty")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "ExactUpper"),
        Some("items.QTY")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "Ambiguous"),
        Some("items.qty")
    );
    let declared_qty = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "items.Qty")
        .expect("Qty declared field");
    assert_eq!(declared_qty.kind, FieldType::Number);
    assert_eq!(declared_qty.source_id.as_deref(), Some("Items"));
    assert_eq!(declared_qty.model_path.as_deref(), Some("Items.Qty"));
    let declared_upper = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "items.QTY")
        .expect("QTY declared field");
    assert_eq!(declared_upper.kind, FieldType::String);
    assert_eq!(declared_upper.source_id.as_deref(), Some("Items"));
    assert_eq!(declared_upper.model_path.as_deref(), Some("Items.QTY"));
    let ambiguous = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "items.qty")
        .expect("ambiguous usage entry");
    assert_eq!(ambiguous.kind, FieldType::String);
    assert_eq!(ambiguous.source_id, None);
    assert_eq!(ambiguous.model_path, None);
    // The unresolved ambiguous reference emits a typed decode diagnostic.
    let diagnostics: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "decode.field-ambiguous")
        .collect();
    assert_eq!(diagnostics.len(), 1, "{:?}", out.diagnostics);
    assert_eq!(diagnostics[0].source_ref, "items.qty");
    assert!(
        diagnostics[0].message.contains("only by case"),
        "{:?}",
        diagnostics[0]
    );
    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Items")
        .expect("declared source");
    let columns: Vec<&str> = source
        .model
        .as_ref()
        .expect("model")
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
    assert_eq!(columns, vec!["Qty", "QTY"]);
}

#[test]
fn case_only_ambiguous_data_sources_are_never_guessed() {
    let xml = wrap(
        r#"<Dictionary>
          <TableDataSource Name="Data" Enabled="true">
            <Column Name="Name" DataType="System.String"/>
          </TableDataSource>
          <TableDataSource Name="data" Enabled="true">
            <Column Name="Name" DataType="System.String"/>
          </TableDataSource>
        </Dictionary>
        <ReportPage Name="Page1">
          <DataBand Name="Data1" Height="10" DataSource="DATA">
            <TextObject Name="T" Text="[DATA.Name]"/>
          </DataBand>
        </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    let repeat = common::first_repeat(&out.ir).expect("data band repeat");
    // DATA matches neither source exactly and is case-only ambiguous between
    // Data/data: it never binds either; the usage-declared source wins.
    assert_eq!(repeat.collection_path, "DATA");
    assert_ne!(repeat.collection_path, "Data");
    assert_ne!(repeat.collection_path, "data");
    assert_eq!(out.ir.data_sources.len(), 3);
    assert!(out.ir.data_sources.iter().any(|source| source.id == "DATA"));
}

#[test]
fn root_field_and_total_formats_attach_through_catalog_keys() {
    // Root-scope node bindings use the declared model root (`Customers.Amount`)
    // while the catalog field key is the loop-alias form (`customers.Amount`);
    // a total fieldPath is `Customers.Units` and may have no prior binding.
    // attach_format resolves both to the catalog field so the display format
    // is not silently dropped.
    let xml = wrap(
        r##"<Dictionary>
          <TableDataSource Name="Customers" Enabled="true">
            <Column Name="Amount" DataType="System.Decimal"/>
            <Column Name="Units" DataType="System.Int32"/>
          </TableDataSource>
        </Dictionary>
        <ReportPage Name="Page1">
          <ReportTitleBand Name="TitleBand" Height="10">
            <TextObject Name="RootFmt" Text="[customers.amount]" Format="#,##0.00"/>
            <TextObject Name="TotalFmt" Text="[Sum([customers.units])]" Format="0.00"/>
          </ReportTitleBand>
        </ReportPage>"##,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::node_data_path(&out.ir, "RootFmt"),
        Some("Customers.Amount")
    );
    let amount = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "customers.Amount")
        .expect("Amount catalog field");
    let amount_format = amount.format.as_ref().expect("root field format attached");
    assert_eq!(amount_format.kind, rpt_core::v2::FormatKind::Number);
    assert_eq!(amount_format.pattern, "#,##0.00");
    let units = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "customers.Units")
        .expect("Units catalog field");
    let units_format = units.format.as_ref().expect("total format attached");
    assert_eq!(units_format.kind, rpt_core::v2::FormatKind::Number);
    assert_eq!(units_format.pattern, "0.00");
    assert_eq!(out.ir.totals.len(), 1, "{:?}", out.ir.totals);
    assert_eq!(out.ir.totals[0].field_path, "Customers.Units");
    let display = common::total_displays(&out.ir, &out.ir.totals[0].id);
    assert_eq!(display.len(), 1, "{:?}", out.ir.totals);
    assert!(losses_of(&out, "loss.format.patterns").is_empty());
}

#[test]
fn on_demand_source_upgrades_earlier_unresolved_field() {
    // A root reference before the source is declared creates an unresolved
    // catalog entry (`ghost.Name`, no sourceId/modelPath). When a later data
    // band declares the `ghost` source on demand, the canonical projected
    // entry replaces it in place instead of leaving the unresolved entry.
    let xml = wrap(
        r#"<ReportPage Name="Page1">
          <ReportTitleBand Name="TitleBand" Height="10">
            <TextObject Name="RootRef" Text="[ghost.Name]"/>
          </ReportTitleBand>
          <DataBand Name="Data1" Height="10" DataSource="ghost">
            <TextObject Name="DetailRef" Text="[ghost.Name]"/>
          </DataBand>
        </ReportPage>"#,
    );
    let out = import(&xml);
    common::validate(&out.ir);
    assert_eq!(
        common::node_data_path(&out.ir, "RootRef"),
        Some("ghost.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "DetailRef"),
        Some("ghost.Name")
    );
    let entries: Vec<_> = out
        .ir
        .fields
        .iter()
        .filter(|field| field.path == "ghost.Name")
        .collect();
    assert_eq!(entries.len(), 1, "{:?}", out.ir.fields);
    assert_eq!(entries[0].source_id.as_deref(), Some("ghost"));
    assert_eq!(entries[0].model_path.as_deref(), Some("ghost.Name"));
    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "ghost")
        .expect("on-demand source");
    assert_eq!(source.model.as_ref().expect("model").root.name, "ghost");
}
