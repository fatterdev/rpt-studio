//! Reading and writing `.rpts` documents at the v2 layer.
//!
//! Readers accept `"2"` directly and `"0"`/`"1"` through the in-memory
//! migration; any other version is refused loudly (rpts-v2 §3). Writers emit
//! `"2"` only, with `$schema`, `layout`, `dataSources`, `totals`, `losses` and
//! `decisions` always present.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::IntoDeserializer;
use serde_json::Value;

use crate::v2::ProjectIr;
use crate::v2::migrate::{MigrateError, migrate};
use crate::v2::validate::{Finding, Severity, ValidationReport, validate, validate_errors};

/// A loaded reportset: the v2 document plus external asset bytes (populated by
/// the v0/v1 migration; a v2 file keeps embedded images in the document).
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub ir: ProjectIr,
    /// External asset bytes keyed by `image.source` (empty for a v2 document
    /// whose images are all embedded).
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Non-fatal validation findings (unknown additive enum values).
    pub warnings: Vec<Finding>,
    /// `true` when the input was a legacy `"0"`/`"1"` document.
    pub migrated: bool,
}

/// A loud read failure. Nothing is guessed around.
#[derive(Debug)]
pub enum ReadError {
    Json(serde_json::Error),
    MissingSchemaVersion,
    UnsupportedSchemaVersion(String),
    Migration(MigrateError),
    Invalid(Vec<Finding>),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(f, "invalid JSON: {error}"),
            Self::MissingSchemaVersion => {
                write!(f, "the document has no string schemaVersion")
            }
            Self::UnsupportedSchemaVersion(found) => write!(
                f,
                "unsupported schemaVersion {found:?}; this reader accepts \"0\", \"1\" \
                 and \"2\" (legacy documents migrate in memory)"
            ),
            Self::Migration(error) => write!(f, "legacy migration failed: {error}"),
            Self::Invalid(errors) => {
                write!(
                    f,
                    "the document fails v2 validation ({} error(s))",
                    errors.len()
                )?;
                if let Some(first) = errors.first() {
                    write!(f, "; first: {}", first.message)?;
                    if let Some(path) = &first.path {
                        write!(f, " at {path}")?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ReadError {}

impl From<serde_json::Error> for ReadError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// Reads a document from JSON text: `"2"` direct, `"0"`/`"1"` migrated.
///
/// Unknown properties on a v2 document are reported as `property.unknown`
/// warnings (forward-compatible additive reads). Use
/// [`from_json_str_strict`] to reject them (schema conformance).
pub fn from_json_str(text: &str) -> Result<Loaded, ReadError> {
    let value: Value = serde_json::from_str(text)?;
    from_json_value(value)
}

/// Strict variant of [`from_json_str`]: unknown v2 properties are errors.
pub fn from_json_str_strict(text: &str) -> Result<Loaded, ReadError> {
    let value: Value = serde_json::from_str(text)?;
    from_json_value_strict(value)
}

/// Reads a document from UTF-8 JSON bytes.
pub fn from_bytes(bytes: &[u8]) -> Result<Loaded, ReadError> {
    let value: Value = serde_json::from_slice(bytes)?;
    from_json_value(value)
}

/// Strict variant of [`from_bytes`].
pub fn from_bytes_strict(bytes: &[u8]) -> Result<Loaded, ReadError> {
    let value: Value = serde_json::from_slice(bytes)?;
    from_json_value_strict(value)
}

/// Reads a document from an already-parsed JSON value.
pub fn from_json_value(value: Value) -> Result<Loaded, ReadError> {
    read_value(value, false)
}

/// Strict variant of [`from_json_value`]: unknown v2 properties are errors.
pub fn from_json_value_strict(value: Value) -> Result<Loaded, ReadError> {
    read_value(value, true)
}

fn read_value(value: Value, strict: bool) -> Result<Loaded, ReadError> {
    let version = match value.get("schemaVersion") {
        Some(Value::String(version)) => version.clone(),
        Some(other) => return Err(ReadError::UnsupportedSchemaVersion(other.to_string())),
        None => return Err(ReadError::MissingSchemaVersion),
    };
    match version.as_str() {
        crate::v2::SCHEMA_VERSION => read_v2(value, strict),
        "0" | "1" => {
            let legacy: crate::ProjectIr = serde_json::from_value(value)?;
            let migrated = migrate(&legacy).map_err(ReadError::Migration)?;
            Ok(Loaded {
                ir: migrated.ir,
                assets: migrated.assets,
                warnings: migrated.warnings,
                migrated: true,
            })
        }
        other => Err(ReadError::UnsupportedSchemaVersion(other.to_string())),
    }
}

fn read_v2(value: Value, strict: bool) -> Result<Loaded, ReadError> {
    let mut unknown = Vec::new();
    let ir: ProjectIr = serde_ignored::deserialize(value.into_deserializer(), |path| {
        unknown.push(Finding {
            severity: Severity::Warning,
            code: "property.unknown".to_string(),
            message: format!(
                "unknown property `{path}` ignored (forward-compatible additive read)"
            ),
            path: Some(format!("/{path}")),
            node_id: None,
            expected: None,
            actual: None,
            hint: Some(
                "producers write the schema shape; a newer optional property is ignored by this \
                 reader"
                    .to_string(),
            ),
        });
    })?;
    if strict && !unknown.is_empty() {
        for finding in &mut unknown {
            finding.severity = Severity::Error;
            finding.message = format!(
                "unknown property `{}` (additionalProperties: false)",
                finding
                    .path
                    .as_deref()
                    .unwrap_or("")
                    .trim_start_matches('/')
            );
        }
        return Err(ReadError::Invalid(unknown));
    }
    let report = ir.validate_report();
    if !report.errors.is_empty() {
        return Err(ReadError::Invalid(report.errors));
    }
    let mut warnings = unknown;
    warnings.extend(report.warnings);
    Ok(Loaded {
        ir,
        assets: BTreeMap::new(),
        warnings,
        migrated: false,
    })
}

impl ProjectIr {
    /// Validates the document and returns every error and warning.
    pub fn validate_report(&self) -> ValidationReport {
        validate(self)
    }

    /// Validates the document, failing on hard errors only.
    pub fn validate(&self) -> Result<(), Vec<Finding>> {
        validate_errors(self)
    }

    /// Serializes the document as a JSON value (stable struct key order).
    pub fn to_json_value(&self) -> Result<Value, serde_json::Error> {
        serde_json::to_value(self)
    }

    /// Serializes the document as JSON text (`pretty` = the designer's
    /// git-diffable form).
    pub fn to_json_string(&self, pretty: bool) -> Result<String, serde_json::Error> {
        if pretty {
            serde_json::to_string_pretty(self)
        } else {
            serde_json::to_string(self)
        }
    }
}
