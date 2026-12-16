//! JSON Schema (draft 2020-12) subset → [`DataModel`].
//!
//! Supported shape keywords: `type` (string or array), `properties`,
//! `required`, `items`, local `$ref`/`$defs`, `title`, `description`,
//! `nullable`, `allOf`, homogeneous `oneOf`/`anyOf`, and the `date`/`date-time`
//! `format` hint. Value-constraint and annotation keywords (`enum`, `pattern`,
//! `minimum`, `examples`, …) do not change the shape and are ignored; the
//! keywords that would create dynamic keys or alternative shapes fail with
//! `jsonSchema.unsupportedKeyword` at the keyword's JSON Pointer.
//!
//! `docs/formats/data-model.md` §JSON Schema is the normative subset.

use std::collections::BTreeSet;

use rpt_core::v2::{DataModel, MODEL_MAX_DEPTH, MODEL_VERSION, ModelKind, ModelNode};
use serde_json::{Map, Value};

use crate::error::{ModelError, ModelResult, depth_error};
use crate::model::{array, ensure_name, escape_pointer, leaf, object, source_path, text};

/// Parses one JSON Schema document (the root schema) into a model named `data`.
pub fn parse(text: &str) -> ModelResult<DataModel> {
    let root: Value = serde_json::from_str(text)
        .map_err(|err| ModelError::new("json.syntax", "", format!("{err}")))?;
    let label = string_field(&root, "title", "")?;
    let description = string_field(&root, "description", "")?;
    let mut compiler = Compiler {
        root: &root,
        refs: Vec::new(),
    };
    let shape = compiler.compile(&root, "", 1)?;
    let node = materialize(shape, "data", label, description, false, 1, "")?;
    Ok(DataModel {
        version: MODEL_VERSION,
        root: node,
    })
}

/// One property of an object shape.
struct Prop {
    name: String,
    shape: Shape,
    /// Required by the `required` array of the object that declares it.
    required: bool,
    /// Absent from at least one alternative of a `oneOf`/`anyOf` union.
    optional_in_alternative: bool,
    label: Option<String>,
    description: Option<String>,
    pointer: String,
}

/// The shape expression a schema compiles to before merging.
enum Shape {
    /// Unconstrained (`{}`, `true`): the explicit `mixed` leaf.
    Any {
        nullable: bool,
    },
    /// `type: "null"`: the value is always null.
    Null,
    /// A closed leaf kind.
    Leaf {
        kind: ModelKind,
        nullable: bool,
    },
    Object {
        pointer: String,
        props: Vec<Prop>,
    },
    Array {
        pointer: String,
        item: Box<Shape>,
    },
    /// `allOf` composition (also `$ref` plus siblings).
    All(Vec<Shape>),
    /// `oneOf`/`anyOf` alternatives (shape union).
    AnyOf(Vec<Shape>),
}

struct Compiler<'a> {
    root: &'a Value,
    /// The resolved `$ref` pointers currently being compiled (cycle guard).
    refs: Vec<String>,
}

/// The `type` keyword: a closed kind, a null-only schema, or several kinds.
enum Declared {
    OnlyNull,
    Kind(ModelKind),
    Multiple,
}

impl<'a> Compiler<'a> {
    fn compile(&mut self, schema: &Value, pointer: &str, depth: usize) -> ModelResult<Shape> {
        // Schema nesting can wrap the model (`allOf`, `$ref`); the model depth
        // itself is enforced when the node is materialized.
        if depth > MODEL_MAX_DEPTH * 4 {
            return Err(depth_error(pointer));
        }
        match schema {
            Value::Bool(true) => Ok(Shape::Any { nullable: true }),
            Value::Bool(false) => Err(ModelError::new(
                "jsonSchema.falseSchema",
                pointer,
                "the `false` schema admits no value",
            )),
            Value::Object(map) => self.compile_object(map, pointer, depth),
            _ => Err(ModelError::new(
                "jsonSchema.invalid",
                pointer,
                "a JSON Schema must be an object or a boolean",
            )),
        }
    }

