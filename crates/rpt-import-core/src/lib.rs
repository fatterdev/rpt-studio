//! rpt-studio importer core: map a source report model onto the v2 Project IR.
//!
//! D014 / WP2 ("zero silenzio"): every catalogued construct the import cannot
//! lower to the IR lands in the loss ledger ([`LossLedger`]) as an `Open` entry
//! with its source payload, or as an `OutOfScope` entry with one of the four
//! closed reasons (docs/LOSS-MAP.md). All seven importers are migrated; the
//! old three-string `Lossiness` bridge is gone.
//!
//! D018 / CE4 (docs/IMPORTS.md §Decode diagnostics): decode fallbacks are no
//! longer coverage states. A malformed source fails the import with a typed
//! [`ImportError`] (`code` + `sourceRef` + `message`) and produces nothing; an
//! optional source value that the format documents as defaulted, or a
//! deterministic resolution (style dedupe), is a typed [`ImportDiagnostic`]
//! warning carried on [`ImportedProject::diagnostics`]. Neither channel is
//! part of the `Open`/`OutOfScope` coverage ledger.
//!
//! WP18: the seven builders emit `rpt_core::v2::ProjectIr` directly
//! (`schemaVersion "2"`, registries inlined on the node, `dataSources[]`
//! declared, images self-contained as `data:` URIs). The v0/v1 model remains
//! only as the reader/migration destination of legacy files
//! (`rpt_core::v2::migrate`), never as a producer step.

use rpt_core::{LossEntry, LossStatus, OccurrenceNamer};
use serde::Serialize;

mod birt;
pub mod crystal;
mod expr;
mod frx;
mod jrxml;
mod mrt;
mod pattern;
mod rdl;
mod repx;
mod source;
mod totals;
mod util;
mod v2build;

pub use birt::{BirtImportOptions, import_birt, probe_birt};
pub use crystal::{CrystalImportOptions, import_crystal};
pub use frx::{FrxImportOptions, import_frx, probe_frx};
pub use jrxml::{JrxmlImportOptions, import_jrxml, probe_jrxml};
pub use mrt::{MrtImportOptions, import_mrt, probe_mrt};
pub use rdl::{RdlImportOptions, import_rdl, probe_rdl};
pub use repx::{RepxImportOptions, import_repx, probe_repx};

/// The four closed `OutOfScope` reasons (docs/LOSS-MAP.md §1); nothing else
/// may close a row.
pub mod out_of_scope {
    pub const HOST_DATA: &str = "hostData";
    pub const FONT_LICENSE: &str = "fontLicense";
    pub const FOREIGN_RUNTIME: &str = "foreignRuntime";
    pub const NATIVE_LIBRARY: &str = "nativeLibrary";
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub source: String,
}

/// A structured import failure (D018 / CE4): the source is malformed or names a
/// construct the importer cannot lower. `code` is the stable diagnostic id
/// documented in docs/IMPORTS.md §Decode diagnostics; the host writes nothing
/// when an import fails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportError {
    /// Stable diagnostic id, e.g. `import.no-body`, `style.parent-unknown`.
    pub code: String,
    /// The source anchor the failure points at, e.g. `Report`, `Page.PageWidth`.
    pub source_ref: String,
    pub message: String,
}

impl ImportError {
    pub fn new(code: &str, source_ref: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            source_ref: source_ref.into(),
            message: message.into(),
        }
    }

    /// The code of a `String` failure raised by the XML/encoding helpers: those
    /// describe an unreadable source (`import.invalid-source`).
    pub const INVALID_SOURCE: &'static str = "import.invalid-source";
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}): {}", self.code, self.source_ref, self.message)
    }
}

impl std::error::Error for ImportError {}

impl From<String> for ImportError {
    fn from(message: String) -> Self {
        Self::new(Self::INVALID_SOURCE, "source", message)
    }
}

impl From<&str> for ImportError {
    fn from(message: &str) -> Self {
        Self::new(Self::INVALID_SOURCE, "source", message)
    }
}

/// Severity of an [`ImportDiagnostic`]. A `Warning` never fails the import; an
/// `Error` diagnostic is the in-band form the callers may surface, while a
/// failure that must abort the import is an [`ImportError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Warning,
    Error,
}

