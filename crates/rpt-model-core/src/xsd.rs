//! XML Schema (XSD) subset → [`DataModel`].
//!
//! Supported: global elements, named and inline `complexType`/`simpleType`,
//! `sequence`/`all`, `element` (including `ref`), `attribute`,
//! `complexContent`/`extension`, `simpleContent`/`extension`, and
//! `minOccurs`/`maxOccurs` (a repeated element becomes an array). Built-in
//! simple types map to the closed model kinds; namespaces are stripped (local
//! names only, documented in `docs/formats/data-model.md` §XSD).
//!
//! `xs:any`, `xs:group`, `xs:anyAttribute`, `xs:list`, `xs:union`,
//! complex-content restriction and mixed content are rejected with a
//! structured error — never flattened into a guessed shape. The one supported
//! `xs:choice` is the typed-DataSet table set (`maxOccurs` > 1 over single
//! elements): every branch is an array, exactly as the instance may repeat it.
//! Identity constraints (`xs:unique`, `xs:key`, `xs:keyref`) carry no shape
//! and are ignored.

use std::collections::{HashMap, HashSet};

use roxmltree::{Document, Node};
use rpt_core::v2::{DataModel, MODEL_MAX_DEPTH, MODEL_VERSION, ModelKind, ModelNode};

use crate::error::{ModelError, ModelResult, depth_error};
use crate::model::{array, ensure_name, leaf, object};

/// The XML Schema namespace (built-in type resolution).
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema";

/// Parses one XSD document into a model.
///
/// One global element becomes the model root (its element name). Several
/// global elements are the typed-DataSet case: the root is the object
/// `dataset` and every element becomes an array of its row shape.
pub fn parse(text: &str) -> ModelResult<DataModel> {
    let doc =
        Document::parse(text).map_err(|err| ModelError::new("xsd.syntax", "", format!("{err}")))?;
    let root = doc
        .root()
        .children()
        .find(Node::is_element)
        .ok_or_else(|| ModelError::new("xsd.root", "", "the document has no root element"))?;
    if root.tag_name().name() != "schema" {
        return Err(ModelError::new(
            "xsd.root",
            "/",
            format!(
                "the root element is {:?}, not xs:schema",
                root.tag_name().name()
            ),
        ));
    }
    Schema::new(root).build()
}

struct Schema<'doc, 'input> {
    complex_types: HashMap<String, Node<'doc, 'input>>,
    simple_types: HashMap<String, Node<'doc, 'input>>,
    elements: HashMap<String, Node<'doc, 'input>>,
    globals: Vec<Node<'doc, 'input>>,
}

impl<'doc, 'input> Schema<'doc, 'input> {
    fn new(root: Node<'doc, 'input>) -> Self {
        let mut complex_types = HashMap::new();
        let mut simple_types = HashMap::new();
        let mut elements = HashMap::new();
        let mut globals = Vec::new();
        for child in root.children().filter(Node::is_element) {
            let Some(name) = child.attribute("name") else {
                continue;
            };
            match child.tag_name().name() {
                "complexType" => {
                    complex_types.insert(name.to_string(), child);
                }
                "simpleType" => {
                    simple_types.insert(name.to_string(), child);
                }
                "element" => {
                    elements.insert(name.to_string(), child);
                    globals.push(child);
                }
                _ => {}
            }
        }
        Self {
            complex_types,
            simple_types,
            elements,
            globals,
        }
    }