    fn compile_object(
        &mut self,
        map: &Map<String, Value>,
        pointer: &str,
        depth: usize,
    ) -> ModelResult<Shape> {
        check_keywords(map, pointer)?;
        let mut parts: Vec<Shape> = Vec::new();

        if let Some(reference) = map.get("$ref") {
            let reference = reference.as_str().ok_or_else(|| {
                ModelError::new("jsonSchema.invalid", pointer, "$ref must be a string")
            })?;
            let (target, target_pointer) = resolve_ref(self.root, reference, pointer)?;
            if self.refs.iter().any(|seen| seen == &target_pointer) {
                return Err(ModelError::new(
                    "jsonSchema.refCycle",
                    pointer,
                    format!("$ref {reference:?} is recursive; a model is a finite tree"),
                ));
            }
            self.refs.push(target_pointer.clone());
            let shape = self.compile(target, &target_pointer, depth + 1)?;
            self.refs.pop();
            parts.push(shape);
        }

        if let Some(all_of) = map.get("allOf") {
            let items = all_of
                .as_array()
                .filter(|items| !items.is_empty())
                .ok_or_else(|| {
                    ModelError::new(
                        "jsonSchema.invalid",
                        format!("{pointer}/allOf"),
                        "allOf must be a non-empty array of schemas",
                    )
                })?;
            for (index, item) in items.iter().enumerate() {
                parts.push(self.compile(item, &format!("{pointer}/allOf/{index}"), depth + 1)?);
            }
        }

        if let Some(local) = self.local_shape(map, pointer, depth)? {
            parts.push(local);
        }

        for keyword in ["oneOf", "anyOf"] {
            if let Some(alternatives) = map.get(keyword) {
                let items = alternatives
                    .as_array()
                    .filter(|items| !items.is_empty())
                    .ok_or_else(|| {
                        ModelError::new(
                            "jsonSchema.invalid",
                            format!("{pointer}/{keyword}"),
                            format!("{keyword} must be a non-empty array of schemas"),
                        )
                    })?;
                let mut shapes = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    shapes.push(self.compile(
                        item,
                        &format!("{pointer}/{keyword}/{index}"),
                        depth + 1,
                    )?);
                }
                parts.push(Shape::AnyOf(shapes));
            }
        }

