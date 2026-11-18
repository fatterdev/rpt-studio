use rpt_core::ProjectIr;
use serde_json::Value;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/blank/report.rpts"
);

#[test]
fn blank_fixture_round_trips_through_rust_types() {
    let raw = std::fs::read_to_string(FIXTURE).unwrap();
    let original: Value = serde_json::from_str(&raw).unwrap();

    let ir: ProjectIr = serde_json::from_value(original.clone()).unwrap();
    ir.validate().unwrap();

    let reserialized = serde_json::to_value(&ir).unwrap();
    assert_eq!(
        original, reserialized,
        "IR types must mirror docs/ir-schema.json"
    );

    let back: ProjectIr = serde_json::from_value(reserialized).unwrap();
    assert_eq!(back, ir);
}

#[test]
fn fixture_document_shape_matches_ir_v0() {
    let raw = std::fs::read_to_string(FIXTURE).unwrap();
    let ir: ProjectIr = serde_json::from_str(&raw).unwrap();
    assert_eq!(ir.meta.name, "Blank report");
    assert_eq!(
        ir.page_setup.size,
        rpt_core::PageSize::Preset(rpt_core::PresetSize::A4)
    );
    assert_eq!(ir.fields.len(), 4);
    assert_eq!(ir.bindings.len(), 4);
    assert_eq!(ir.repeats.len(), 1);
    assert_eq!(ir.document.id.as_str(), "root");
}