    fn build(&self) -> ModelResult<DataModel> {
        match self.globals.len() {
            0 => Err(ModelError::new(
                "xsd.root",
                "/schema",
                "the schema declares no global element",
            )),
            1 => {
                let element = self.globals[0];
                let path = element_path("/schema", element, 0);
                let root = self.element_shape(element, &path, 1)?.ok_or_else(|| {
                    ModelError::new(
                        "xsd.root",
                        &path,
                        "the only global element is prohibited (maxOccurs = 0)",
                    )
                })?;
                Ok(DataModel {
                    version: MODEL_VERSION,
                    root,
                })
            }
            _ => {
                let mut children = Vec::new();
                let mut seen = HashSet::new();
                for (index, element) in self.globals.iter().enumerate() {
                    let path = element_path("/schema", *element, index);
                    let name = self.element_name(*element, &path)?;
                    if !seen.insert(name.clone()) {
                        return Err(ModelError::new(
                            "xsd.duplicateElement",
                            &path,
                            format!("duplicate global element {name:?}"),
                        ));
                    }
                    let base = self.element_base(*element, &path, 3)?;
                    children.push(array(&name, base, None, None, Some(path)));
                }
                Ok(DataModel {
                    version: MODEL_VERSION,
                    root: object("dataset", children, None, None, Some("/schema".to_string())),
                })
            }
        }
    }

    /// One element occurrence, wrapped in an array when it repeats.
    fn element_shape(
        &self,
        element: Node<'doc, 'input>,
        path: &str,
        depth: usize,
    ) -> ModelResult<Option<ModelNode>> {
        if depth > MODEL_MAX_DEPTH {
            return Err(depth_error(path));
        }
        let (min_occurs, max_occurs) = occurs(element, path)?;
        if max_occurs == Some(0) {
            return Ok(None);
        }
        let repeated = max_occurs.is_none_or(|max| max > 1);
        let name = self.element_name(element, path)?;
        let base_depth = if repeated { depth + 1 } else { depth };
        let mut base = self.element_base(element, path, base_depth)?;
        if (min_occurs == 0 || element.attribute("nillable") == Some("true")) && base.kind.is_leaf()
        {
            base.nullable = Some(true);
        }
        if repeated {
            Ok(Some(array(&name, base, None, None, Some(path.to_string()))))
        } else {
            Ok(Some(base))
        }
    }

    /// The element's own shape, without the occurrence wrapper.
    fn element_base(
        &self,
        element: Node<'doc, 'input>,
        path: &str,
        depth: usize,
    ) -> ModelResult<ModelNode> {
        if depth > MODEL_MAX_DEPTH {
            return Err(depth_error(path));
        }
        let name = self.element_name(element, path)?;
        let target = match element.attribute("ref") {
            Some(reference) => {
                let local = local_name(reference);
                *self.elements.get(local).ok_or_else(|| {
                    ModelError::new(
                        "xsd.unknownElement",
                        path,
                        format!("element ref {reference:?} does not resolve"),
                    )
                })?
            }
            None => element,
        };
        if let Some(type_name) = target.attribute("type") {
            return self.named_type(target, type_name, &name, path, depth);
        }
        let mut complex = None;
        let mut simple = None;
        for child in target.children().filter(Node::is_element) {
            let tag = child.tag_name().name();
            match tag {
                "annotation" => {}
                "complexType" => complex = Some(child),
                "simpleType" => simple = Some(child),
                // Identity constraints on the element declaration (typed
                // DataSet primary keys) carry no shape.
                "unique" | "key" | "keyref" => {}
                other => return Err(unsupported(other, &format!("{path}/{other}"))),
            }
        }
        match (complex, simple) {
            (Some(complex), None) => {
                self.complex_type(complex, &name, &format!("{path}/complexType"), depth)
            }
            (None, Some(simple)) => {
                let kind = self.simple_type(simple, &format!("{path}/simpleType"), depth)?;
                Ok(leaf(&name, kind, None, None, false, Some(path.to_string())))
            }
            (Some(_), Some(_)) => Err(ModelError::new(
                "xsd.invalid",
                path,
                "an element cannot carry both a complexType and a simpleType",
            )),
            (None, None) => Err(ModelError::new(
                "xsd.anyType",
                path,
                "the element declares no type; xs:anyType has no representable shape",
            )),
        }
    }