        Ok(match parts.len() {
            0 => Shape::Any { nullable: true },
            1 => parts.pop().expect("one part"),
            _ => Shape::All(parts),
        })
    }

    /// The shape declared by the keywords that describe this schema level
    /// (`type`, `properties`, `items`, `format`, `nullable`).
    fn local_shape(
        &mut self,
        map: &Map<String, Value>,
        pointer: &str,
        depth: usize,
    ) -> ModelResult<Option<Shape>> {
        let (declared, type_nullable) = match map.get("type") {
            Some(value) => parse_type(value, pointer)?,
            None => (None, false),
        };
        let explicit_nullable = match map.get("nullable") {
            Some(value) => value.as_bool().ok_or_else(|| {
                ModelError::new("jsonSchema.invalid", pointer, "nullable must be a boolean")
            })?,
            None => false,
        };
        let nullable = type_nullable || explicit_nullable;

        let format = match map.get("format") {
            Some(Value::String(format)) => Some(format.as_str()),
            Some(_) => {
                return Err(ModelError::new(
                    "jsonSchema.invalid",
                    format!("{pointer}/format"),
                    "format must be a string",
                ));
            }
            None => None,
        };
        let date_format = matches!(format, Some("date" | "date-time" | "full-date"));

        let mut kind = match declared {
            Some(Declared::OnlyNull) => return Ok(Some(Shape::Null)),
            Some(Declared::Kind(kind)) => Some(kind),
            Some(Declared::Multiple) => Some(ModelKind::Mixed),
            None => None,
        };
        if date_format && matches!(kind, None | Some(ModelKind::String)) {
            kind = Some(ModelKind::Date);
        }

        let has_properties = map.contains_key("properties") || map.contains_key("required");
        let has_items = map.contains_key("items");
        if kind.is_none() {
            if has_properties {
                kind = Some(ModelKind::Object);
            } else if has_items {
                kind = Some(ModelKind::Array);
            }
        }

        match kind {
            None => Ok(Some(Shape::Any { nullable })),
            Some(ModelKind::Object) => Ok(Some(self.object_shape(map, pointer, depth)?)),
            Some(ModelKind::Array) => {
                let item = match map.get("items") {
                    Some(item) => self.compile(item, &format!("{pointer}/items"), depth + 1)?,
                    None => Shape::Any { nullable: true },
                };
                Ok(Some(Shape::Array {
                    pointer: pointer.to_string(),
                    item: Box::new(item),
                }))
            }
            Some(kind) if kind.is_leaf() => Ok(Some(Shape::Leaf { kind, nullable })),
            Some(_) => unreachable!("object/array are handled above"),
        }
    }

    fn object_shape(
        &mut self,
        map: &Map<String, Value>,
        pointer: &str,
        depth: usize,
    ) -> ModelResult<Shape> {
        let properties = match map.get("properties") {
            Some(Value::Object(properties)) => Some(properties),
            Some(_) => {
                return Err(ModelError::new(
                    "jsonSchema.invalid",
                    format!("{pointer}/properties"),
                    "properties must be an object",
                ));
            }
            None => None,
        };
        let required = match map.get("required") {
            Some(Value::Array(items)) => {
                let mut names = BTreeSet::new();
                for (index, item) in items.iter().enumerate() {
                    match item.as_str() {
                        Some(name) => {
                            names.insert(name.to_string());
                        }
                        None => {
                            return Err(ModelError::new(
                                "jsonSchema.invalid",
                                format!("{pointer}/required/{index}"),
                                "required entries must be property names",
                            ));
                        }
                    }
                }
                names
            }
            Some(_) => {
                return Err(ModelError::new(
                    "jsonSchema.invalid",
                    format!("{pointer}/required"),
                    "required must be an array of property names",
                ));
            }
            None => BTreeSet::new(),
        };

        let mut props: Vec<Prop> = Vec::new();
        if let Some(properties) = properties {
            for (name, subschema) in properties {
                let prop_pointer = format!("{pointer}/properties/{}", escape_pointer(name));
                ensure_name(name, "jsonSchema.name", &prop_pointer)?;
                let shape = self.compile(subschema, &prop_pointer, depth + 1)?;
                props.push(Prop {
                    name: name.clone(),
                    shape,
                    required: required.contains(name),
                    optional_in_alternative: false,
                    label: string_field(subschema, "title", &prop_pointer)?,
                    description: string_field(subschema, "description", &prop_pointer)?,
                    pointer: prop_pointer,
                });
            }
        }
        // A required name without a declared schema admits any value; `mixed`
        // is the explicit representation of that, never a guessed kind.
        for name in &required {
            if props.iter().any(|prop| &prop.name == name) {
                continue;
            }
            let prop_pointer = format!("{pointer}/required/{}", escape_pointer(name));
            ensure_name(name, "jsonSchema.name", &prop_pointer)?;
            props.push(Prop {
                name: name.clone(),
                shape: Shape::Any { nullable: true },
                required: true,
                optional_in_alternative: false,
                label: None,
                description: None,
                pointer: prop_pointer,
            });
        }
        if props.is_empty() {
            return Err(ModelError::new(
                "jsonSchema.emptyObject",
                pointer,
                "an object schema without named properties has no representable shape \
                 (dynamic keys are not supported)",
            ));
        }
        Ok(Shape::Object {
            pointer: pointer.to_string(),
            props,
        })
    }
}

