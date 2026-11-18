//! rpt-studio importer core: map a source report model onto the v2 Project IR.
//!
//! D014 / WP2 ("zero silenzio"): every catalogued construct the import cannot
//! lower to the IR lands in the loss ledger ([`LossLedger`]) as an `Open` entry
//! with its source payload, or as an `OutOfScope` entry with one of the four
//! closed reasons (docs/LOSS-MAP.md). All seven importers are migrated; the
//! old three-string `Lossiness` bridge is gone.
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

/// The loss ledger under construction during one import. `catalogId` is a
/// docs/LOSS-MAP.md row id (repeatable), `sourceRef` the stable source anchor —
/// same-family collisions get a `#2` suffix via [`rpt_core::OccurrenceNamer`],
/// so every `occurrenceId` stays unique within the file.
#[derive(Debug, Default)]
pub struct LossLedger {
    entries: Vec<LossEntry>,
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

    /// A decode-diagnostic occurrence: honest fallback/diagnostic, message
    /// only, no payload blob. Per LOSS-MAP §2 it stays in the denominator
    /// whenever a corpus fixture triggers it.
    pub fn decode(
        &mut self,
        catalog_id: &str,
        source_ref: impl Into<String>,
        message: impl Into<String>,
    ) -> &mut LossEntry {
        self.push(catalog_id, LossStatus::Open, source_ref, message)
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

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[LossEntry] {
        &self.entries
    }

    pub fn take(&mut self) -> Vec<LossEntry> {
        std::mem::take(&mut self.entries)
    }
}

/// One import: the produced v2 document and the import report. The loss
/// ledger rides `ir.losses` (D014); no v0/v1 registry is ever produced.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedProject {
    pub ir: rpt_core::v2::ProjectIr,
    pub report: ImportReport,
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
        let dec = ledger
            .decode("loss.decode.fallback", "d-1", "fallback used")
            .clone();
        assert_eq!(dec.status, LossStatus::Open);
        assert!(dec.payload.is_none());
    }

    #[test]
    fn ledger_adopt_prefixes_source_ref_and_keeps_catalog() {
        let mut nested = LossLedger::new();
        let nested_entry = nested.open("loss.group.key", "g-1", "dropped").clone();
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
