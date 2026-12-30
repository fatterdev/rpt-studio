//! Razor POCO model generation (port of `exporters/razor/model.ts`).

use crate::document::{ExportDocument, ExportField, split_first_row_path};
use rpt_core::FieldType;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropDef {
    pub name: String,
    pub type_: String,
    pub list: bool,
}

pub struct ClassDef {
    pub name: String,
    props: Vec<PropDef>,
    index: HashMap<String, usize>,
}

impl ClassDef {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            props: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn get(&self, name: &str) -> Option<&PropDef> {
        self.index.get(name).map(|i| &self.props[*i])
    }

    // JS Map.set semantics: insert or overwrite in place, preserving position.
    fn set(&mut self, prop: PropDef) {
        match self.index.get(&prop.name) {
            Some(i) => self.props[*i] = prop,
            None => {
                self.index.insert(prop.name.clone(), self.props.len());
                self.props.push(prop);
            }
        }
    }

    fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub fn props(&self) -> &[PropDef] {
        &self.props
    }
}

fn cs_type(field_type: FieldType) -> &'static str {
    match field_type {
        FieldType::String => "string",
        FieldType::Number => "decimal",
        FieldType::Date => "DateTime",
        FieldType::Boolean => "bool",
    }
}

fn is_primitive(type_: &str) -> bool {
    matches!(type_, "string" | "decimal" | "DateTime" | "bool")
}