fn parse_type(value: &Value, pointer: &str) -> ModelResult<(Option<Declared>, bool)> {
    let tokens: Vec<&str> = match value {
        Value::String(token) => vec![token.as_str()],
        Value::Array(items) => {
            let mut tokens = Vec::new();
            for (index, item) in items.iter().enumerate() {
                match item.as_str() {
                    Some(token) => tokens.push(token),
                    None => {
                        return Err(ModelError::new(
                            "jsonSchema.invalid",
                            format!("{pointer}/type/{index}"),
                            "type entries must be strings",
                        ));
                    }
                }
            }
            tokens
        }
        _ => {
            return Err(ModelError::new(
                "jsonSchema.invalid",
                format!("{pointer}/type"),
                "type must be a string or an array of strings",
            ));
        }
    };
    if tokens.is_empty() {
        return Err(ModelError::new(
            "jsonSchema.invalid",
            format!("{pointer}/type"),
            "type must not be empty",
        ));
    }
    let mut kinds: Vec<ModelKind> = Vec::new();
    let mut nullable = false;
    for token in tokens {
        let kind = match token {
            "null" => {
                nullable = true;
                continue;
            }
            "object" => ModelKind::Object,
            "array" => ModelKind::Array,
            "string" => ModelKind::String,
            "number" | "integer" => ModelKind::Number,
            "boolean" => ModelKind::Boolean,
            other => {
                return Err(ModelError::new(
                    "jsonSchema.type",
                    format!("{pointer}/type"),
                    format!("unknown JSON Schema type {other:?}"),
                ));
            }
        };
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    if kinds.is_empty() {
        return Ok((Some(Declared::OnlyNull), true));
    }
    let declared = if kinds.len() == 1 {
        Declared::Kind(kinds[0])
    } else {
        Declared::Multiple
    };
    Ok((Some(declared), nullable))
}

fn check_keywords(map: &Map<String, Value>, pointer: &str) -> ModelResult<()> {
    for key in map.keys() {
        match key.as_str() {
            // Shape keywords this parser implements.
            "type" | "properties" | "required" | "items" | "$defs" | "definitions" | "$ref"
            | "title" | "description" | "nullable" | "allOf" | "oneOf" | "anyOf" | "format" => {}
            // Annotation and value-constraint keywords: they do not describe
            // the shape, so they are ignored (never interpreted).
            "$schema" | "$id" | "$comment" | "$anchor" | "$vocabulary" | "default" | "examples"
            | "example" | "deprecated" | "readOnly" | "writeOnly" | "enum" | "const"
            | "pattern" | "minLength" | "maxLength" | "minimum" | "maximum"
            | "exclusiveMinimum" | "exclusiveMaximum" | "multipleOf" | "minItems" | "maxItems"
            | "uniqueItems" | "minProperties" | "maxProperties" | "contentEncoding"
            | "contentMediaType" | "contentSchema" => {}
            // `additionalProperties: false` only restricts; any other value
            // introduces keys the model cannot name.
            "additionalProperties" => {
                if map.get(key) != Some(&Value::Bool(false)) {
                    return Err(unsupported_keyword(key, pointer));
                }
            }
            _ => return Err(unsupported_keyword(key, pointer)),
        }
    }
    Ok(())
}

fn unsupported_keyword(key: &str, pointer: &str) -> ModelError {
    ModelError::new(
        "jsonSchema.unsupportedKeyword",
        format!("{pointer}/{}", escape_pointer(key)),
        format!("the `{key}` keyword is not part of the supported JSON Schema subset"),
    )
}

fn resolve_ref<'a>(
    root: &'a Value,
    reference: &str,
    pointer: &str,
) -> ModelResult<(&'a Value, String)> {
    let Some(pointer_part) = reference.strip_prefix('#') else {
        return Err(ModelError::new(
            "jsonSchema.remoteRef",
            pointer,
            format!("$ref {reference:?} is not a local reference; remote refs are not supported"),
        ));
    };
    if pointer_part.is_empty() {
        return Ok((root, String::new()));
    }
    if !pointer_part.starts_with('/') {
        return Err(ModelError::new(
            "jsonSchema.remoteRef",
            pointer,
            format!(
                "$ref {reference:?} names an anchor; only JSON Pointer refs (#/...) are supported"
            ),
        ));
    }
    let mut current = root;
    for token in pointer_part[1..].split('/') {
        let token = token.replace("~1", "/").replace("~0", "~");
        let next = match current {
            Value::Object(map) => map.get(&token),
            Value::Array(items) => token
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get(index)),
            _ => None,
        };
        current = next.ok_or_else(|| {
            ModelError::new(
                "jsonSchema.ref",
                pointer,
                format!("$ref {reference:?} does not resolve"),
            )
        })?;
    }
    Ok((current, pointer_part.to_string()))
}