    fn complex_type(
        &self,
        complex: Node<'doc, 'input>,
        name: &str,
        path: &str,
        depth: usize,
    ) -> ModelResult<ModelNode> {
        if depth > MODEL_MAX_DEPTH {
            return Err(depth_error(path));
        }
        if complex.attribute("mixed") == Some("true") {
            return Err(ModelError::new(
                "xsd.mixedContent",
                path,
                "a complex type with mixed content has no single model shape",
            ));
        }
        let mut elements = Vec::new();
        let mut attributes = Vec::new();
        let mut text: Option<ModelNode> = None;
        let mut content_seen = false;
        for child in complex.children().filter(Node::is_element) {
            let tag = child.tag_name().name();
            let child_path = format!("{path}/{tag}");
            match tag {
                "annotation" => {}
                "sequence" | "all" => {
                    if content_seen {
                        return Err(ModelError::new(
                            "xsd.unsupportedContent",
                            &child_path,
                            "multiple content models are not supported",
                        ));
                    }
                    content_seen = true;
                    self.particles(child, &child_path, depth + 1, &mut elements)?;
                }
                "choice" => {
                    if content_seen {
                        return Err(ModelError::new(
                            "xsd.unsupportedContent",
                            &child_path,
                            "multiple content models are not supported",
                        ));
                    }
                    content_seen = true;
                    self.choice_particles(child, &child_path, depth + 1, &mut elements)?;
                }
                "group" => return Err(group(&child_path)),
                // Identity constraints (primary keys, unique and foreign-key
                // pairs) describe allowed instances, not the shape: the model
                // carries no constraint vocabulary, so they are ignored like
                // annotations. Their selector/field subtrees never apply.
                "unique" | "key" | "keyref" => {}
                "attribute" => {
                    if let Some(attribute) =
                        self.attribute_node(child, &attribute_path(path, child), depth + 1)?
                    {
                        attributes.push(attribute);
                    }
                }
                "attributeGroup" => return Err(attribute_group(&child_path)),
                "anyAttribute" => return Err(any_attribute(&child_path)),
                "complexContent" => {
                    if content_seen {
                        return Err(ModelError::new(
                            "xsd.unsupportedContent",
                            &child_path,
                            "multiple content models are not supported",
                        ));
                    }
                    content_seen = true;
                    self.complex_content(
                        child,
                        &child_path,
                        depth,
                        &mut elements,
                        &mut attributes,
                    )?;
                }
                "simpleContent" => {
                    let (node, mut inline_attributes) =
                        self.simple_content(child, &child_path, depth + 1)?;
                    text = Some(node);
                    attributes.append(&mut inline_attributes);
                }
                other => return Err(unsupported(other, &child_path)),
            }
        }
        let mut children = attributes;
        if let Some(text) = text {
            children.push(text);
        }
        children.extend(elements);
        if children.is_empty() {
            return Err(ModelError::new(
                "xsd.emptyComplexType",
                path,
                "a complex type with no elements, attributes or text has no representable shape",
            ));
        }
        check_duplicates(&children, path)?;
        Ok(object(name, children, None, None, Some(path.to_string())))
    }

    fn particles(
        &self,
        model: Node<'doc, 'input>,
        path: &str,
        depth: usize,
        out: &mut Vec<ModelNode>,
    ) -> ModelResult<()> {
        for (index, child) in model.children().filter(Node::is_element).enumerate() {
            let tag = child.tag_name().name();
            let child_path = if tag == "element" {
                element_path(path, child, index)
            } else {
                format!("{path}/{tag}")
            };
            match tag {
                "annotation" => {}
                "element" => {
                    if let Some(node) = self.element_shape(child, &child_path, depth)? {
                        out.push(node);
                    }
                }
                "any" => {
                    return Err(ModelError::new(
                        "xsd.any",
                        &child_path,
                        "xs:any admits arbitrary elements and has no representable shape",
                    ));
                }
                "sequence" | "all" => self.particles(child, &child_path, depth, out)?,
                "choice" => self.choice_particles(child, &child_path, depth, out)?,
                "group" => return Err(group(&child_path)),
                other => return Err(unsupported(other, &child_path)),
            }
        }
        Ok(())
    }

