//! A representative XML document → [`DataModel`].
//!
//! Conventions (`docs/formats/data-model.md` §XML sample):
//!
//! - attributes become `@name` children, element text becomes a `#text` leaf;
//! - an element with only text is a leaf; text plus attributes is an object
//!   with `#text` and the `@name` children;
//! - repeated sibling elements become one `array` whose item is the merged
//!   shape of the siblings;
//! - an empty element has no evidence and becomes the explicit `mixed` leaf;
//! - an element with both text and child elements is mixed content: an error.
//!
//! Namespaces are stripped (local names), so two same-named siblings in
//! different namespaces merge into one array; document that in the source.

use roxmltree::{Document, Node};
use rpt_core::v2::{DataModel, MODEL_MAX_DEPTH, MODEL_VERSION, ModelKind, ModelNode};

use crate::error::{ModelError, ModelResult, depth_error};
use crate::merge::{Shape, merge_shapes};
use crate::model::{array, ensure_name, leaf, object};
use crate::scalar::infer_kind;

/// Parses one XML document into a model named after its root element.
pub fn parse(text: &str) -> ModelResult<DataModel> {
    let doc =
        Document::parse(text).map_err(|err| ModelError::new("xml.syntax", "", format!("{err}")))?;
    let root = doc
        .root()
        .children()
        .find(Node::is_element)
        .ok_or_else(|| ModelError::new("xml.root", "", "the document has no root element"))?;
    let name = root.tag_name().name();
    let path = format!("/{name}");
    ensure_name(name, "xml.name", &path)?;
    let node = element_node(root, &path, 1)?;
    Ok(DataModel {
        version: MODEL_VERSION,
        root: node,
    })
}

fn element_node(element: Node<'_, '_>, path: &str, depth: usize) -> ModelResult<ModelNode> {
    if depth > MODEL_MAX_DEPTH {
        return Err(depth_error(path));
    }
    let name = element.tag_name().name();
    ensure_name(name, "xml.name", path)?;

    let mut attributes = Vec::new();
    for attribute in element.attributes() {
        let attribute_name = format!("@{}", attribute.name());
        let attribute_path = format!("{path}/@{}", attribute.name());
        ensure_name(&attribute_name, "xml.attributeName", &attribute_path)?;
        attributes.push(leaf(
            &attribute_name,
            infer_kind(attribute.value()),
            None,
            None,
            false,
            Some(attribute_path),
        ));
    }

    let mut text: Option<String> = None;
    let mut groups: Vec<(String, Vec<Node<'_, '_>>)> = Vec::new();
    let mut has_elements = false;
    for child in element.children() {
        if child.is_text() {
            let value = child.text().unwrap_or("").trim();
            if value.is_empty() {
                continue;
            }
            if has_elements {
                return Err(mixed_content(path));
            }
            match &mut text {
                Some(existing) => existing.push_str(value),
                None => text = Some(value.to_string()),
            }
        } else if child.is_element() {
            has_elements = true;
            if text.is_some() {
                return Err(mixed_content(path));
            }
            let child_name = child.tag_name().name();
            match groups.iter_mut().find(|(name, _)| name == child_name) {
                Some((_, nodes)) => nodes.push(child),
                None => groups.push((child_name.to_string(), vec![child])),
            }
        }
    }

    if !has_elements && attributes.is_empty() {
        return Ok(match text {
            Some(value) => leaf(
                name,
                infer_kind(&value),
                None,
                None,
                false,
                Some(path.to_string()),
            ),
            None => leaf(
                name,
                ModelKind::Mixed,
                None,
                None,
                true,
                Some(path.to_string()),
            ),
        });
    }

    let mut children = attributes;
    if let Some(value) = &text {
        children.push(leaf(
            "#text",
            infer_kind(value),
            None,
            None,
            false,
            Some(format!("{path}/#text")),
        ));
    }
    for (child_name, nodes) in groups {
        let group_path = format!("{path}/{child_name}");
        let node = if nodes.len() == 1 {
            element_node(nodes[0], &group_path, depth + 1)?
        } else {
            let shapes = nodes
                .iter()
                .map(|node| element_node(*node, &group_path, depth + 1))
                .collect::<ModelResult<Vec<ModelNode>>>()?
                .into_iter()
                .map(Shape::Node)
                .collect();
            array(
                &child_name,
                merge_shapes(&child_name, shapes),
                None,
                None,
                Some(group_path),
            )
        };
        children.push(node);
    }

    check_duplicates(&children, path)?;
    Ok(object(name, children, None, None, Some(path.to_string())))
}

fn mixed_content(path: &str) -> ModelError {
    ModelError::new(
        "xml.mixedContent",
        path,
        "the element has both text and child elements; mixed content has no single model shape",
    )
}

fn check_duplicates(children: &[ModelNode], path: &str) -> ModelResult<()> {
    let mut seen = std::collections::HashSet::new();
    for child in children {
        if !seen.insert(child.name.as_str()) {
            return Err(ModelError::new(
                "xml.duplicateName",
                path,
                format!(
                    "duplicate child {:?}; namespaces are stripped, so same-named \
                     siblings must carry the same shape",
                    child.name
                ),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    const ORDER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<order currency="EUR">
  <id>1001</id>
  <created>2026-01-31</created>
  <customer>
    <name>Ada</name>
  </customer>
  <lines>
    <line sku="A-1"><qty>2</qty></line>
    <line sku="B-2"><qty>1</qty></line>
  </lines>
</order>"#;

    #[test]
    fn attributes_text_and_repeated_siblings_map_to_nodes() {
        let model = parse(ORDER).expect("sample parses");
        assert_eq!(model.root.name, "order");
        assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
        assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
        let lines = child(&model.root, "lines");
        assert_eq!(lines.kind, ModelKind::Object);
        let line = child(lines, "line");
        assert_eq!(line.kind, ModelKind::Array);
        let item = line.item.as_deref().expect("item");
        assert_eq!(item.name, "line");
        assert_eq!(child(item, "@sku").kind, ModelKind::String);
        assert_eq!(child(item, "qty").kind, ModelKind::Number);
    }

    #[test]
    fn text_and_attributes_are_simple_content() {
        let model = parse(r#"<price currency="EUR">9.50</price>"#).expect("sample parses");
        assert_eq!(model.root.kind, ModelKind::Object);
        assert_eq!(child(&model.root, "#text").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
    }

    #[test]
    fn empty_elements_are_mixed_and_mixed_content_fails() {
        let empty = parse("<order><flag/></order>").expect("sample parses");
        let flag = child(&empty.root, "flag");
        assert_eq!(flag.kind, ModelKind::Mixed);
        assert_eq!(flag.nullable, Some(true));

        let mixed = parse("<order>text<id>1</id></order>").expect_err("mixed content");
        assert_eq!(mixed.code, "xml.mixedContent");
    }

    #[test]
    fn repeated_siblings_merge_missing_children_as_nullable() {
        let model = parse(
            r#"<order>
                <line><sku>A-1</sku><note>x</note></line>
                <line><sku>B-2</sku></line>
            </order>"#,
        )
        .expect("sample parses");
        let line = child(&model.root, "line");
        assert_eq!(line.kind, ModelKind::Array);
        let item = line.item.as_deref().expect("item");
        assert_eq!(child(item, "note").nullable, Some(true));
    }
}
