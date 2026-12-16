//! The v2 core model (`schemaVersion "2"`, D015).
//!
//! This is the canonical representation of `docs/formats/ir-schema-v2.json`
//! and the first implementation slice of the v2 program:
//!
//! - [`types`] — the semantic node model (registries inlined on the node,
//!   explicit layout, grid/behavior, hybrid images, `dataSources`).
//! - [`migrate`] — deterministic, validated v0/v1 → v2 migration.
//! - [`read`] — readers accept `"0"`/`"1"` (migrated) and `"2"` (direct);
//!   writers emit `"2"` only.
//! - [`validate`] — structured errors + warnings for the v2 invariants.
//! - [`grid`] — micrometre-exact `gridRef` ↔ `frame` derivation and the
//!   `gridRef`-wins frame recompute.
//! - [`assets`] — image source grammar, naming rule, externalize/embed.
//! - [`view`] — the live semantic view (rpts-v2 §13): a projection for AI
//!   agents, never stored in the document.
//!
//! The legacy v0/v1 types remain at the crate root for the readers that still
//! speak them; consumers move to this module in their own work packages.

pub mod assets;
pub mod grid;
pub mod migrate;
pub mod read;
pub mod types;
pub mod validate;
pub mod view;

pub use assets::{
    AssetNameAllocator, EmbedReport, ImageSource, ImageSourceError, collect_referenced_paths,
    embed_images, externalize_embedded_images, media_type_for_bytes, parse_image_source,
    sanitize_asset_file_name,
};
pub use grid::{
    derive_grid_um, expected_grid_frame_um, node_content_width_um, page_content_height_um,
    page_content_width_um, recompute_grid_frames, table_cell_content_widths, um_text,
};
pub use migrate::{MigrateError, Migrated, migrate};
pub use read::{
    Loaded, ReadError, from_bytes, from_bytes_strict, from_json_str, from_json_str_strict,
    from_json_value, from_json_value_strict,
};
pub use types::*;
pub use validate::{
    Finding, Severity, ValidationReport, model_path_target, validate, validate_errors,
};
pub use view::semantic_view;

/// The binding paths the data model declares **required** (D018 / CE5, D019).
///
/// A `fields[]` entry with a `modelPath` whose model leaf is not `nullable`
/// names a value the source promises; an absent value at render time is an
/// error (`value.required`). A `nullable: true` leaf — or a field without a
/// model projection — declares no requirement and an absent value renders as
/// the explicit empty value (`value.missing` warning).
pub fn required_field_paths(ir: &ProjectIr) -> std::collections::HashSet<String> {
    let mut required = std::collections::HashSet::new();
    for field in &ir.fields {
        let (Some(model_path), Some(source_id)) = (&field.model_path, &field.source_id) else {
            continue;
        };
        let Some(source) = ir
            .data_sources
            .iter()
            .find(|source| &source.id == source_id)
        else {
            continue;
        };
        let Some(model) = &source.model else {
            continue;
        };
        let segments: Vec<&str> = model_path.split('.').collect();
        if segments.is_empty() || segments.iter().any(|segment| segment.is_empty()) {
            continue;
        }
        if segments[0] != model.root.name {
            continue;
        }
        if let Ok(target) = model_path_target(model, &segments)
            && target.kind.is_leaf()
            && target.nullable != Some(true)
        {
            required.insert(field.path.clone());
        }
    }
    required
}