/// A typed import diagnostic (D018 / CE4). It is **not** a coverage state: it
/// never enters `ir.losses` and never changes the coverage denominator. It
/// records a deterministic decode decision (an optional source value that the
/// format documents as defaulted, a style declaration deduped) with a stable
/// `code`, the source anchor and a human message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportDiagnostic {
    /// Stable diagnostic id, e.g. `decode.page-default`, `style.duplicate`.
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub source_ref: String,
    pub message: String,
}

impl ImportDiagnostic {
    pub fn warning(code: &str, source_ref: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity: DiagnosticSeverity::Warning,
            source_ref: source_ref.into(),
            message: message.into(),
        }
    }
}

/// The loss ledger under construction during one import. `catalogId` is a
/// docs/LOSS-MAP.md row id (repeatable), `sourceRef` the stable source anchor —
/// same-family collisions get a `#2` suffix via [`rpt_core::OccurrenceNamer`],
/// so every `occurrenceId` stays unique within the file.
///
/// The ledger also carries the import's typed diagnostics ([`ImportDiagnostic`]):
/// they are collected here during the walk and moved onto
/// [`ImportedProject::diagnostics`] by `v2build::finish`, never into `ir.losses`.
#[derive(Debug, Default)]
pub struct LossLedger {
    entries: Vec<LossEntry>,
    diagnostics: Vec<ImportDiagnostic>,
    namer: OccurrenceNamer,
}

