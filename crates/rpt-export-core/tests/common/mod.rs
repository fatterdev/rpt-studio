//! Shared acceptance helper for the WP19 parity gate: a v0/v1 document and its
//! in-memory v2 migration must export byte-identical files for all four
//! targets (engine calls, table/image/run HTML included).
#![allow(dead_code)]

use rpt_core::ProjectIr;
use rpt_export_core::{ExportOptions, export, export_v2};

/// Exports `ir` through the legacy registry path and through the migrated v2
/// inline path; asserts every target's files are identical.
pub fn assert_v1_v2_parity(ir: &ProjectIr) {
    let migrated = rpt_core::v2::migrate(ir).expect("the v1 fixture migrates to v2");
    for target in ["handlebars", "razor", "liquid", "vue"] {
        let v1 = export(ir, target, &ExportOptions::default())
            .unwrap_or_else(|err| panic!("{target} v1 export failed: {err}"));
        let v2 = export_v2(
            &migrated.ir,
            &migrated.assets,
            target,
            &ExportOptions::default(),
        )
        .unwrap_or_else(|err| panic!("{target} v2 export failed: {err}"));
        assert_eq!(
            v1, v2,
            "{target}: the v1 template and the migrated v2 template differ"
        );
    }
}
