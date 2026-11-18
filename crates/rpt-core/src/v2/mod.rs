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
    collect_referenced_paths, embed_images, externalize_embedded_images, media_type_for_bytes,
    parse_image_source, sanitize_asset_file_name, AssetNameAllocator, EmbedReport, ImageSource,
    ImageSourceError,
};
pub use grid::{
    derive_grid_um, expected_grid_frame_um, node_content_width_um, page_content_height_um,
    page_content_width_um, recompute_grid_frames, table_cell_content_widths, um_text,
};
pub use migrate::{migrate, MigrateError, Migrated};
pub use read::{
    from_bytes, from_bytes_strict, from_json_str, from_json_str_strict, from_json_value,
    from_json_value_strict, Loaded, ReadError,
};
pub use types::*;
pub use validate::{validate, validate_errors, Finding, Severity, ValidationReport};
pub use view::semantic_view;
