//! rpt-studio exporter core: report document → template files.
//!
//! Rust port of the TS baseline (`exporters/`, commit 11429ce). The exporters
//! consume a schema-neutral [`ExportDocument`]: v0/v1 documents keep the
//! registry path (`ExportDocument::from_v1`), v2 documents use the inline model
//! (`ExportDocument::from_v2`). Both paths build the same engine dictionaries
//! and emit the same templates (D015 / WP19).
//!
//! **D018 / CE5 — coverage or error.** An unsupported construct is a
//! structured [`Diagnostic`] error: the export fails and emits no files. The
//! exporters never write an `<!-- … -->` / `@* … *@` comment in place of a
//! construct. Missing optional values are not an export concern — the
//! generated template evaluates them at render time (the runtime renders the
//! explicit empty value with a `value.missing` warning).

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
pub mod strict;
pub mod tables;
pub mod vue;

use std::collections::BTreeMap;

use rpt_core::Diagnostic;
use rpt_core::ProjectIr;
use rpt_core::diagnostic::codes;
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

/// The structured export result (D018 / CE5): `ok == false` means the document
/// carries an unsupported construct — `errors` says why and `files` is empty,
/// so a host never writes a partial export.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub ok: bool,
    pub files: Vec<ExportedFile>,
    pub warnings: Vec<Diagnostic>,
    pub errors: Vec<Diagnostic>,
}

impl ExportResult {
    /// The produced files (`&[]` when `ok` is false — a failed export never
    /// carries partial output).
    pub fn files(&self) -> &[ExportedFile] {
        &self.files
    }
}

impl std::ops::Deref for ExportResult {
    type Target = [ExportedFile];
    fn deref(&self) -> &Self::Target {
        &self.files
    }
}

impl IntoIterator for ExportResult {
    type Item = ExportedFile;
    type IntoIter = std::vec::IntoIter<ExportedFile>;
    fn into_iter(self) -> Self::IntoIter {
        self.files.into_iter()
    }
}

impl<'a> IntoIterator for &'a ExportResult {
    type Item = &'a ExportedFile;
    type IntoIter = std::slice::Iter<'a, ExportedFile>;
    fn into_iter(self) -> Self::IntoIter {
        self.files.iter()
    }
}

/// A request-level export failure (unknown exporter id). Construct failures
/// ride [`ExportResult::errors`] instead.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportError {
    pub code: String,
    pub message: String,
}

impl ExportError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ExportError {}

impl ExportError {
    /// The diagnostic form of the request failure.
    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic::error(&self.code, self.message.clone())
    }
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
) -> Result<ExportResult, ExportError> {
    export_document(&ExportDocument::from_v1(ir), exporter_id, options)
}

/// Exports a v2 document with its external asset bytes (keyed by
/// `image.source`; empty when every image is embedded).
pub fn export_v2(
    ir: &core2::ProjectIr,
    assets: &BTreeMap<String, Vec<u8>>,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<ExportResult, ExportError> {
    export_document(&ExportDocument::from_v2(ir, assets), exporter_id, options)
}

/// Exports a reportset loaded by the v2 reader (`"2"` direct, `"0"`/`"1"`
/// migrated in memory).
pub fn export_loaded(
    loaded: &core2::Loaded,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<ExportResult, ExportError> {
    export_v2(&loaded.ir, &loaded.assets, exporter_id, options)
}

fn export_document(
    document: &ExportDocument,
    exporter_id: &str,
    options: &ExportOptions,
) -> Result<ExportResult, ExportError> {
    if !list().iter().any(|(id, _)| *id == exporter_id) {
        return Err(ExportError::new(
            codes::EXPORT_UNKNOWN,
            format!("unknown exporter id {exporter_id:?}"),
        ));
    }
    // Strict pre-validation (D018 / CE5): every unsupported construct is an
    // error and no file is produced.
    let mut diagnostics = strict::validate_export(document);
    let has_errors = diagnostics.iter().any(Diagnostic::is_error);
    let mut files = Vec::new();
    if !has_errors {
        files = match exporter_id {
            HANDLEBARS_ID => handlebars::export(document, &mut diagnostics),
            LIQUID_ID => liquid::export(document, &mut diagnostics),
            RAZOR_ID => razor::export(document, options, &mut diagnostics),
            VUE_ID => vue::export(document, &mut diagnostics),
            _ => unreachable!("checked above"),
        };
    }
    let (warnings, errors): (Vec<Diagnostic>, Vec<Diagnostic>) =
        diagnostics.into_iter().partition(Diagnostic::is_warning);
    let ok = errors.is_empty();
    Ok(ExportResult {
        ok,
        files: if ok { files } else { Vec::new() },
        warnings,
        errors,
    })
}

pub fn list() -> Vec<(&'static str, &'static str)> {
    vec![
        (HANDLEBARS_ID, HANDLEBARS_NAME),
        (LIQUID_ID, LIQUID_NAME),
        (RAZOR_ID, RAZOR_NAME),
        (VUE_ID, VUE_NAME),
    ]
}