fn string_field(schema: &Value, key: &str, pointer: &str) -> ModelResult<Option<String>> {
    match schema.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(text(Some(value))),
        Some(_) => Err(ModelError::new(
            "jsonSchema.invalid",
            format!("{pointer}/{}", escape_pointer(key)),
            format!("{key} must be a string"),
        )),
    }
}

fn materialize(
    shape: Shape,
    name: &str,
    label: Option<String>,
    description: Option<String>,
    extra_nullable: bool,
    depth: usize,
    pointer: &str,
) -> ModelResult<ModelNode> {
    if depth > MODEL_MAX_DEPTH {
        return Err(depth_error(pointer));
    }
    let shape = canonical(shape, pointer)?;
    match shape {
        Shape::Any { nullable } => Ok(leaf(
            name,
            ModelKind::Mixed,
            label,
            description,
            nullable || extra_nullable,
            source_path(pointer),
        )),
        Shape::Null => Ok(leaf(
            name,
            ModelKind::Mixed,
            label,
            description,
            true,
            source_path(pointer),
        )),
        Shape::Leaf { kind, nullable } => Ok(leaf(
            name,
            kind,
            label,
            description,
            nullable || extra_nullable,
            source_path(pointer),
        )),
        Shape::Object {
            pointer: object_pointer,
            props,
        } => {
            let mut children = Vec::new();
            for prop in props {
                let child_nullable = !prop.required || prop.optional_in_alternative;
                children.push(materialize(
                    prop.shape,
                    &prop.name,
                    prop.label,
                    prop.description,
                    child_nullable,
                    depth + 1,
                    &prop.pointer,
                )?);
            }
            Ok(object(
                name,
                children,
                label,
                description,
                source_path(&object_pointer),
            ))
        }
        Shape::Array {
            pointer: array_pointer,
            item,
        } => {
            let item = materialize(*item, "item", None, None, false, depth + 1, &array_pointer)?;
            Ok(array(
                name,
                item,
                label,
                description,
                source_path(&array_pointer),
            ))
        }
        Shape::All(_) | Shape::AnyOf(_) => unreachable!("canonical resolves compositions"),
    }
}

fn canonical(shape: Shape, pointer: &str) -> ModelResult<Shape> {
    match shape {
        Shape::All(parts) => {
            let mut parts = parts.into_iter();
            let mut merged = canonical(parts.next().expect("allOf is non-empty"), pointer)?;
            for part in parts {
                merged = merge_all(merged, canonical(part, pointer)?, pointer)?;
            }
            Ok(merged)
        }
        Shape::AnyOf(parts) => {
            let mut parts = parts.into_iter();
            let mut merged = canonical(parts.next().expect("oneOf/anyOf is non-empty"), pointer)?;
            for part in parts {
                merged = merge_any(merged, canonical(part, pointer)?);
            }
            Ok(merged)
        }
        other => Ok(other),
    }
}

