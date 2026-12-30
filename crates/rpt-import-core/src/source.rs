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

/// The result of resolving one column name against a source's declared
/// columns: an exact match wins, then a unique case-insensitive match; several
/// case-only candidates are ambiguous and never guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColumnMatch<'a> {
    Declared(&'a str),
    Missing,
    Ambiguous,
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

    /// Exact-only head resolution: exact alias first, then exact source id.
    pub(crate) fn resolve_head_exact(&self, head: &str) -> Option<usize> {
        self.by_alias
            .get(head)
            .copied()
            .or_else(|| self.by_id.get(head).copied())
    }

    /// Case-insensitive head resolution: exact alias first, then exact source
    /// id; otherwise accept only a unique ASCII case-insensitive match across
    /// aliases/ids. Ambiguity or no match returns `None`.
    pub(crate) fn resolve_head(&self, head: &str) -> Option<usize> {
        if let Some(index) = self.resolve_head_exact(head) {
            return Some(index);
        }
        let mut matches = self.items.iter().enumerate().filter_map(|(index, source)| {
            (source.alias.eq_ignore_ascii_case(head) || source.id.eq_ignore_ascii_case(head))
                .then_some(index)
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first)
    }

    /// Crystal compatibility alias for the CI-aware [`Sources::resolve_head`].
    pub(crate) fn index_of_head(&self, head: &str) -> Option<usize> {
        self.resolve_head(head)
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

    /// Resolve `column` against one source's declared columns: exact path
    /// match first, then a unique ASCII case-insensitive match preserving
    /// declared case; case-only ambiguity is reported as
    /// [`ColumnMatch::Ambiguous`].
    pub(crate) fn column_match(&self, index: usize, column: &str) -> ColumnMatch<'_> {
        let Some(source) = self.items.get(index) else {
            return ColumnMatch::Missing;
        };
        if let Some(exact) = source
            .columns
            .iter()
            .find(|candidate| candidate.path == column)
        {
            return ColumnMatch::Declared(&exact.path);
        }
        let mut matches = source
            .columns
            .iter()
            .filter(|candidate| candidate.path.eq_ignore_ascii_case(column));
        let Some(first) = matches.next() else {
            return ColumnMatch::Missing;
        };
        if matches.next().is_some() {
            return ColumnMatch::Ambiguous;
        }
        ColumnMatch::Declared(&first.path)
    }

    /// Exact-only column resolution within one source (authored spelling must
    /// equal the declared column path).
    pub(crate) fn column_name(&self, index: usize, column: &str) -> Option<&str> {
        self.items
            .get(index)?
            .columns
            .iter()
            .find(|candidate| candidate.path == column)
            .map(|candidate| candidate.path.as_str())
    }

    /// Exact-first/unique case-insensitive column resolution within one
    /// source, preserving the declared column case. Ambiguity or no match
    /// returns `None`; use [`Sources::column_match`] to distinguish missing
    /// from ambiguous when declaring usage-derived columns.
    pub(crate) fn resolve_column_ci(&self, index: usize, column: &str) -> Option<&str> {
        match self.column_match(index, column) {
            ColumnMatch::Declared(name) => Some(name),
            ColumnMatch::Missing | ColumnMatch::Ambiguous => None,
        }
    }

    /// The declared kind of a column in one source (by source id).
    pub(crate) fn kind_of_source(&self, source_id: &str, column: &str) -> Option<FieldType> {
        let index = self.index_of(source_id)?;
        self.kind(index, column)
    }

    /// The declared kind of a column across all sources when every exact
    /// declaration agrees (the case-sensitive report-scope binding rule).
    pub(crate) fn unique_kind(&self, column: &str) -> Option<FieldType> {
        let exact: Vec<&Column> = self
            .items
            .iter()
            .flat_map(|source| source.columns.iter())
            .filter(|candidate| candidate.path == column)
            .collect();
        kind_consensus(&exact)
    }

    /// Case-insensitive variant of [`Sources::unique_kind`]: exact path matches
    /// first, then a unique ASCII case-insensitive match. Case-insensitive
    /// matches must share one declared spelling and every matching declaration
    /// must agree on the kind; ambiguity or no match returns `None`.
    #[allow(dead_code)] // opt-in helper for importers whose format is CI
    pub(crate) fn unique_kind_ci(&self, column: &str) -> Option<FieldType> {
        let exact: Vec<&Column> = self
            .items
            .iter()
            .flat_map(|source| source.columns.iter())
            .filter(|candidate| candidate.path == column)
            .collect();
        if !exact.is_empty() {
            return kind_consensus(&exact);
        }
        let insensitive: Vec<&Column> = self
            .items
            .iter()
            .flat_map(|source| source.columns.iter())
            .filter(|candidate| candidate.path.eq_ignore_ascii_case(column))
            .collect();
        let first = insensitive.first()?;
        if insensitive
            .iter()
            .any(|candidate| candidate.path != first.path)
        {
            return None;
        }
        kind_consensus(&insensitive)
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

    /// Finalizes the `modelPath` of every field bound to a declared source
    /// (case-sensitive form): the path is present exactly when that source's
    /// model can represent every column (an unrepresentable name keeps the
    /// field bindable without a model path - never a dangling reference). The
    /// column segment keeps its authored spelling.
    pub(crate) fn stamp_model_paths(&self, fields: &mut [Field]) {
        self.stamp_model_paths_with(fields, false);
    }

    /// Case-insensitive variant of [`Sources::stamp_model_paths`]: strips an
    /// alias/source-id head case-insensitively and canonicalizes the column
    /// segment to its declared case via [`Sources::resolve_column_ci`]; an
    /// undeclared or ambiguous column keeps the authored spelling.
    pub(crate) fn stamp_model_paths_ci(&self, fields: &mut [Field]) {
        self.stamp_model_paths_with(fields, true);
    }

    fn stamp_model_paths_with(&self, fields: &mut [Field], ci: bool) {
        for field in fields {
            let Some(source_id) = field.source_id.clone() else {
                continue;
            };
            let Some(index) = self.index_of(&source_id) else {
                field.model_path = None;
                continue;
            };
            let source = &self.items[index];
            // A binding path may carry the loop alias (`command.name`, the
            // repeat-scoped form) or the declared source id (`Command.name`,
            // the model-root form): both resolve to the same model column.
            let head_matches = |head: &str| {
                if ci {
                    head.eq_ignore_ascii_case(&source.alias)
                        || head.eq_ignore_ascii_case(&source.id)
                } else {
                    head == source.alias || head == source.id
                }
            };
            let authored = match field.path.split_once('.') {
                Some((head, rest)) if head_matches(head) => rest,
                _ => field.path.as_str(),
            };
            let column = if ci {
                match self.resolve_column_ci(index, authored) {
                    Some(column) => column,
                    // An undeclared or case-ambiguous column has no canonical
                    // model leaf: omit `modelPath` rather than emit one that
                    // exact validation would reject.
                    None => {
                        field.model_path = None;
                        continue;
                    }
                }
            } else {
                authored
            };
            let modeled = model_for(&source_id, &source.columns).is_some();
            field.model_path = modeled.then(|| format!("{source_id}.{column}"));
        }
    }
}

fn kind_consensus(matches: &[&Column]) -> Option<FieldType> {
    let first = matches.first()?;
    if matches.iter().any(|candidate| candidate.kind != first.kind) {
        return None;
    }
    Some(first.kind.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    type SourceSpec<'a> = (&'a str, &'a str, Vec<(&'a str, FieldType)>);

    fn build_sources(items: Vec<SourceSpec<'_>>) -> Sources {
        let mut sources = Sources::default();
        for (index, (id, alias, columns)) in items.into_iter().enumerate() {
            sources.by_id.insert(id.to_string(), index);
            sources.by_alias.insert(alias.to_string(), index);
            sources.items.push(Source {
                id: id.to_string(),
                alias: alias.to_string(),
                columns: columns
                    .into_iter()
                    .map(|(path, kind)| Column {
                        path: path.to_string(),
                        kind,
                    })
                    .collect(),
            });
        }
        sources
    }

    #[test]
    fn resolve_head_exact_vs_case_insensitive_unique() {
        let ambiguous = build_sources(vec![
            ("Command", "command", vec![]),
            ("command", "command2", vec![]),
        ]);
        assert_eq!(ambiguous.resolve_head_exact("Command"), Some(0));
        assert_eq!(ambiguous.resolve_head_exact("command"), Some(0));
        assert_eq!(ambiguous.resolve_head_exact("command2"), Some(1));
        assert_eq!(ambiguous.resolve_head_exact("COMMAND"), None);
        assert_eq!(ambiguous.resolve_head("Command"), Some(0));
        assert_eq!(ambiguous.resolve_head("command"), Some(0));
        assert_eq!(ambiguous.resolve_head("command2"), Some(1));
        assert_eq!(ambiguous.resolve_head("COMMAND"), None);
        assert_eq!(ambiguous.index_of_head("Command"), Some(0));

        let unique = build_sources(vec![("Command", "command", vec![])]);
        assert_eq!(unique.resolve_head_exact("COMMAND"), None);
        assert_eq!(unique.resolve_head("COMMAND"), Some(0));
    }

    #[test]
    fn resolve_column_exact_vs_case_insensitive_unique() {
        let sources = build_sources(vec![
            (
                "Command",
                "command",
                vec![
                    ("Name", FieldType::String),
                    ("NAME", FieldType::Number),
                    ("Qty", FieldType::Number),
                ],
            ),
            ("Other", "other", vec![("Only", FieldType::Date)]),
        ]);
        // Exact-only resolution.
        assert_eq!(sources.column_name(0, "Name"), Some("Name"));
        assert_eq!(sources.column_name(0, "NAME"), Some("NAME"));
        assert_eq!(sources.column_name(0, "name"), None);
        assert_eq!(sources.column_name(0, "qty"), None);
        assert_eq!(sources.column_name(1, "Only"), Some("Only"));
        assert_eq!(sources.column_name(1, "only"), None);

        // Case-insensitive exact-first/unique resolution.
        assert_eq!(
            sources.column_match(0, "Name"),
            ColumnMatch::Declared("Name")
        );
        assert_eq!(
            sources.column_match(0, "NAME"),
            ColumnMatch::Declared("NAME")
        );
        assert_eq!(sources.column_match(0, "name"), ColumnMatch::Ambiguous);
        assert_eq!(sources.resolve_column_ci(0, "name"), None);
        assert_eq!(sources.resolve_column_ci(0, "qty"), Some("Qty"));
        assert_eq!(sources.resolve_column_ci(0, "missing"), None);
        assert_eq!(sources.resolve_column_ci(1, "only"), Some("Only"));
    }

    #[test]
    fn unique_kind_exact_and_case_insensitive_variants() {
        let sources = build_sources(vec![
            (
                "Alpha",
                "alpha",
                vec![
                    ("Name", FieldType::String),
                    ("Qty", FieldType::Number),
                    ("Code", FieldType::String),
                ],
            ),
            (
                "Beta",
                "beta",
                vec![
                    ("name", FieldType::Number),
                    ("Qty", FieldType::Number),
                    ("Code", FieldType::String),
                ],
            ),
            (
                "Gamma",
                "gamma",
                vec![("Name", FieldType::String), ("NAME", FieldType::Number)],
            ),
        ]);
        // Exact-only unique_kind never canonicalizes case.
        assert_eq!(sources.unique_kind("Name"), Some(FieldType::String));
        assert_eq!(sources.unique_kind("name"), Some(FieldType::Number));
        assert_eq!(sources.unique_kind("Qty"), Some(FieldType::Number));
        assert_eq!(sources.unique_kind("code"), None);
        assert_eq!(sources.unique_kind("nAME"), None);

        // CI variant: exact wins, then unique case-insensitive spelling.
        assert_eq!(sources.unique_kind_ci("Name"), Some(FieldType::String));
        assert_eq!(sources.unique_kind_ci("name"), Some(FieldType::Number));
        assert_eq!(sources.unique_kind_ci("Qty"), Some(FieldType::Number));
        assert_eq!(sources.unique_kind_ci("code"), Some(FieldType::String));
        assert_eq!(sources.unique_kind_ci("nAME"), None);
        assert_eq!(sources.unique_kind_ci("missing"), None);

        let conflicting = build_sources(vec![
            ("Alpha", "alpha", vec![("Code", FieldType::String)]),
            ("Beta", "beta", vec![("Code", FieldType::Number)]),
        ]);
        assert_eq!(conflicting.unique_kind("Code"), None);
        assert_eq!(conflicting.unique_kind_ci("Code"), None);
        assert_eq!(conflicting.unique_kind_ci("code"), None);
    }

    #[test]
    fn stamp_model_paths_exact_vs_ci_canonical_column_case() {
        let sources = build_sources(vec![
            ("Command", "command", vec![("Name", FieldType::String)]),
            (
                "Ambiguous",
                "ambiguous",
                vec![("Name", FieldType::String), ("NAME", FieldType::String)],
            ),
        ]);
        let make_fields = || {
            let mut fields = Vec::new();
            for (path, source_id) in [
                ("command.name", "Command"),
                ("Command.NAME", "Command"),
                ("command.missing", "Command"),
                ("ambiguous.name", "Ambiguous"),
            ] {
                let mut field = crate::v2build::field(
                    path.to_string(),
                    rpt_core::FieldType::String,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
                field.source_id = Some(source_id.to_string());
                fields.push(field);
            }
            fields
        };

        // Base stamp_model_paths is exact: authored column spelling is kept.
        let mut exact_fields = make_fields();
        sources.stamp_model_paths(&mut exact_fields);
        assert_eq!(exact_fields[0].model_path.as_deref(), Some("Command.name"));
        assert_eq!(exact_fields[1].model_path.as_deref(), Some("Command.NAME"));
        assert_eq!(
            exact_fields[2].model_path.as_deref(),
            Some("Command.missing")
        );
        assert_eq!(
            exact_fields[3].model_path.as_deref(),
            Some("Ambiguous.name")
        );

        // CI variant canonicalizes declared column case; missing/ambiguous
        // columns omit modelPath (never an unresolvable path).
        let mut ci_fields = make_fields();
        sources.stamp_model_paths_ci(&mut ci_fields);
        assert_eq!(ci_fields[0].model_path.as_deref(), Some("Command.Name"));
        assert_eq!(ci_fields[1].model_path.as_deref(), Some("Command.Name"));
        assert_eq!(ci_fields[2].model_path, None);
        assert_eq!(ci_fields[3].model_path, None);
    }
}