    /// The typed-DataSet content model: a repeated `xs:choice` whose branches
    /// are single elements (`<xs:choice minOccurs="0" maxOccurs="unbounded">`
    /// over the table elements). Each branch may occur zero or more times, so
    /// lowering it to an array is exact — row order is not part of the model.
    /// Any other choice keeps the typed error: a non-repeated choice selects
    /// between shapes and a grouped branch loses the correlation between its
    /// elements.
    fn choice_particles(
        &self,
        model: Node<'doc, 'input>,
        path: &str,
        depth: usize,
        out: &mut Vec<ModelNode>,
    ) -> ModelResult<()> {
        let (_, max_occurs) = occurs(model, path)?;
        if !max_occurs.is_none_or(|max| max > 1) {
            return Err(choice(path));
        }
        for (index, child) in model.children().filter(Node::is_element).enumerate() {
            let tag = child.tag_name().name();
            let child_path = if tag == "element" {
                element_path(path, child, index)
            } else {
                format!("{path}/{tag}")
            };
            match tag {
                "annotation" => {}
                "element" => {
                    let name = self.element_name(child, &child_path)?;
                    let base = self.element_base(child, &child_path, depth + 1)?;
                    out.push(array(&name, base, None, None, Some(child_path)));
                }
                "sequence" | "all" => {
                    return Err(ModelError::new(
                        "xsd.choice",
                        &child_path,
                        "a repeated choice branch must be a single element; a grouped branch loses the correlation between its elements",
                    ));
                }
                "choice" => return Err(choice(&child_path)),
                "group" => return Err(group(&child_path)),
                "any" => {
                    return Err(ModelError::new(
                        "xsd.any",
                        &child_path,
                        "xs:any admits arbitrary elements and has no representable shape",
                    ));
                }
                other => return Err(unsupported(other, &child_path)),
            }
        }
        Ok(())
    }

    fn complex_content(
        &self,
        content: Node<'doc, 'input>,
        path: &str,
        depth: usize,
        elements: &mut Vec<ModelNode>,
        attributes: &mut Vec<ModelNode>,
    ) -> ModelResult<()> {
        for child in content.children().filter(Node::is_element) {
            let tag = child.tag_name().name();
            let child_path = format!("{path}/{tag}");
            match tag {
                "annotation" => {}
                "extension" => {
                    let base = child.attribute("base").ok_or_else(|| {
                        ModelError::new("xsd.invalid", &child_path, "xs:extension requires a base")
                    })?;
                    let base_node = self.named_type(child, base, "base", &child_path, depth)?;
                    let Some(base_children) = base_node.children else {
                        return Err(ModelError::new(
                            "xsd.invalid",
                            &child_path,
                            "xs:complexContent extension needs a complex-type base",
                        ));
                    };
                    elements.extend(base_children);
                    for inner in child.children().filter(Node::is_element) {
                        let inner_tag = inner.tag_name().name();
                        let inner_path = format!("{child_path}/{inner_tag}");
                        match inner_tag {
                            "annotation" => {}
                            "sequence" | "all" => {
                                self.particles(inner, &inner_path, depth + 1, elements)?;
                            }
                            "choice" => {
                                self.choice_particles(inner, &inner_path, depth + 1, elements)?;
                            }
                            "group" => return Err(group(&inner_path)),
                            "attribute" => {
                                if let Some(attribute) = self.attribute_node(
                                    inner,
                                    &attribute_path(&child_path, inner),
                                    depth + 1,
                                )? {
                                    attributes.push(attribute);
                                }
                            }
                            "attributeGroup" => return Err(attribute_group(&inner_path)),
                            "anyAttribute" => return Err(any_attribute(&inner_path)),
                            other => return Err(unsupported(other, &inner_path)),
                        }
                    }
                }
                "restriction" => {
                    return Err(ModelError::new(
                        "xsd.restriction",
                        &child_path,
                        "complex-content restrictions are not supported",
                    ));
                }
                other => return Err(unsupported(other, &child_path)),
            }
        }
        Ok(())
    }

