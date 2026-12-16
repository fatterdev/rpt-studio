//! Neutral data-contract projection shared by the seven importers (CE2, D019).
//!
//! A source's declared columns become one `dataSources[].model` — an array root
//! named after the source whose item object carries the columns — and every
//! bindable `fields[]` entry carries `sourceId` + `modelPath`. Relation paths
//! (`Person.Office`) nest as objects in the model and stay dotted in the field
//! path, so the runtime resolves them row-relative (`docs/FORMAT.md` "Data
//! model"). Columns with the same name in two sources keep their own namespace
//! (no first-wins); a duplicate declaration inside one source merges, and a
//! kind conflict becomes an explicit `mixed` leaf.

use std::collections::HashMap;

use rpt_core::v2::{DataModel, Field, FieldType, MODEL_VERSION, ModelKind, ModelNode};

use crate::v2build::DataSources;

/// One declared column of a source: its row-relative path (dotted for relation
/// hops) and its type.
#[derive(Debug, Clone)]
pub(crate) struct Column {
    pub path: String,
    pub kind: FieldType,
}

#[derive(Debug)]
struct Source {
    id: String,
    alias: String,
    columns: Vec<Column>,
}

/// The declared sources of one import, in file order.
#[derive(Default)]
pub(crate) struct Sources {
    items: Vec<Source>,
    by_id: HashMap<String, usize>,
    by_alias: HashMap<String, usize>,
}

impl Sources {
    /// Declares one data source (id and alias unique) and returns its index.
    /// Declaring the same id hint twice returns the existing source.
    pub(crate) fn declare(
        &mut self,
        data_sources: &mut DataSources,
        id_hint: &str,
        kind: &str,
        description: Option<String>,
        query: Option<String>,
    ) -> usize {
        let hint = crate::util::sanitize_id(id_hint);
        if let Some(index) = self.by_id.get(&hint).copied() {
            return index;
        }
        let id = data_sources.declare(id_hint, kind, description, query);
        if let Some(index) = self.by_id.get(&id).copied() {
            return index;
        }
        let base = crate::util::sanitize_alias(&id);
        let mut alias = base.clone();
        let mut counter = 1usize;
        while self.by_alias.contains_key(&alias) {
            counter += 1;
            alias = format!("{base}{counter}");
        }
        let index = self.items.len();
        self.items.push(Source {
            id: id.clone(),
            alias: alias.clone(),
            columns: Vec::new(),
        });
        self.by_id.insert(id, index);
        self.by_alias.insert(alias, index);
        index
    }

    pub(crate) fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    pub(crate) fn index_of_alias(&self, alias: &str) -> Option<usize> {
        self.by_alias.get(alias).copied()
    }

    pub(crate) fn id(&self, index: usize) -> &str {
        &self.items[index].id
    }

    pub(crate) fn alias(&self, index: usize) -> &str {
        &self.items[index].alias
    }

    /// The first declared source (document order): the deterministic binding
    /// for a data region that names none.
    pub(crate) fn first_index(&self) -> Option<usize> {
        (!self.items.is_empty()).then_some(0)
    }

    /// Declares a column of a source. The same name declared twice in one
    /// source merges; a kind conflict becomes the explicit `mixed` leaf.
    pub(crate) fn add_column(&mut self, index: usize, path: &str, kind: FieldType) {
        let Some(source) = self.items.get_mut(index) else {
            return;
        };
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        match source.columns.iter_mut().find(|column| column.path == path) {
            Some(existing) => {
                if existing.kind != kind {
                    existing.kind = FieldType::Other("mixed".to_string());
                }
            }
            None => source.columns.push(Column {
                path: path.to_string(),
                kind,
            }),
        }
    }

    pub(crate) fn kind(&self, index: usize, column: &str) -> Option<FieldType> {
        self.items
            .get(index)?
            .columns
            .iter()
            .find(|candidate| candidate.path == column)
            .map(|candidate| candidate.kind.clone())
    }

    /// The declared kind of a column in one source (by source id).
    pub(crate) fn kind_of_source(&self, source_id: &str, column: &str) -> Option<FieldType> {
        let index = self.index_of(source_id)?;
        self.kind(index, column)
    }

    /// The declared kind of a column when exactly one source declares it and
    /// every declaration agrees (the report-scope binding rule).
    pub(crate) fn unique_kind(&self, column: &str) -> Option<FieldType> {
        let mut found: Option<&FieldType> = None;
        for source in &self.items {
            if let Some(candidate) = source.columns.iter().find(|c| c.path == column) {
                match found {
                    None => found = Some(&candidate.kind),
                    Some(kind) if kind == &candidate.kind => {}
                    Some(_) => return None,
                }
            }
        }
        found.cloned()
    }

    /// Attaches one model per source. A source whose columns cannot form a
    /// model (none declared, or a name used as both leaf and object) keeps its
    /// data source without a model — the field paths stay bindable.
    pub(crate) fn finish(&self, data_sources: &mut DataSources) {
        for source in &self.items {
            if let Some(model) = model_for(&source.id, &source.columns) {
                data_sources.attach_model(&source.id, model);
            }
        }
    }

    /// The bindable projection of every declared column: `{alias}.{column}`
    /// with `sourceId` and the absolute `modelPath`.
    pub(crate) fn fields(&self) -> Vec<Field> {
        let mut out = Vec::new();
        for source in &self.items {
            for column in &source.columns {
                out.push(projected_field(
                    &source.alias,
                    &source.id,
                    &column.path,
                    column.kind.clone(),
                ));
            }
        }
        out
    }