fn merge_all(a: Shape, b: Shape, pointer: &str) -> ModelResult<Shape> {
    use Shape::*;
    Ok(match (a, b) {
        (Any { nullable: first }, Any { nullable: second }) => Any {
            nullable: first || second,
        },
        (Any { nullable }, other) | (other, Any { nullable }) => with_nullable(other, nullable),
        (Null, Null) => Null,
        (Null, _) | (_, Null) => {
            return Err(ModelError::new(
                "jsonSchema.allOfConflict",
                pointer,
                "allOf combines a null-only schema with a non-null schema",
            ));
        }
        (
            Leaf {
                kind: first,
                nullable: first_nullable,
            },
            Leaf {
                kind: second,
                nullable: second_nullable,
            },
        ) => {
            let kind = merge_leaf_kinds(first, second).ok_or_else(|| {
                ModelError::new(
                    "jsonSchema.allOfConflict",
                    pointer,
                    format!(
                        "allOf combines the incompatible kinds {:?} and {:?}",
                        first.as_str(),
                        second.as_str()
                    ),
                )
            })?;
            Leaf {
                kind,
                nullable: first_nullable || second_nullable,
            }
        }
        (
            Object {
                pointer: object_pointer,
                props: first,
            },
            Object { props: second, .. },
        ) => Object {
            pointer: object_pointer,
            props: merge_props_all(first, second),
        },
        (
            Array {
                pointer: array_pointer,
                item: first,
            },
            Array { item: second, .. },
        ) => Array {
            pointer: array_pointer,
            item: Box::new(merge_all(*first, *second, pointer)?),
        },
        (first, second) => {
            return Err(ModelError::new(
                "jsonSchema.allOfConflict",
                pointer,
                format!(
                    "allOf combines an {} schema with a {} schema",
                    shape_label(&first),
                    shape_label(&second)
                ),
            ));
        }
    })
}

fn merge_any(a: Shape, b: Shape) -> Shape {
    use Shape::*;
    match (a, b) {
        // An unconstrained alternative admits any value.
        (Any { .. }, _) | (_, Any { .. }) => Any { nullable: true },
        (Null, other) | (other, Null) => with_nullable(other, true),
        (
            Leaf {
                kind: first,
                nullable: first_nullable,
            },
            Leaf {
                kind: second,
                nullable: second_nullable,
            },
        ) => Leaf {
            kind: merge_leaf_kinds_any(first, second),
            nullable: first_nullable || second_nullable,
        },
        (
            Object {
                pointer,
                props: first,
            },
            Object { props: second, .. },
        ) => Object {
            pointer,
            props: union_props(first, second),
        },
        (
            Array {
                pointer,
                item: first,
            },
            Array { item: second, .. },
        ) => Array {
            pointer,
            item: Box::new(merge_any(*first, *second)),
        },
        (first, second) => Any {
            nullable: shape_nullable(&first) || shape_nullable(&second),
        },
    }
}

fn with_nullable(shape: Shape, nullable: bool) -> Shape {
    match shape {
        Shape::Any { nullable: inner } => Shape::Any {
            nullable: inner || nullable,
        },
        Shape::Leaf {
            kind,
            nullable: inner,
        } => Shape::Leaf {
            kind,
            nullable: inner || nullable,
        },
        // Containers carry no nullable flag; a null container value is the
        // parent's absence rule (rpts-v2 §9.1).
        other => other,
    }
}

fn shape_nullable(shape: &Shape) -> bool {
    match shape {
        Shape::Any { nullable } | Shape::Leaf { nullable, .. } => *nullable,
        Shape::Null => true,
        _ => false,
    }
}

fn shape_label(shape: &Shape) -> &'static str {
    match shape {
        Shape::Any { .. } => "unconstrained",
        Shape::Null => "null",
        Shape::Leaf { .. } => "leaf",
        Shape::Object { .. } => "object",
        Shape::Array { .. } => "array",
        Shape::All(_) => "allOf",
        Shape::AnyOf(_) => "oneOf/anyOf",
    }
}

fn merge_leaf_kinds(first: ModelKind, second: ModelKind) -> Option<ModelKind> {
    if first == second {
        return Some(first);
    }
    match (first, second) {
        (ModelKind::Date, ModelKind::String) | (ModelKind::String, ModelKind::Date) => {
            Some(ModelKind::String)
        }
        // `mixed` is "one of several kinds"; intersecting it with a concrete
        // kind narrows to that kind.
        (ModelKind::Mixed, other) | (other, ModelKind::Mixed) => Some(other),
        _ => None,
    }
}

