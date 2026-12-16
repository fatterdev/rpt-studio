//! Structured model errors: `ModelError { code, path, message }`.
//!
//! `code` is a stable identifier (`docs/formats/data-model.md` §Error codes);
//! `path` is the JSON Pointer of the source construct (JSON formats) or the
//! local-name XPath of it (XSD/XML sample). A parser never guesses: a construct
//! outside the documented subset fails here with the path that carries it.

use std::fmt;

/// A parse failure with a stable code and the source path that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError {
    /// Stable code (`jsonSchema.unsupportedKeyword`, `csv.rowWidth`, …).
    pub code: &'static str,
    /// Source path: JSON Pointer, or local-name XPath for XSD/XML/CSV.
    /// Empty means the document root.
    pub path: String,
    /// Human/AI-facing explanation (no evaluation semantics).
    pub message: String,
}

impl ModelError {
    pub fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "/"
        } else {
            self.path.as_str()
        };
        write!(f, "{} at {}: {}", self.code, path, self.message)
    }
}

impl std::error::Error for ModelError {}

pub type ModelResult<T> = Result<T, ModelError>;

/// The shared depth error (`model.depth`, the code validation uses too).
pub(crate) fn depth_error(path: &str) -> ModelError {
    ModelError::new(
        "model.depth",
        path,
        format!(
            "the model nests deeper than {} levels (root = 1)",
            rpt_core::v2::MODEL_MAX_DEPTH
        ),
    )
}