    fn simple_content(
        &self,
        content: Node<'doc, 'input>,
        path: &str,
        depth: usize,
    ) -> ModelResult<(ModelNode, Vec<ModelNode>)> {
        for child in content.children().filter(Node::is_element) {
            let tag = child.tag_name().name();
            let child_path = format!("{path}/{tag}");
            match tag {
                "annotation" => {}
                "extension" => {
                    let base = child.attribute("base").ok_or_else(|| {
                        ModelError::new("xsd.invalid", &child_path, "xs:extension requires a base")
                    })?;
                    let kind = self.simple_kind(child, base, &child_path, depth)?;
                    let text = leaf("#text", kind, None, None, false, Some(child_path.clone()));
                    let mut attributes = Vec::new();
                    for inner in child.children().filter(Node::is_element) {
                        let inner_tag = inner.tag_name().name();
                        let inner_path = format!("{child_path}/{inner_tag}");
                        match inner_tag {
                            "annotation" => {}
                            "attribute" => {
                                if let Some(attribute) = self.attribute_node(
                                    inner,
                                    &attribute_path(&child_path, inner),
                                    depth,
                                )? {
                                    attributes.push(attribute);
                                }
                            }
                            "attributeGroup" => return Err(attribute_group(&inner_path)),
                            "anyAttribute" => return Err(any_attribute(&inner_path)),
                            other => return Err(unsupported(other, &inner_path)),
                        }
                    }
                    return Ok((text, attributes));
                }
                "restriction" => {
                    return Err(ModelError::new(
                        "xsd.restriction",
                        &child_path,
                        "simple-content restrictions are not supported",
                    ));
                }
                other => return Err(unsupported(other, &child_path)),
            }
        }
        Err(ModelError::new(
            "xsd.invalid",
            path,
            "xs:simpleContent needs an extension",
        ))
    }

    fn attribute_node(
        &self,
        attribute: Node<'doc, 'input>,
        path: &str,
        depth: usize,
    ) -> ModelResult<Option<ModelNode>> {
        let usage = attribute.attribute("use").unwrap_or("optional");
        if usage == "prohibited" {
            return Ok(None);
        }
        let name = attribute
            .attribute("name")
            .ok_or_else(|| ModelError::new("xsd.name", path, "an attribute needs a name"))?;
        let node_name = format!("@{name}");
        ensure_name(&node_name, "xsd.name", path)?;
        let kind = match attribute.attribute("type") {
            Some(type_name) => self.simple_kind(attribute, type_name, path, depth)?,
            None => match attribute
                .children()
                .find(|child| child.is_element() && child.tag_name().name() == "simpleType")
            {
                Some(inline) => self.simple_type(inline, path, depth)?,
                // XSD's default is xs:anySimpleType; a string is the documented
                // default for an untyped attribute.
                None => ModelKind::String,
            },
        };
        Ok(Some(leaf(
            &node_name,
            kind,
            None,
            None,
            usage != "required",
            Some(path.to_string()),
        )))
    }

    fn named_type(
        &self,
        context: Node<'doc, 'input>,
        type_name: &str,
        node_name: &str,
        path: &str,
        depth: usize,
    ) -> ModelResult<ModelNode> {
        let local = local_name(type_name);
        if is_builtin_namespace(context, type_name) {
            let kind = builtin_kind(local).ok_or_else(|| unknown_type(type_name, path))?;
            return Ok(leaf(
                node_name,
                kind,
                None,
                None,
                false,
                Some(path.to_string()),
            ));
        }
        if let Some(complex) = self.complex_types.get(local) {
            return self.complex_type(
                *complex,
                node_name,
                &named_type_path("complexType", local),
                depth,
            );
        }
        if let Some(simple) = self.simple_types.get(local) {
            let kind = self.simple_type(*simple, &named_type_path("simpleType", local), depth)?;
            return Ok(leaf(
                node_name,
                kind,
                None,
                None,
                false,
                Some(path.to_string()),
            ));
        }
        if let Some(kind) = builtin_kind(local) {
            return Ok(leaf(
                node_name,
                kind,
                None,
                None,
                false,
                Some(path.to_string()),
            ));
        }
        Err(unknown_type(type_name, path))
    }

