//! Shape merging for sample inference (JSON sample, XML sample).
//!
//! A repeated element or an array row is evidence about one shape. Merging is
//! deterministic: union of keys in first-seen order, keys missing from some
//! rows become nullable, `date` folds into `string`, and incompatible kinds
//! become the explicit `mixed` (never a guess).

use std::collections::HashMap;

use rpt_core::v2::{ModelKind, ModelNode};

use crate::model::{array, leaf, object};

/// One observation: a value that carries no shape (`null`) is
/// [`Shape::Unknown`]; an array with no rows is [`Shape::EmptyArray`] (the
/// array shape is evidence, its item is not). Both contribute nothing to the
/// merge of the observations that do carry a shape.
pub(crate) enum Shape {
    Unknown,
    EmptyArray,
    Node(ModelNode),
}

/// Merges observations into one named node.
pub(crate) fn merge_shapes(name: &str, shapes: Vec<Shape>) -> ModelNode {
    let mut nodes: Vec<ModelNode> = Vec::new();
    let mut empty_arrays = 0usize;
    for shape in shapes {
        match shape {
            Shape::Unknown => {}
            Shape::EmptyArray => empty_arrays += 1,
            Shape::Node(node) => nodes.push(node),
        }
    }
    if nodes.is_empty() {
        return if empty_arrays > 0 {
            array(
                name,
                leaf("item", ModelKind::Mixed, None, None, true, None),
                None,
                None,
                None,
            )
        } else {
            leaf(name, ModelKind::Mixed, None, None, true, None)
        };
    }
    // An empty array does not erase the item shape another row provides; it
    // only matters when the observations disagree on being an array at all.
    if empty_arrays > 0 && !nodes.iter().all(|node| node.kind == ModelKind::Array) {
        for _ in 0..empty_arrays {
            nodes.push(array(
                "item",
                leaf("item", ModelKind::Mixed, None, None, true, None),
                None,
                None,
                None,
            ));
        }
    }
    match nodes.len() {
        1 => {
            let mut node = nodes.pop().expect("one node");
            node.name = name.to_string();
            node
        }
        _ => merge_nodes(name, nodes),
    }
}

/// `true` for the item of an empty array (materialized as `mixed` + nullable
/// with no provenance): the array shape is known, the item shape is not.
fn is_unknown_item(node: &ModelNode) -> bool {
    node.kind == ModelKind::Mixed && node.nullable == Some(true) && node.source_path.is_none()
}