impl LossLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// An `Open` occurrence: the construct is not lowered yet and stays in the
    /// denominator until the WP named by the catalog closes it.
    pub fn open(
        &mut self,
        catalog_id: &str,
        source_ref: impl Into<String>,
        message: impl Into<String>,
    ) -> &mut LossEntry {
        self.push(catalog_id, LossStatus::Open, source_ref, message)
    }

    /// An `OutOfScope` occurrence: closed by one of the four reasons
    /// ([`out_of_scope`]); `message` carries `<reason>: <detail>`.
    pub fn out_of_scope(
        &mut self,
        catalog_id: &str,
        source_ref: impl Into<String>,
        reason: &str,
        message: impl Into<String>,
    ) -> &mut LossEntry {
        debug_assert!(
            [
                out_of_scope::HOST_DATA,
                out_of_scope::FONT_LICENSE,
                out_of_scope::FOREIGN_RUNTIME,
                out_of_scope::NATIVE_LIBRARY,
            ]
            .contains(&reason),
            "unknown OutOfScope reason {reason:?}"
        );
        let detail = message.into();
        self.push(
            catalog_id,
            LossStatus::OutOfScope,
            source_ref,
            format!("{reason}: {detail}"),
        )
    }

    /// A decode-diagnostic warning (D018 / CE4): a deterministic decode
    /// decision that is not a coverage state. The diagnostic rides
    /// [`ImportedProject::diagnostics`], never `ir.losses`.
    pub fn diagnostic(
        &mut self,
        code: &str,
        source_ref: impl Into<String>,
        message: impl Into<String>,
    ) -> &mut ImportDiagnostic {
        self.diagnostics
            .push(ImportDiagnostic::warning(code, source_ref, message));
        self.diagnostics.last_mut().expect("just pushed")
    }

    fn push(
        &mut self,
        catalog_id: &str,
        status: LossStatus,
        source_ref: impl Into<String>,
        message: impl Into<String>,
    ) -> &mut LossEntry {
        let mut entry = LossEntry::new(&mut self.namer, catalog_id, status, source_ref);
        entry.message = Some(message.into());
        self.entries.push(entry);
        self.entries.last_mut().expect("just pushed")
    }

    /// Re-emit a nested import's entry under a provenance prefix (e.g.
    /// `subreport 'X': …`). The nested entry keeps its `catalogId`, `status`,
    /// `message` and `payload`; the prefixed `sourceRef` gets a fresh
    /// `occurrenceId` from this ledger's namer.
    pub fn adopt(&mut self, nested: &LossEntry, source_ref_prefix: &str) {
        let mut entry = LossEntry::new(
            &mut self.namer,
            &nested.catalog_id,
            nested.status,
            format!("{source_ref_prefix}{}", nested.source_ref),
        );
        entry.message = nested.message.clone();
        entry.payload = nested.payload.clone();
        self.entries.push(entry);
    }

    /// Adopt a nested import's typed diagnostics under the same provenance
    /// prefix (D018 / CE4): the code and severity survive, the `sourceRef`
    /// names the nested report so the origin is never lost.
    pub fn adopt_diagnostics(&mut self, nested: &[ImportDiagnostic], source_ref_prefix: &str) {
        for diagnostic in nested {
            self.diagnostics.push(ImportDiagnostic {
                code: diagnostic.code.clone(),
                severity: diagnostic.severity,
                source_ref: format!("{source_ref_prefix}{}", diagnostic.source_ref),
                message: diagnostic.message.clone(),
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[LossEntry] {
        &self.entries
    }

    pub fn diagnostics(&self) -> &[ImportDiagnostic] {
        &self.diagnostics
    }

    pub fn take(&mut self) -> Vec<LossEntry> {
        std::mem::take(&mut self.entries)
    }

    pub fn take_diagnostics(&mut self) -> Vec<ImportDiagnostic> {
        std::mem::take(&mut self.diagnostics)
    }
}

/// One import: the produced v2 document, the import report and the typed
/// diagnostics. The loss ledger rides `ir.losses` (D014); decode diagnostics
/// ride `diagnostics` (D018 / CE4) and are never coverage rows. No v0/v1
/// registry is ever produced.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedProject {
    pub ir: rpt_core::v2::ProjectIr,
    pub report: ImportReport,
    /// Typed decode diagnostics (warnings) — deterministic decisions, not
    /// coverage states. Omitted when empty so existing consumers are
    /// unaffected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<ImportDiagnostic>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_suffixes_same_family_source_refs_and_keeps_ids_unique() {
        let mut ledger = LossLedger::new();
        let a = ledger.open("loss.group.key", "Group 1", "dropped").clone();
        let b = ledger.open("loss.group.key", "Group 1", "dropped").clone();
        assert_eq!(a.source_ref, "Group 1");
        assert_eq!(b.source_ref, "Group 1#2");
        assert_ne!(a.occurrence_id, b.occurrence_id);
        // Different families never collide.
        let c = ledger
            .open("loss.other.family", "Group 1", "dropped")
            .clone();
        assert_eq!(c.source_ref, "Group 1");
        assert_ne!(a.occurrence_id, c.occurrence_id);
    }

    #[test]
    fn ledger_entry_statuses_and_out_of_scope_reasons() {
        let mut ledger = LossLedger::new();
        let open = ledger.open("loss.total.summary", "s-1", "approx").clone();
        assert_eq!(open.status, LossStatus::Open);
        let oos = ledger
            .out_of_scope(
                "loss.data.connections",
                "sql-1",
                out_of_scope::HOST_DATA,
                "kept by host",
            )
            .clone();
        assert_eq!(oos.status, LossStatus::OutOfScope);
        assert_eq!(oos.message.as_deref(), Some("hostData: kept by host"));
    }

    /// D018 / CE4: a decode decision is a typed diagnostic, never a coverage
    /// entry — the ledger stays empty.
    #[test]
    fn ledger_diagnostics_never_enter_the_coverage_ledger() {
        let mut ledger = LossLedger::new();
        ledger.diagnostic(
            "decode.page-default",
            "Page",
            "no <Page> element found; default A4 page used",
        );
        assert!(ledger.entries().is_empty(), "{:?}", ledger.entries());
        assert_eq!(ledger.diagnostics().len(), 1);
        assert_eq!(
            ledger.diagnostics()[0].severity,
            DiagnosticSeverity::Warning
        );
        assert_eq!(ledger.diagnostics()[0].code, "decode.page-default");
    }

    #[test]
    fn import_error_renders_code_and_source() {
        let error = ImportError::new("import.no-body", "Report", "no <Body> found");
        assert_eq!(
            error.to_string(),
            "import.no-body (Report): no <Body> found"
        );
        let generic: ImportError = "XML parse error: boom".to_string().into();
        assert_eq!(generic.code, ImportError::INVALID_SOURCE);
        assert_eq!(generic.message, "XML parse error: boom");
    }

    #[test]
    fn ledger_adopt_prefixes_source_ref_and_keeps_catalog() {
        let mut nested = LossLedger::new();
        let nested_entry = nested.open("loss.group.key", "g-1", "dropped").clone();
        nested.diagnostic("decode.page-default", "Page", "no page; A4 used");
        let mut parent = LossLedger::new();
        parent.adopt(&nested_entry, "subreport 'X': ");
        let adopted = &parent.entries()[0];
        assert_eq!(adopted.catalog_id, "loss.group.key");
        assert_eq!(adopted.source_ref, "subreport 'X': g-1");
        assert_eq!(adopted.message, nested_entry.message);
        assert_ne!(adopted.occurrence_id, nested_entry.occurrence_id);
        // Adopting the same nested entry twice suffixes the prefixed ref.
        parent.adopt(&nested_entry, "subreport 'X': ");
        assert_eq!(parent.entries()[1].source_ref, "subreport 'X': g-1#2");
        // Nested diagnostics keep their code/severity under the prefix.
        parent.adopt_diagnostics(nested.diagnostics(), "subreport 'X': ");
        let diagnostic = &parent.diagnostics()[0];
        assert_eq!(diagnostic.code, "decode.page-default");
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Warning);
        assert_eq!(diagnostic.source_ref, "subreport 'X': Page");
    }

    #[test]
    fn ledger_entries_round_trip_through_ir_validation() {
        let mut ledger = LossLedger::new();
        ledger
            .open("loss.geometry.positions", "obj-1", "flat")
            .with_payload("{x:1}");
        ledger.out_of_scope(
            "loss.data.connections",
            "conn-1",
            out_of_scope::HOST_DATA,
            "connection",
        );
        let mut ir = rpt_core_test_support::blank_ir();
        ir.losses = ledger.take();
        ir.validate().expect("producer-built ledger validates");
    }

    // Test-only helper mirroring rpt-core's unit fixture shape.
    mod rpt_core_test_support {
        use rpt_core::{
            CustomSize, Field, FieldType, Layout, Margins, Meta, Mm, Node, NodeKind, PageSetup,
            PageSize, ProjectIr,
        };

        pub fn blank_ir() -> ProjectIr {
            ProjectIr {
                schema_version: rpt_core::IR_SCHEMA_VERSION.to_string(),
                meta: Meta {
                    importer: None,
                    name: "t".to_string(),
                    description: None,
                },
                page_setup: PageSetup {
                    size: PageSize::Custom(CustomSize {
                        width: Mm::from_i64(210).unwrap(),
                        height: Mm::from_i64(297).unwrap(),
                    }),
                    margins: Margins {
                        top: Mm::from_i64(0).unwrap(),
                        right: Mm::from_i64(0).unwrap(),
                        bottom: Mm::from_i64(0).unwrap(),
                        left: Mm::from_i64(0).unwrap(),
                    },
                    columns: None,
                    running_header: None,
                    running_footer: None,
                    show_page_numbers: None,
                },
                layout: Layout::Flow,
                fields: vec![Field {
                    path: "a.b".to_string(),
                    kind: FieldType::String,
                    label: None,
                    format: None,
                    prompt: None,
                    default: None,
                    multi: None,
                }],
                document: Node {
                    id: rpt_core::NodeId::new("root").unwrap(),
                    kind: NodeKind::Section,
                    text: None,
                    runs: None,
                    asset_id: None,
                    table: None,
                    children: None,
                    style_hints: None,
                    frame: None,
                    role: None,
                    checkbox: None,
                    barcode: None,
                    crosstab: None,
                    chart: None,
                },
                bindings: Vec::new(),
                repeats: Vec::new(),
                conditions: Vec::new(),
                visibilities: Vec::new(),
                losses: Vec::new(),
                decisions: Vec::new(),
                totals: Vec::new(),
                assets: Vec::new(),
            }
        }
    }
}