    /// Finalizes the `modelPath` of every field bound to a declared source:
    /// the path is present exactly when that source's model can represent
    /// every column (an unrepresentable name keeps the field bindable without
    /// a model path — never a dangling reference).
    pub(crate) fn stamp_model_paths(&self, fields: &mut [Field]) {
        for field in fields {
            let Some(source_id) = field.source_id.clone() else {
                continue;
            };
            let Some(index) = self.index_of(&source_id) else {
                field.model_path = None;
                continue;
            };
            let source = &self.items[index];
            let prefix = format!("{}.", source.alias);
            let column = field.path.strip_prefix(&prefix).unwrap_or(&field.path);
            let modeled = model_for(&source_id, &source.columns).is_some();
            field.model_path = modeled.then(|| format!("{source_id}.{column}"));
        }
    }
}

/// A `fields[]` entry bound to a source column: the runtime path is
/// alias-relative (`lines.Qty`), `modelPath` is absolute (`Lines.Qty`).
pub(crate) fn projected_field(
    alias: &str,
    source_id: &str,
    column: &str,
    kind: FieldType,
) -> Field {
    // A `mixed` model leaf (a merged kind conflict) binds as string: the
    // field type is the documented degradation, the model keeps the explicit
    // `mixed` kind.
    let kind = match kind {
        FieldType::Other(_) => FieldType::String,
        other => other,
    };
    Field {
        path: format!("{alias}.{column}"),
        kind,
        label: None,
        description: None,
        source_id: Some(source_id.to_string()),
        model_path: Some(format!("{source_id}.{column}")),
        format: None,
        prompt: None,
        default: None,
        multi: None,
    }
}

/// A parameter declaration (`fields[].prompt/default/multi`, D014 / WP6):
/// declared from the source or from its usage, the host prompts for the value.
pub(crate) fn parameter_field(
    name: &str,
    kind: FieldType,
    label: Option<String>,
    default: Option<serde_json::Value>,
    multi: Option<bool>,
) -> Field {
    Field {
        path: format!("?{name}"),
        kind,
        label,
        description: None,
        source_id: None,
        model_path: None,
        format: None,
        prompt: Some(name.to_string()),
        default,
        multi,
    }
}

/// The model of one source: an array root named after the source whose item
/// object carries the columns (dotted relation paths nest as objects).
/// `None` when there is no column to describe or a name is both leaf and
/// object — the model cannot represent that shape.
pub(crate) fn model_for(source_id: &str, columns: &[Column]) -> Option<DataModel> {
    if columns.is_empty() {
        return None;
    }
    let mut item = object_node("row");
    for column in columns {
        if !insert_column(&mut item, &column.path, &column.kind) {
            return None;
        }
    }
    if item
        .children
        .as_ref()
        .is_none_or(|children| children.is_empty())
    {
        return None;
    }
    let mut root = object_node(source_id);
    root.kind = ModelKind::Array;
    root.children = None;
    root.item = Some(Box::new(item));
    Some(DataModel {
        version: MODEL_VERSION,
        root,
    })
}

fn object_node(name: &str) -> ModelNode {
    ModelNode {
        name: name.to_string(),
        kind: ModelKind::Object,
        label: None,
        description: None,
        nullable: None,
        source_path: None,
        children: Some(Vec::new()),
        item: None,
    }
}

fn leaf_node(name: &str, kind: &FieldType) -> ModelNode {
    ModelNode {
        name: name.to_string(),
        kind: model_kind(kind),
        label: None,
        description: None,
        nullable: None,
        source_path: None,
        children: None,
        item: None,
    }
}

fn model_kind(kind: &FieldType) -> ModelKind {
    match kind {
        FieldType::String => ModelKind::String,
        FieldType::Number => ModelKind::Number,
        FieldType::Date => ModelKind::Date,
        FieldType::Boolean => ModelKind::Boolean,
        FieldType::Other(_) => ModelKind::Mixed,
    }
}

/// Inserts one dotted column path; `false` when the path cannot be represented
/// (a segment is already a leaf, or a leaf is already an object).
fn insert_column(node: &mut ModelNode, path: &str, kind: &FieldType) -> bool {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return true;
    }
    let Some((first, rest)) = segments.split_first() else {
        return true;
    };
    if !rpt_core::v2::is_model_name(first) {
        return false;
    }
    let children = node.children.get_or_insert_with(Vec::new);
    let position = children.iter().position(|child| child.name == *first);
    if rest.is_empty() {
        return match position {
            None => {
                children.push(leaf_node(first, kind));
                true
            }
            Some(index) => {
                // Same leaf declared twice: merge (mixed on conflict).
                let existing = &mut children[index];
                if existing.kind == ModelKind::Object || existing.kind == ModelKind::Array {
                    return false;
                }
                if existing.kind != model_kind(kind) {
                    existing.kind = ModelKind::Mixed;
                }
                true
            }
        };
    }
    let index = match position {
        Some(index) => {
            let existing = &mut children[index];
            if existing.kind != ModelKind::Object {
                return false;
            }
            index
        }
        None => {
            children.push(object_node(first));
            children.len() - 1
        }
    };
    insert_column(&mut children[index], &rest.join("."), kind)
}