fn merge_nodes(name: &str, nodes: Vec<ModelNode>) -> ModelNode {
    let label = nodes.iter().find_map(|node| node.label.clone());
    let description = nodes.iter().find_map(|node| node.description.clone());
    let source_path = nodes.iter().find_map(|node| node.source_path.clone());
    let nullable = nodes.iter().any(|node| node.nullable == Some(true));

    let mut kinds: Vec<ModelKind> = Vec::new();
    for node in &nodes {
        if !kinds.contains(&node.kind) {
            kinds.push(node.kind);
        }
    }
    if kinds
        .iter()
        .all(|kind| matches!(kind, ModelKind::Date | ModelKind::String))
        && kinds.contains(&ModelKind::String)
    {
        return leaf(
            name,
            ModelKind::String,
            label,
            description,
            nullable,
            source_path,
        );
    }

    match kinds.as_slice() {
        [ModelKind::Object] => {
            let total = nodes.len();
            let mut order: Vec<String> = Vec::new();
            let mut groups: HashMap<String, Vec<ModelNode>> = HashMap::new();
            for node in &nodes {
                for child in node.children.iter().flatten() {
                    if !groups.contains_key(&child.name) {
                        order.push(child.name.clone());
                    }
                    groups
                        .entry(child.name.clone())
                        .or_default()
                        .push(child.clone());
                }
            }
            let mut children = Vec::new();
            for key in order {
                let group = groups.remove(&key).expect("grouped by name");
                let missing = group.len() < total;
                let mut merged = merge_shapes(&key, group.into_iter().map(Shape::Node).collect());
                if missing && merged.kind.is_leaf() {
                    merged.nullable = Some(true);
                }
                children.push(merged);
            }
            object(name, children, label, description, source_path)
        }
        [ModelKind::Array] => {
            let items: Vec<Shape> = nodes
                .iter()
                .filter_map(|node| node.item.as_deref().cloned())
                .map(|item| {
                    // An empty array materializes as a provenance-free `mixed`
                    // nullable item; it is an absence of evidence, not a shape.
                    if is_unknown_item(&item) {
                        Shape::Unknown
                    } else {
                        Shape::Node(item)
                    }
                })
                .collect();
            let item = merge_shapes("item", items);
            array(name, item, label, description, source_path)
        }
        [kind] => leaf(name, *kind, label, description, nullable, source_path),
        _ => leaf(
            name,
            ModelKind::Mixed,
            label,
            description,
            nullable,
            source_path,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf_node(name: &str, kind: ModelKind, nullable: bool) -> Shape {
        Shape::Node(leaf(name, kind, None, None, nullable, None))
    }

    #[test]
    fn unknown_observations_do_not_constrain_the_shape() {
        let object_shape = Shape::Node(object(
            "x",
            vec![leaf("a", ModelKind::String, None, None, false, None)],
            None,
            None,
            None,
        ));
        let merged = merge_shapes("x", vec![Shape::Unknown, object_shape]);
        assert_eq!(merged.kind, ModelKind::Object);
        let empty = merge_shapes("x", vec![Shape::Unknown]);
        assert_eq!(empty.kind, ModelKind::Mixed);
        assert_eq!(empty.nullable, Some(true));
    }

    #[test]
    fn conflicting_kinds_are_mixed() {
        let merged = merge_shapes(
            "x",
            vec![
                leaf_node("x", ModelKind::Number, false),
                leaf_node("x", ModelKind::String, false),
            ],
        );
        assert_eq!(merged.kind, ModelKind::Mixed);
    }

    #[test]
    fn dates_fold_into_strings() {
        let merged = merge_shapes(
            "x",
            vec![
                leaf_node("x", ModelKind::Date, false),
                leaf_node("x", ModelKind::String, false),
            ],
        );
        assert_eq!(merged.kind, ModelKind::String);
    }

    #[test]
    fn an_empty_array_keeps_the_item_shape_of_other_rows() {
        let non_empty = Shape::Node(array(
            "lines",
            object(
                "item",
                vec![leaf("sku", ModelKind::String, None, None, false, None)],
                None,
                None,
                None,
            ),
            None,
            None,
            None,
        ));
        let merged = merge_shapes("lines", vec![Shape::EmptyArray, non_empty]);
        assert_eq!(merged.kind, ModelKind::Array);
        let item = merged.item.as_deref().expect("item");
        assert_eq!(item.kind, ModelKind::Object);
        assert_eq!(item.children.as_ref().expect("children")[0].name, "sku");

        let empty = merge_shapes("lines", vec![Shape::EmptyArray]);
        assert_eq!(empty.kind, ModelKind::Array);
        assert_eq!(empty.item.as_deref().expect("item").kind, ModelKind::Mixed);
    }

    #[test]
    fn missing_keys_become_nullable_leaves() {
        let first = Shape::Node(object(
            "row",
            vec![
                leaf("a", ModelKind::String, None, None, false, None),
                leaf("b", ModelKind::Number, None, None, false, None),
            ],
            None,
            None,
            None,
        ));
        let second = Shape::Node(object(
            "row",
            vec![leaf("a", ModelKind::String, None, None, false, None)],
            None,
            None,
            None,
        ));
        let merged = merge_shapes("row", vec![first, second]);
        let children = merged.children.expect("object children");
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].nullable, None);
        assert_eq!(children[1].nullable, Some(true));
    }
}
