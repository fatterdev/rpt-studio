//! rpt-studio exporter core: report document → template files.
//!
//! Rust port of the TS baseline (`exporters/`, commit 11429ce). The exporters
//! consume a schema-neutral [`ExportDocument`]: v0/v1 documents keep the
//! registry path (`ExportDocument::from_v1`), v2 documents use the inline model
//! (`ExportDocument::from_v2`). Both paths build the same engine dictionaries
//! and emit the same templates (D015 / WP19).

pub mod checkbox;
pub mod css;
pub mod document;
pub mod handlebars;
pub mod liquid;
pub mod model;
pub mod positioned;
pub mod razor;
pub mod resolve;
pub mod resolve_v2;
pub mod sample_data;
pub mod tables;
pub mod vue;

use std::collections::BTreeMap;

use rpt_core::ProjectIr;
use rpt_core::v2 as core2;

pub use document::ExportDocument;

pub const HANDLEBARS_ID: &str = "handlebars";
pub const HANDLEBARS_NAME: &str = "Handlebars (HTML)";
pub const LIQUID_ID: &str = "liquid";
pub const LIQUID_NAME: &str = "Liquid (HTML)";
pub const RAZOR_ID: &str = "razor";
pub const RAZOR_NAME: &str = "Razor (ASP.NET / RazorLight)";
pub const VUE_ID: &str = "vue";
pub const VUE_NAME: &str = "Vue (SFC)";

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub razor_namespace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExportedFile {
    pub path: String,
    pub content: String,
}

/// Exports a legacy v0/v1 document through the registry path.
///
/// New callers read the file with [`rpt_core::v2::from_json_*`] and use
/// [`export_loaded`] instead; this entry point stays for the pre-v2 callers
/// and for the v1↔v2 parity tests.
pub fn export(
    ir: &ProjectIr,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<Vec<ExportedFile>, String> {
    export_document(&ExportDocument::from_v1(ir), exporter_id, options)
}

/// Exports a v2 document with its external asset bytes (keyed by
/// `image.source`; empty when every image is embedded).
pub fn export_v2(
    ir: &core2::ProjectIr,
    assets: &BTreeMap<String, Vec<u8>>,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<Vec<ExportedFile>, String> {
    export_document(&ExportDocument::from_v2(ir, assets), exporter_id, options)
}

/// Exports a reportset loaded by the v2 reader (`"2"` direct, `"0"`/`"1"`
/// migrated in memory).
pub fn export_loaded(
    loaded: &core2::Loaded,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<Vec<ExportedFile>, String> {
    export_v2(&loaded.ir, &loaded.assets, exporter_id, options)
}

fn export_document(
    document: &ExportDocument,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<Vec<ExportedFile>, String> {
    match exporter_id {
        HANDLEBARS_ID => Ok(handlebars::export(document)),
        LIQUID_ID => Ok(liquid::export(document)),
        RAZOR_ID => Ok(razor::export(document, options)),
        VUE_ID => Ok(vue::export(document)),
        _ => Err(format!("unknown exporter id {exporter_id:?}")),
    }
}

pub fn list() -> Vec<(&'static str, &'static str)> {
    vec![
        (HANDLEBARS_ID, HANDLEBARS_NAME),
        (LIQUID_ID, LIQUID_NAME),
        (RAZOR_ID, RAZOR_NAME),
        (VUE_ID, VUE_NAME),
    ]
}