    fn simple_kind(
        &self,
        context: Node<'doc, 'input>,
        type_name: &str,
        path: &str,
        depth: usize,
    ) -> ModelResult<ModelKind> {
        let local = local_name(type_name);
        if is_builtin_namespace(context, type_name) {
            return builtin_kind(local).ok_or_else(|| unknown_type(type_name, path));
        }
        if let Some(simple) = self.simple_types.get(local) {
            return self.simple_type(*simple, &named_type_path("simpleType", local), depth);
        }
        if let Some(kind) = builtin_kind(local) {
            return Ok(kind);
        }
        Err(unknown_type(type_name, path))
    }

    fn simple_type(
        &self,
        simple: Node<'doc, 'input>,
        path: &str,
        depth: usize,
    ) -> ModelResult<ModelKind> {
        for child in simple.children().filter(Node::is_element) {
            let tag = child.tag_name().name();
            let child_path = format!("{path}/{tag}");
            match tag {
                "annotation" => {}
                "restriction" => {
                    let base = child.attribute("base");
                    let inline = child
                        .children()
                        .find(|node| node.is_element() && node.tag_name().name() == "simpleType");
                    match (base, inline) {
                        (Some(base), None) => {
                            return self.simple_kind(child, base, &child_path, depth);
                        }
                        (None, Some(inline)) => {
                            return self.simple_type(inline, &child_path, depth);
                        }
                        _ => {
                            return Err(ModelError::new(
                                "xsd.simpleTypeBase",
                                &child_path,
                                "a restriction needs exactly one base (base attribute or inline simpleType)",
                            ));
                        }
                    }
                }
                "list" | "union" => {
                    return Err(ModelError::new(
                        "xsd.unsupportedSimpleType",
                        &child_path,
                        format!("xs:{tag} has no single model kind"),
                    ));
                }
                other => return Err(unsupported(other, &child_path)),
            }
        }
        Err(ModelError::new(
            "xsd.simpleTypeBase",
            path,
            "an xs:simpleType needs a restriction, list or union",
        ))
    }

    fn element_name(&self, element: Node<'doc, 'input>, path: &str) -> ModelResult<String> {
        if let Some(name) = element.attribute("name") {
            ensure_name(name, "xsd.name", path)?;
            return Ok(name.to_string());
        }
        if let Some(reference) = element.attribute("ref") {
            let local = local_name(reference);
            ensure_name(local, "xsd.name", path)?;
            return Ok(local.to_string());
        }
        Err(ModelError::new(
            "xsd.name",
            path,
            "an element needs a name or a ref",
        ))
    }
}

fn occurs(element: Node<'_, '_>, path: &str) -> ModelResult<(u32, Option<u32>)> {
    let min_occurs = match element.attribute("minOccurs") {
        Some(value) => value.parse::<u32>().map_err(|_| {
            ModelError::new(
                "xsd.occurs",
                path,
                format!("minOccurs {value:?} is not a non-negative integer"),
            )
        })?,
        None => 1,
    };
    let max_occurs = match element.attribute("maxOccurs") {
        Some("unbounded") => None,
        Some(value) => Some(value.parse::<u32>().map_err(|_| {
            ModelError::new(
                "xsd.occurs",
                path,
                format!("maxOccurs {value:?} is not a non-negative integer or \"unbounded\""),
            )
        })?),
        None => Some(1),
    };
    if let Some(max) = max_occurs
        && max < min_occurs
    {
        return Err(ModelError::new(
            "xsd.occurs",
            path,
            format!("maxOccurs ({max}) is smaller than minOccurs ({min_occurs})"),
        ));
    }
    Ok((min_occurs, max_occurs))
}