fn merge_leaf_kinds_any(first: ModelKind, second: ModelKind) -> ModelKind {
    if first == second {
        return first;
    }
    match (first, second) {
        (ModelKind::Date, ModelKind::String) | (ModelKind::String, ModelKind::Date) => {
            ModelKind::String
        }
        _ => ModelKind::Mixed,
    }
}

fn merge_props_all(mut first: Vec<Prop>, second: Vec<Prop>) -> Vec<Prop> {
    for prop in second {
        if let Some(existing) = first.iter_mut().find(|item| item.name == prop.name) {
            let previous = std::mem::replace(&mut existing.shape, Shape::Any { nullable: false });
            existing.shape = Shape::All(vec![previous, prop.shape]);
            existing.required = existing.required || prop.required;
            existing.optional_in_alternative =
                existing.optional_in_alternative || prop.optional_in_alternative;
            if existing.label.is_none() {
                existing.label = prop.label;
            }
            if existing.description.is_none() {
                existing.description = prop.description;
            }
        } else {
            first.push(prop);
        }
    }
    first
}

fn union_props(mut first: Vec<Prop>, second: Vec<Prop>) -> Vec<Prop> {
    let second_names: BTreeSet<String> = second.iter().map(|prop| prop.name.clone()).collect();
    for mut prop in second {
        if let Some(existing) = first.iter_mut().find(|item| item.name == prop.name) {
            let previous = std::mem::replace(&mut existing.shape, Shape::Any { nullable: false });
            existing.shape = Shape::AnyOf(vec![previous, prop.shape]);
            existing.required = existing.required && prop.required;
            existing.optional_in_alternative =
                existing.optional_in_alternative || prop.optional_in_alternative;
            if existing.label.is_none() {
                existing.label = prop.label;
            }
            if existing.description.is_none() {
                existing.description = prop.description;
            }
        } else {
            prop.required = false;
            prop.optional_in_alternative = true;
            first.push(prop);
        }
    }
    for prop in first.iter_mut() {
        if !second_names.contains(&prop.name) {
            prop.required = false;
            prop.optional_in_alternative = true;
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_value(value: Value) -> ModelResult<DataModel> {
        parse(&value.to_string())
    }

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    #[test]
    fn properties_required_and_nullability_map_to_nodes() {
        let model = parse_value(serde_json::json!({
            "type": "object",
            "required": ["id"],
            "properties": {
                "id": { "type": "integer" },
                "note": { "type": ["string", "null"], "title": "Note" },
                "created": { "type": "string", "format": "date" }
            }
        }))
        .expect("schema parses");
        assert_eq!(model.root.name, "data");
        assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "id").nullable, None);
        assert_eq!(child(&model.root, "note").kind, ModelKind::String);
        assert_eq!(child(&model.root, "note").nullable, Some(true));
        assert_eq!(child(&model.root, "note").label.as_deref(), Some("Note"));
        assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
    }

    #[test]
    fn local_refs_and_all_of_merge() {
        let model = parse_value(serde_json::json!({
            "type": "object",
            "required": ["line"],
            "properties": { "line": { "$ref": "#/$defs/line" } },
            "$defs": {
                "line": {
                    "allOf": [
                        { "type": "object", "required": ["sku"], "properties": { "sku": { "type": "string" } } },
                        { "type": "object", "properties": { "qty": { "type": "number" } } }
                    ]
                }
            }
        }))
        .expect("schema parses");
        let line = child(&model.root, "line");
        assert_eq!(line.kind, ModelKind::Object);
        assert_eq!(child(line, "sku").nullable, None);
        assert_eq!(child(line, "qty").nullable, Some(true));
    }

    #[test]
    fn homogeneous_alternatives_merge_and_heterogeneous_ones_are_mixed() {
        let homogeneous = parse_value(serde_json::json!({
            "type": "object",
            "properties": {
                "value": {
                    "anyOf": [
                        { "type": "object", "required": ["a"], "properties": { "a": { "type": "string" } } },
                        { "type": "object", "properties": { "b": { "type": "number" } } }
                    ]
                }
            }
        }))
        .expect("schema parses");
        let value = child(&homogeneous.root, "value");
        assert_eq!(value.kind, ModelKind::Object);
        assert_eq!(child(value, "a").nullable, Some(true));
        assert_eq!(child(value, "b").nullable, Some(true));

        let heterogeneous = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "value": { "oneOf": [ { "type": "string" }, { "type": "number" } ] } }
        }))
        .expect("schema parses");
        assert_eq!(child(&heterogeneous.root, "value").kind, ModelKind::Mixed);
    }

    #[test]
    fn unsupported_keywords_fail_with_the_json_pointer() {
        let error = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "object", "patternProperties": {} } }
        }))
        .expect_err("patternProperties is unsupported");
        assert_eq!(error.code, "jsonSchema.unsupportedKeyword");
        assert_eq!(error.path, "/properties/x/patternProperties");
    }

    #[test]
    fn dynamic_additional_properties_fail_but_false_is_allowed() {
        let error = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "string" } },
            "additionalProperties": { "type": "string" }
        }))
        .expect_err("dynamic keys");
        assert_eq!(error.code, "jsonSchema.unsupportedKeyword");
        assert_eq!(error.path, "/additionalProperties");

        parse_value(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "string" } },
            "additionalProperties": false
        }))
        .expect("false only restricts");
    }

    #[test]
    fn remote_refs_and_cycles_fail() {
        let remote = parse_value(serde_json::json!({ "$ref": "https://example.com/schema.json" }))
            .expect_err("remote ref");
        assert_eq!(remote.code, "jsonSchema.remoteRef");

        let cycle = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "node": { "$ref": "#/$defs/node" } },
            "$defs": {
                "node": {
                    "type": "object",
                    "properties": { "child": { "$ref": "#/$defs/node" } }
                }
            }
        }))
        .expect_err("recursive schema");
        assert_eq!(cycle.code, "jsonSchema.refCycle");
    }

    #[test]
    fn empty_objects_and_false_schemas_fail() {
        let empty = parse_value(serde_json::json!({ "type": "object" })).expect_err("empty object");
        assert_eq!(empty.code, "jsonSchema.emptyObject");

        let false_schema =
            parse_value(serde_json::json!({ "type": "object", "properties": { "x": false } }))
                .expect_err("false schema");
        assert_eq!(false_schema.code, "jsonSchema.falseSchema");
    }

    #[test]
    fn type_arrays_with_several_kinds_are_mixed() {
        let model = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": ["string", "number"] } }
        }))
        .expect("schema parses");
        assert_eq!(child(&model.root, "x").kind, ModelKind::Mixed);
    }

    #[test]
    fn required_names_without_properties_are_mixed() {
        let model = parse_value(serde_json::json!({
            "type": "object",
            "required": ["x"]
        }))
        .expect("schema parses");
        assert_eq!(child(&model.root, "x").kind, ModelKind::Mixed);
        assert_eq!(child(&model.root, "x").nullable, Some(true));
    }

    #[test]
    fn all_of_conflicts_and_unknown_types_fail() {
        let conflict = parse_value(serde_json::json!({
            "allOf": [{ "type": "string" }, { "type": "number" }]
        }))
        .expect_err("incompatible allOf");
        assert_eq!(conflict.code, "jsonSchema.allOfConflict");

        let unknown = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "decimal" } }
        }))
        .expect_err("unknown type token");
        assert_eq!(unknown.code, "jsonSchema.type");

        let name = parse_value(serde_json::json!({
            "type": "object",
            "properties": { "order.id": { "type": "string" } }
        }))
        .expect_err("dot in a property name");
        assert_eq!(name.code, "jsonSchema.name");
        assert_eq!(name.path, "/properties/order.id");
    }

    #[test]
    fn deeper_than_the_contract_fails() {
        let mut schema = serde_json::json!({ "type": "string" });
        for _ in 0..MODEL_MAX_DEPTH + 2 {
            schema = serde_json::json!({
                "type": "object",
                "properties": { "child": schema }
            });
        }
        let error = parse_value(schema).expect_err("too deep");
        assert_eq!(error.code, "model.depth");
    }
}
