//! Neutral data-model parsers and deterministic sample generation (D019 / DM2).
//!
//! A **model** is the declared shape of a data source (`dataSources[].model`,
//! `docs/formats/rpts-v2.md` §9.1); it is inert and optional. This crate turns
//! the programmatic inputs a host already has into that shape:
//!
//! | [`ModelFormat`] | Input | Parser |
//! |---|---|---|
//! | `JsonSchema` | JSON Schema draft 2020-12 subset | [`json_schema`] |
//! | `JsonSample` | a representative JSON payload | [`json_sample`] |
//! | `Xsd` | XML Schema (typed DataSet) | [`xsd`] |
//! | `XmlSample` | a representative XML document | [`xml_sample`] |
//! | `Csv` | RFC 4180 comma-separated table | [`csv`] |
//! | `Tsv` | RFC 4180 tab-separated table | [`csv`] |
//! | `Dataset` | neutral dataset descriptor (JSON) | [`dataset`] |
//!
//! Every parser fails loudly with a [`ModelError`] for a construct outside its
//! documented subset — never with a guessed shape. [`sample`] derives the
//! deterministic `sample-data.json` object from a model.
//!
//! The supported subsets, the XML conventions, the error codes and the sample
//! rules are normative in `docs/formats/data-model.md`.

mod csv;
mod dataset;
mod error;
mod json_sample;
mod json_schema;
mod merge;
mod model;
mod sample;
mod scalar;
mod xml_sample;
mod xsd;

use std::fmt;

use rpt_core::v2::DataModel;

pub use error::{ModelError, ModelResult};
pub use sample::{
    SAMPLE_DATE, ir_sample_data, ir_sample_data_json, model_sample_data, model_sample_data_json,
};

/// The programmatic inputs this crate reads (`docs/formats/data-model.md` §Inputs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelFormat {
    /// JSON Schema draft 2020-12, documented subset.
    JsonSchema,
    /// A representative JSON document; the shape is inferred and merged.
    JsonSample,
    /// XML Schema: complex/simple types, elements, attributes, occurrences.
    Xsd,
    /// A representative XML document: attributes `@name`, text `#text`.
    XmlSample,
    /// A comma-separated table (RFC 4180).
    Csv,
    /// A tab-separated table (RFC 4180 quoting, tab delimiter).
    Tsv,
    /// The neutral dataset descriptor for hosts with a typed DataSet/ORM.
    Dataset,
}

impl ModelFormat {
    /// Every format, in documentation order.
    pub const ALL: [ModelFormat; 7] = [
        ModelFormat::JsonSchema,
        ModelFormat::JsonSample,
        ModelFormat::Xsd,
        ModelFormat::XmlSample,
        ModelFormat::Csv,
        ModelFormat::Tsv,
        ModelFormat::Dataset,
    ];

    /// The canonical id the wasm facade and the docs use.
    pub fn id(self) -> &'static str {
        match self {
            Self::JsonSchema => "json-schema",
            Self::JsonSample => "json-sample",
            Self::Xsd => "xsd",
            Self::XmlSample => "xml",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Dataset => "dataset",
        }
    }

    /// Resolves a canonical id or a documented alias (case-insensitive).
    pub fn from_id(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "json-schema" | "jsonschema" | "json_schema" => Some(Self::JsonSchema),
            "json-sample" | "jsonsample" | "json_sample" => Some(Self::JsonSample),
            "xsd" | "xml-schema" => Some(Self::Xsd),
            "xml" | "xml-sample" | "xmlsample" => Some(Self::XmlSample),
            "csv" => Some(Self::Csv),
            "tsv" | "tab" | "tab-separated" => Some(Self::Tsv),
            "dataset" | "data-set" => Some(Self::Dataset),
            _ => None,
        }
    }
}

impl fmt::Display for ModelFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// Parses one programmatic model source into the inert [`DataModel`].
pub fn parse_model(format: ModelFormat, bytes: &[u8]) -> ModelResult<DataModel> {
    let text = decode(bytes)?;
    if matches!(format, ModelFormat::Xsd | ModelFormat::XmlSample) {
        ensure_xml_nesting(text)?;
    }
    match format {
        ModelFormat::JsonSchema => json_schema::parse(text),
        ModelFormat::JsonSample => json_sample::parse(text),
        ModelFormat::Xsd => xsd::parse(text),
        ModelFormat::XmlSample => xml_sample::parse(text),
        ModelFormat::Csv => csv::parse(text, ','),
        ModelFormat::Tsv => csv::parse(text, '\t'),
        ModelFormat::Dataset => dataset::parse(text),
    }
}

/// The deepest XML nesting the model parsers accept (PR11 robustness): the XML
/// parser recurses once per element, so a deeper document would exhaust the
/// native/wasm stack before a typed error exists. 128 is far above the
/// documented model depth cap (32) and safely below the smallest stack the
/// project builds for.
const MAX_XML_NESTING: usize = 128;

fn ensure_xml_nesting(text: &str) -> ModelResult<()> {
    let depth = rpt_core::xml::max_nesting(text);
    if depth > MAX_XML_NESTING {
        return Err(ModelError::new(
            "xml.depth",
            "",
            format!(
                "the XML source nests {depth} elements deep; the parser accepts at most \
                 {MAX_XML_NESTING} (a deeper document would exhaust the parser stack)"
            ),
        ));
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> ModelResult<&str> {
    let text = std::str::from_utf8(bytes).map_err(|err| {
        ModelError::new(
            "input.encoding",
            "",
            format!("the input is not valid UTF-8: {err}"),
        )
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Err(ModelError::new("input.empty", "", "the input is empty"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_accept_documented_aliases() {
        for format in ModelFormat::ALL {
            assert_eq!(ModelFormat::from_id(format.id()), Some(format));
        }
        assert_eq!(
            ModelFormat::from_id("JSON-Schema"),
            Some(ModelFormat::JsonSchema)
        );
        assert_eq!(
            ModelFormat::from_id("xml-sample"),
            Some(ModelFormat::XmlSample)
        );
        assert_eq!(ModelFormat::from_id("tsv"), Some(ModelFormat::Tsv));
        assert_eq!(ModelFormat::from_id("yaml"), None);
    }

    #[test]
    fn the_tab_format_uses_the_tab_delimiter() {
        let model = parse_model(ModelFormat::Tsv, b"a\tb\n1\t2\n").expect("tsv parses");
        let row = model.root.item.as_deref().expect("row");
        let children = row.children.as_ref().expect("columns");
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].kind, rpt_core::v2::ModelKind::Number);
    }

    #[test]
    fn empty_and_mis_encoded_inputs_fail_loudly() {
        let empty = parse_model(ModelFormat::JsonSample, b"  \n").expect_err("empty");
        assert_eq!(empty.code, "input.empty");
        let bom =
            parse_model(ModelFormat::JsonSample, b"\xef\xbb\xbf{\"a\":1}").expect("BOM stripped");
        assert_eq!(bom.root.name, "data");
        let bad = parse_model(ModelFormat::JsonSample, &[0xff, 0xfe]).expect_err("utf-8");
        assert_eq!(bad.code, "input.encoding");
    }
}