pub fn pascal_case(value: &str) -> String {
    let parts: Vec<&str> = value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return "Item".to_string();
    }
    parts
        .iter()
        .map(|p| {
            let mut chars = p.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

pub fn pascal_path(path: &str) -> String {
    path.split('.')
        .filter(|p| !p.is_empty())
        .map(pascal_case)
        .collect::<Vec<_>>()
        .join(".")
}

/// How path segments name classes and properties in the generated model.
/// C# POCOs pascal-case everything; TS interfaces keep the verbatim data keys
/// (the JSON the SFC receives has the original names).
pub struct Naming {
    pub class: fn(&str) -> String,
    pub prop: fn(&str) -> String,
}

fn verbatim_key(value: &str) -> String {
    value.to_string()
}

pub const PASCAL_NAMING: Naming = Naming {
    class: pascal_case,
    prop: pascal_case,
};

pub const VERBATIM_NAMING: Naming = Naming {
    class: pascal_case,
    prop: verbatim_key,
};

struct ModelBuilder {
    classes: Vec<ClassDef>,
    index: HashMap<String, usize>,
    naming: &'static Naming,
}

impl ModelBuilder {
    fn get_or_create(&mut self, name: &str) -> usize {
        if let Some(i) = self.index.get(name) {
            return *i;
        }
        self.classes.push(ClassDef::new(name));
        let i = self.classes.len() - 1;
        self.index.insert(name.to_string(), i);
        i
    }

    fn class(&mut self, i: usize) -> &mut ClassDef {
        &mut self.classes[i]
    }

    // Walk intermediate segments creating/merging group classes; return the class that
    // owns the final segment.
    fn owner_for(&mut self, start: usize, path: &str) -> usize {
        let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return start;
        }
        let mut owner = start;
        for part in &parts[..parts.len() - 1] {
            let class_name = (self.naming.class)(part);
            let prop_name = (self.naming.prop)(part);
            let set = match self.class(owner).get(&prop_name) {
                None => true,
                Some(existing) => !existing.list && is_primitive(&existing.type_),
            };
            if set {
                let prop = PropDef {
                    name: prop_name.clone(),
                    type_: class_name.clone(),
                    list: false,
                };
                self.class(owner).set(prop);
            }
            owner = self.get_or_create(&class_name);
        }
        owner
    }
}

// Best-effort model: classes merge by name, collection props win over later
// field props, and conflicting paths collapse. Unbound fields never reach the model.
pub fn build_model_named(document: &ExportDocument, naming: &'static Naming) -> Vec<ClassDef> {
    let mut builder = ModelBuilder {
        classes: Vec::new(),
        index: HashMap::new(),
        naming,
    };

    let root = builder.get_or_create("ReportModel");
    builder.class(root).set(PropDef {
        name: (naming.prop)("reportName"),
        type_: "string".to_string(),
        list: false,
    });

    let repeats: Vec<(String, String)> = document
        .repeats
        .iter()
        .filter(|r| !r.collection_path.is_empty() && !r.alias.is_empty())
        .map(|r| (r.collection_path.clone(), r.alias.clone()))
        .collect();

    for (collection_path, alias) in &repeats {
        let item_class = (naming.class)(alias);
        let alias_prefixed = collection_path.starts_with(&format!("{alias}."));
        let rel_path = if alias_prefixed {
            &collection_path[alias.len() + 1..]
        } else {
            collection_path.as_str()
        };
        let start = if alias_prefixed {
            builder.get_or_create(&item_class)
        } else {
            root
        };
        let parts: Vec<&str> = rel_path.split('.').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let owner = builder.owner_for(start, rel_path);
        let list_name = (naming.prop)(parts[parts.len() - 1]);
        builder.class(owner).set(PropDef {
            name: list_name,
            type_: item_class,
            list: true,
        });
    }

    // Build the declarations from the exact field paths the templates emit
    // (resolved tree bindings), matching the catalog structurally by exact
    // `fields[].path` or `fields[].modelPath` equality. Exporters are
    // case-sensitive and never canonicalize authored bindings.
    for path in document.resolved_binding_paths() {
        let Some(field) = field_for_path(document, &path) else {
            continue;
        };
        if let Some((prefix, rest)) = split_first_row_path(&path) {
            let Some((collection_path, alias)) = repeats
                .iter()
                .find(|(collection, alias)| collection == prefix || alias == prefix)
            else {
                continue;
            };
            let item_class = (naming.class)(alias);
            if prefix != collection_path {
                // A root binding authored against the loop alias (`alias[0].x`)
                // needs the matching root list prop next to the collection
                // prop (Vue keys are verbatim; Razor pascal-cases both).
                let parts: Vec<&str> = prefix.split('.').filter(|p| !p.is_empty()).collect();
                if let Some(last) = parts.last() {
                    let owner = builder.owner_for(root, prefix);
                    builder.class(owner).set(PropDef {
                        name: (naming.prop)(last),
                        type_: item_class.clone(),
                        list: true,
                    });
                }
            }
            let leaf_name = rest.rsplit('.').next().unwrap_or(rest);
            if leaf_name.is_empty() {
                continue;
            }
            let leaf = PropDef {
                name: (naming.prop)(leaf_name),
                type_: cs_type(field.kind).to_string(),
                list: false,
            };
            let class_index = builder.get_or_create(&item_class);
            let owner = builder.owner_for(class_index, rest);
            if !builder.class(owner).has(&leaf.name) {
                builder.class(owner).set(leaf);
            }
            continue;
        }
        let head = path.split_once('.').map(|(head, _)| head);
        let owner_repeat = head.and_then(|head| {
            repeats
                .iter()
                .rev()
                .find(|(_, alias)| head == alias.as_str())
        });
        match owner_repeat {
            Some((_, alias)) => {
                let Some((_, rel)) = path.split_once('.') else {
                    continue;
                };
                if rel.is_empty() {
                    continue;
                }
                let leaf_name = rel.rsplit('.').next().unwrap_or(rel);
                if leaf_name.is_empty() {
                    continue;
                }
                let leaf = PropDef {
                    name: (naming.prop)(leaf_name),
                    type_: cs_type(field.kind).to_string(),
                    list: false,
                };
                let class_index = builder.get_or_create(&(naming.class)(alias));
                let owner = builder.owner_for(class_index, rel);
                if !builder.class(owner).has(&leaf.name) {
                    builder.class(owner).set(leaf);
                }
            }
            None => {
                let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
                if parts.is_empty() {
                    continue;
                }
                let leaf = PropDef {
                    name: (naming.prop)(parts[parts.len() - 1]),
                    type_: cs_type(field.kind).to_string(),
                    list: false,
                };
                let owner = builder.owner_for(root, &path);
                if !builder.class(owner).has(&leaf.name) {
                    builder.class(owner).set(leaf);
                }
            }
        }
    }

    builder.classes
}

/// The catalog field whose exact path (or exact declared model path) matches
/// a template binding. Formula catalog entries (`@Name`) are non-bindable and
/// never reach the model.
fn field_for_path<'a>(document: &'a ExportDocument, path: &str) -> Option<&'a ExportField> {
    let lookup = match split_first_row_path(path) {
        Some((prefix, rest)) => format!("{prefix}.{rest}"),
        None => path.to_string(),
    };
    if let Some(field) = document
        .fields
        .iter()
        .find(|field| !field.is_formula() && field.path == lookup)
    {
        return Some(field);
    }
    document
        .fields
        .iter()
        .find(|field| !field.is_formula() && field.model_path.as_deref() == Some(lookup.as_str()))
}

pub fn build_model(document: &ExportDocument) -> Vec<ClassDef> {
    build_model_named(document, &PASCAL_NAMING)
}

