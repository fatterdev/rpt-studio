//! Shared node constructors and the closed segment-name check.
//!
//! Every parser builds [`rpt_core::v2::ModelNode`] values through these
//! helpers, so the structural invariants of `rpts-v2` §9.1 (names, kinds,
//! containers) hold by construction; `validate` re-checks them in the tests.

use rpt_core::v2::{ModelKind, ModelNode, is_model_name};

use crate::error::{ModelError, ModelResult};

/// Enforces the closed segment grammar (or the reserved `#text` segment).
pub(crate) fn ensure_name(name: &str, code: &'static str, path: &str) -> ModelResult<()> {
    if is_model_name(name) {
        Ok(())
    } else {
        Err(ModelError::new(
            code,
            path,
            format!(
                "{name:?} is not a model segment name \
                 (^[A-Za-z_@][A-Za-z0-9_@-]*$ or #text)"
            ),
        ))
    }
}

/// A leaf node (`string`/`number`/`date`/`boolean`/`mixed`).
pub(crate) fn leaf(
    name: &str,
    kind: ModelKind,
    label: Option<String>,
    description: Option<String>,
    nullable: bool,
    source_path: Option<String>,
) -> ModelNode {
    debug_assert!(kind.is_leaf());
    ModelNode {
        name: name.to_string(),
        kind,
        label,
        description,
        nullable: if nullable { Some(true) } else { None },
        source_path,
        children: None,
        item: None,
    }
}

/// An object node; `children` must be non-empty (callers check and report).
pub(crate) fn object(
    name: &str,
    children: Vec<ModelNode>,
    label: Option<String>,
    description: Option<String>,
    source_path: Option<String>,
) -> ModelNode {
    debug_assert!(!children.is_empty());
    ModelNode {
        name: name.to_string(),
        kind: ModelKind::Object,
        label,
        description,
        nullable: None,
        source_path,
        children: Some(children),
        item: None,
    }
}

/// An array node; `item` is the element shape.
pub(crate) fn array(
    name: &str,
    item: ModelNode,
    label: Option<String>,
    description: Option<String>,
    source_path: Option<String>,
) -> ModelNode {
    ModelNode {
        name: name.to_string(),
        kind: ModelKind::Array,
        label,
        description,
        nullable: None,
        source_path,
        children: None,
        item: Some(Box::new(item)),
    }
}

/// Trims a label/description and drops empty strings.
pub(crate) fn text(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// A provenance path; the document root carries none.
pub(crate) fn source_path(path: &str) -> Option<String> {
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

/// Escapes one JSON Pointer token (RFC 6901).
pub(crate) fn escape_pointer(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}