fn builtin_kind(local: &str) -> Option<ModelKind> {
    Some(match local {
        "string" | "normalizedString" | "token" | "language" | "Name" | "NCName" | "NMTOKEN"
        | "NMTOKENS" | "ID" | "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" | "anyURI" | "QName"
        | "NOTATION" | "duration" | "gMonth" | "gDay" | "gMonthDay" | "time" | "hexBinary"
        | "base64Binary" => ModelKind::String,
        "decimal" | "integer" | "nonPositiveInteger" | "negativeInteger" | "long" | "int"
        | "short" | "byte" | "nonNegativeInteger" | "unsignedLong" | "unsignedInt"
        | "unsignedShort" | "unsignedByte" | "positiveInteger" | "float" | "double" => {
            ModelKind::Number
        }
        "date" | "dateTime" | "gYear" | "gYearMonth" => ModelKind::Date,
        "boolean" => ModelKind::Boolean,
        "anySimpleType" => ModelKind::Mixed,
        _ => return None,
    })
}

fn local_name(qname: &str) -> &str {
    qname.rsplit(':').next().unwrap_or(qname)
}

fn named_type_path(kind: &str, name: &str) -> String {
    format!("/schema/{kind}[@name='{name}']")
}

fn is_builtin_namespace(context: Node<'_, '_>, type_name: &str) -> bool {
    match type_name.split_once(':') {
        Some((prefix, _)) => context.lookup_namespace_uri(Some(prefix)) == Some(XSD_NS),
        None => false,
    }
}

fn unknown_type(type_name: &str, path: &str) -> ModelError {
    ModelError::new(
        "xsd.unknownType",
        path,
        format!("type {type_name:?} is not declared in the schema"),
    )
}

fn unsupported(tag: &str, path: &str) -> ModelError {
    ModelError::new(
        "xsd.unsupportedElement",
        path,
        format!("the xs:{tag} construct is not part of the supported XSD subset"),
    )
}

fn choice(path: &str) -> ModelError {
    ModelError::new(
        "xsd.choice",
        path,
        "xs:choice selects between shapes and has no single model representation",
    )
}

fn group(path: &str) -> ModelError {
    ModelError::new("xsd.group", path, "xs:group model groups are not supported")
}

fn attribute_group(path: &str) -> ModelError {
    ModelError::new(
        "xsd.attributeGroup",
        path,
        "xs:attributeGroup references are not supported",
    )
}

fn any_attribute(path: &str) -> ModelError {
    ModelError::new(
        "xsd.anyAttribute",
        path,
        "xs:anyAttribute admits arbitrary attributes and has no representable shape",
    )
}

fn check_duplicates(children: &[ModelNode], path: &str) -> ModelResult<()> {
    let mut seen = HashSet::new();
    for child in children {
        if !seen.insert(child.name.as_str()) {
            return Err(ModelError::new(
                "xsd.duplicateElement",
                path,
                format!(
                    "duplicate child {:?}; sibling names must be unique",
                    child.name
                ),
            ));
        }
    }
    Ok(())
}

fn element_path(parent: &str, element: Node<'_, '_>, index: usize) -> String {
    if let Some(name) = element.attribute("name") {
        format!("{parent}/element[@name='{name}']")
    } else if let Some(reference) = element.attribute("ref") {
        format!("{parent}/element[@ref='{reference}']")
    } else {
        format!("{parent}/element[{index}]")
    }
}