pub fn build_model_cs(document: &ExportDocument, namespace: &str) -> String {
    let mut lines: Vec<String> = vec![
        "using System.Collections.Generic;".to_string(),
        String::new(),
        format!("namespace {namespace};"),
        String::new(),
    ];
    // Totals (D014 / WP4): the host fills the engine-computed values keyed by
    // total id; the view reads `@Model.Totals["id"]`.
    let with_totals = document.has_totals;
    // Script bindings (D014 / WP5): the host fills the engine-computed script
    // values keyed by node id; the view reads `@Model.Expressions["nodeId"]`.
    let with_expressions = document.has_expressions;
    // Inline dynamic runs (PR2, docs/FORMAT.md §Runs): the host fills the
    // engine-resolved values keyed by `<textNodeId>#<runIndex>`; the view
    // reads `@Model.Runs["textId#2"]`.
    let with_runs = document.has_runs;
    // Visibility guards (D014 / WP7): the host fills the engine-computed
    // guards keyed by node id; the view reads `@Model.Visibilities["nodeId"]`.
    let with_visibilities = document.has_visibilities;
    // Group bands (D014 / WP8): the host fills the engine-computed per-row
    // booleans keyed by group id; the view reads
    // `@Model.GroupStarts["groupId"]` / `@Model.GroupEnds["groupId"]`.
    let with_groups = document.has_groups;
    // Row filters (D014 / WP11, docs/FORMAT.md §Filters): the host fills the
    // engine-computed record-selection booleans keyed by repeat id; the view
    // reads `@Model.Filters["repeatId"]`.
    let with_filters = document.has_filters;
    // Conditional styles (PR5, docs/FORMAT.md §Conditional styles): the host
    // fills the engine-computed CSS declarations keyed by node id; the view
    // reads `@(Model.StyleWhen["nodeId"])` inside the style attribute.
    let with_style_when = !document.style_when_nodes.is_empty();
    // Barcodes (D014 / WP10, docs/FORMAT.md §Barcode): the host fills the
    // runtime-encoded SVG markup keyed by node id; the view reads
    // `@Html.Raw(Model.Barcodes["nodeId"])`.
    let with_barcodes = document.has_barcodes;
    // Crosstabs (D014 / WP10, docs/FORMAT.md §Crosstab): the host fills the
    // runtime-aggregated table markup keyed by node id; the view reads
    // `@Html.Raw(Model.Crosstabs["nodeId"])`.
    let with_crosstabs = document.has_crosstabs;
    // Charts (D014 / WP10, docs/FORMAT.md §Chart): the host fills the
    // runtime-aggregated SVG markup keyed by node id; the view reads
    // `@Html.Raw(Model.Charts["nodeId"])`.
    let with_charts = document.has_charts;
    // CE3 visual kinds (D018, docs/FORMAT.md §Gauge/§Sparkline/§Map): the host
    // fills the runtime SVG markup keyed by node id.
    let with_gauges = document.has_gauges;
    let with_sparklines = document.has_sparklines;
    let with_maps = document.has_maps;
    for (index, cls) in build_model(document).into_iter().enumerate() {
        lines.push(format!("public class {}", cls.name));
        lines.push("{".to_string());
        if index == 0 && with_totals {
            lines.push(
                "    public Dictionary<string, decimal> Totals { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_expressions {
            lines.push(
                "    public Dictionary<string, object> Expressions { get; set; } = new();"
                    .to_string(),
            );
        }
        if index == 0 && with_runs {
            lines.push(
                "    public Dictionary<string, object> Runs { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_visibilities {
            lines.push(
                "    public Dictionary<string, bool> Visibilities { get; set; } = new();"
                    .to_string(),
            );
        }
        if index == 0 && with_groups {
            lines.push(
                "    public Dictionary<string, bool> GroupStarts { get; set; } = new();"
                    .to_string(),
            );
            lines.push(
                "    public Dictionary<string, bool> GroupEnds { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_filters {
            lines.push(
                "    public Dictionary<string, bool> Filters { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_style_when {
            lines.push(
                "    public Dictionary<string, string> StyleWhen { get; set; } = new();"
                    .to_string(),
            );
        }
        if index == 0 && with_barcodes {
            lines.push(
                "    public Dictionary<string, string> Barcodes { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_crosstabs {
            lines.push(
                "    public Dictionary<string, string> Crosstabs { get; set; } = new();"
                    .to_string(),
            );
        }
        if index == 0 && with_charts {
            lines.push(
                "    public Dictionary<string, string> Charts { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_gauges {
            lines.push(
                "    public Dictionary<string, string> Gauges { get; set; } = new();".to_string(),
            );
        }
        if index == 0 && with_sparklines {
            lines.push(
                "    public Dictionary<string, string> Sparklines { get; set; } = new();"
                    .to_string(),
            );
        }
        if index == 0 && with_maps {
            lines.push(
                "    public Dictionary<string, string> Maps { get; set; } = new();".to_string(),
            );
        }
        for prop in cls.props() {
            let type_ = if prop.list {
                format!("List<{}>", prop.type_)
            } else {
                prop.type_.clone()
            };
            let init = if prop.list || !is_primitive(&prop.type_) {
                " = new();"
            } else if prop.type_ == "string" {
                " = string.Empty;"
            } else {
                ""
            };
            lines.push(format!(
                "    public {type_} {name} {{ get; set; }}{init}",
                name = prop.name
            ));
        }
        lines.push("}".to_string());
        lines.push(String::new());
    }
    lines.join("\n")
}