fn attribute_path(parent: &str, attribute: Node<'_, '_>) -> String {
    match attribute.attribute("name") {
        Some(name) => format!("{parent}/attribute[@name='{name}']"),
        None => format!("{parent}/attribute"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:simpleType name="Quantity">
    <xs:restriction base="xs:integer"/>
  </xs:simpleType>
  <xs:complexType name="Customer">
    <xs:sequence>
      <xs:element name="name" type="xs:string"/>
      <xs:element name="email" type="xs:string" minOccurs="0"/>
    </xs:sequence>
  </xs:complexType>
  <xs:element name="order">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="id" type="xs:int"/>
        <xs:element name="created" type="xs:date"/>
        <xs:element name="paid" type="xs:boolean" minOccurs="0"/>
        <xs:element name="customer" type="Customer"/>
        <xs:element name="line" type="xs:string" maxOccurs="unbounded"/>
      </xs:sequence>
      <xs:attribute name="currency" type="xs:string" use="required"/>
      <xs:attribute name="discount" type="xs:decimal"/>
    </xs:complexType>
  </xs:element>
</xs:schema>"#;

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    #[test]
    fn elements_attributes_and_occurrences_map_to_nodes() {
        let model = parse(SIMPLE).expect("schema parses");
        assert_eq!(model.root.name, "order");
        assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
        assert_eq!(child(&model.root, "@currency").nullable, None);
        assert_eq!(child(&model.root, "@discount").nullable, Some(true));
        assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
        assert_eq!(child(&model.root, "paid").kind, ModelKind::Boolean);
        assert_eq!(child(&model.root, "paid").nullable, Some(true));
        let customer = child(&model.root, "customer");
        assert_eq!(customer.kind, ModelKind::Object);
        assert_eq!(child(customer, "email").nullable, Some(true));
        let line = child(&model.root, "line");
        assert_eq!(line.kind, ModelKind::Array);
        assert_eq!(line.item.as_deref().expect("item").kind, ModelKind::String);
    }

    #[test]
    fn several_global_elements_are_a_dataset_of_arrays() {
        let model = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="orders">
                    <xs:complexType><xs:sequence>
                        <xs:element name="id" type="xs:int"/>
                    </xs:sequence></xs:complexType>
                </xs:element>
                <xs:element name="lines">
                    <xs:complexType><xs:sequence>
                        <xs:element name="sku" type="xs:string"/>
                    </xs:sequence></xs:complexType>
                </xs:element>
            </xs:schema>"#,
        )
        .expect("schema parses");
        assert_eq!(model.root.name, "dataset");
        let orders = child(&model.root, "orders");
        assert_eq!(orders.kind, ModelKind::Array);
        let row = orders.item.as_deref().expect("row");
        assert_eq!(row.name, "orders");
        assert_eq!(child(row, "id").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "lines").kind, ModelKind::Array);
    }

    #[test]
    fn any_and_unknown_types_fail() {
        let any = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="order">
                    <xs:complexType><xs:sequence><xs:any/></xs:sequence></xs:complexType>
                </xs:element>
            </xs:schema>"#,
        )
        .expect_err("xs:any");
        assert_eq!(any.code, "xsd.any");
        assert_eq!(
            any.path,
            "/schema/element[@name='order']/complexType/sequence/any"
        );

        let unknown = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="order" type="tns:Missing"/>
            </xs:schema>"#,
        )
        .expect_err("unknown type");
        assert_eq!(unknown.code, "xsd.unknownType");
    }

    #[test]
    fn choice_mixed_content_and_any_type_fail() {
        let choice_error = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="order">
                    <xs:complexType><xs:choice>
                        <xs:element name="a" type="xs:string"/>
                    </xs:choice></xs:complexType>
                </xs:element>
            </xs:schema>"#,
        )
        .expect_err("choice");
        assert_eq!(choice_error.code, "xsd.choice");

        let mixed = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="order">
                    <xs:complexType mixed="true"><xs:sequence>
                        <xs:element name="a" type="xs:string"/>
                    </xs:sequence></xs:complexType>
                </xs:element>
            </xs:schema>"#,
        )
        .expect_err("mixed content");
        assert_eq!(mixed.code, "xsd.mixedContent");

        let any_type = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="order"/>
            </xs:schema>"#,
        )
        .expect_err("anyType");
        assert_eq!(any_type.code, "xsd.anyType");
    }

    #[test]
    fn simple_content_maps_text_and_attributes() {
        let model = parse(
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
                <xs:element name="price">
                    <xs:complexType>
                        <xs:simpleContent>
                            <xs:extension base="xs:decimal">
                                <xs:attribute name="currency" type="xs:string" use="required"/>
                            </xs:extension>
                        </xs:simpleContent>
                    </xs:complexType>
                </xs:element>
            </xs:schema>"#,
        )
        .expect("schema parses");
        assert_eq!(model.root.kind, ModelKind::Object);
        assert_eq!(child(&model.root, "#text").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
    }

    #[test]
    fn root_must_be_a_schema() {
        let error = parse("<order/>").expect_err("not a schema");
        assert_eq!(error.code, "xsd.root");
    }
}
