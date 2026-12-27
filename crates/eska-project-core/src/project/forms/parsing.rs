//! Validate the XML envelope before walking only schema-defined element/definition sections.

use std::{collections::HashSet, fmt::Write};

use roxmltree::{Attribute, Node};
use sha2::{Digest, Sha256};

use super::{
    ElementFamily, ElementIdentity, ElementKey, ElementKind, FORM_NAMESPACE, FormDefinition,
    FormDiagnostic, FormDocument, FormElement, FormIssue, FormParseError, FormPart, FormSnapshot,
    LocatedQualifier, MAX_FORM_BYTES, MAX_FORM_ELEMENTS, references,
};
use crate::project::{
    metadata_model::PropertyKey,
    metadata_parser::{self, LocatedProperty, ParseError},
};

/// Parse one current UTF-8 buffer, retaining BOM, comments and original byte coordinates.
///
/// # Errors
/// Rejects invalid source identities, oversized/deep XML and non-managed-form roots.
pub fn parse(source: &str, input: String) -> Result<FormDocument, FormParseError> {
    if source.is_empty() || source.contains('\0') {
        return Err(FormParseError::InvalidSource);
    }
    let document = parse_payload(&input)?;
    let node = document.root_element();
    if !node.has_tag_name((FORM_NAMESPACE, "Form")) {
        return Err(FormParseError::UnsupportedRoot);
    }
    let mut parser = Parser::new(source, FormPart::Current);
    let root = parser
        .element(node, true)?
        .ok_or(FormParseError::InvalidXml)?;
    let base = node
        .children()
        .find(|child| child.has_tag_name((FORM_NAMESPACE, "BaseForm")))
        .map(|node| {
            let mut parser = Parser::new(source, FormPart::StoredBase);
            let root = parser
                .element(node, true)?
                .ok_or(FormParseError::InvalidXml)?;
            Ok(FormSnapshot {
                root,
                attributes: parser.attributes,
                attribute_properties: parser.attribute_properties,
                commands: parser.commands,
                parameters: parser.parameters,
                diagnostics: parser.diagnostics,
            })
        })
        .transpose()?;
    let references = references::collect(node);
    let resource_ids = references::discover_resources(node, &references, true);
    Ok(FormDocument {
        source: source.to_owned(),
        version: node.attribute("version").map(str::to_owned),
        revision: Sha256::digest(input.as_bytes()).iter().fold(
            String::with_capacity(64),
            |mut output, byte| {
                let _ = write!(output, "{byte:02x}");
                output
            },
        ),
        root,
        attributes: parser.attributes,
        attribute_properties: parser.attribute_properties,
        commands: parser.commands,
        parameters: parser.parameters,
        diagnostics: parser.diagnostics,
        base,
        references,
        resource_ids,
        input,
    })
}

/// Parse with the same limits and errors used by managed-form validation.
pub fn parse_payload(input: &str) -> Result<roxmltree::Document<'_>, FormParseError> {
    if input.len() > MAX_FORM_BYTES {
        return Err(FormParseError::TooLarge);
    }
    metadata_parser::parse_xml(input, 262_144).map_err(|error| match error {
        ParseError::TooLarge => FormParseError::TooLarge,
        ParseError::TooDeep => FormParseError::TooDeep,
        _ => FormParseError::InvalidXml,
    })
}

/// Check only invariants required by semantic authoring, without collecting values or references.
pub fn authoring_structure(
    document: &roxmltree::Document<'_>,
) -> Result<(bool, bool), FormParseError> {
    let root = document.root_element();
    if !root.has_tag_name((FORM_NAMESPACE, "Form")) {
        return Err(FormParseError::UnsupportedRoot);
    }
    let mut checker = Parser::new("authoring", FormPart::Current);
    checker.collect = false;
    checker.element(root, true)?;
    let borrowed = root
        .children()
        .find(|node| node.has_tag_name((FORM_NAMESPACE, "BaseForm")));
    if let Some(base) = borrowed {
        let mut base_checker = Parser::new("authoring", FormPart::StoredBase);
        base_checker.collect = false;
        base_checker.element(base, true)?;
    }
    Ok((checker.ambiguous, borrowed.is_some()))
}

struct Parser<'a> {
    collect: bool,
    ambiguous: bool,
    source: &'a str,
    part: FormPart,
    identities: HashSet<i64>,
    elements: usize,
    diagnostics: Vec<FormDiagnostic>,
    attributes: Vec<FormDefinition>,
    attribute_properties: Vec<LocatedProperty>,
    commands: Vec<FormDefinition>,
    parameters: Vec<FormDefinition>,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, part: FormPart) -> Self {
        Self {
            collect: true,
            ambiguous: false,
            source,
            part,
            identities: HashSet::new(),
            elements: 0,
            diagnostics: Vec::new(),
            attributes: Vec::new(),
            attribute_properties: Vec::new(),
            commands: Vec::new(),
            parameters: Vec::new(),
        }
    }
    fn issue(&mut self, node: Node<'_, '_>, issue: FormIssue) {
        self.ambiguous |= matches!(
            issue,
            FormIssue::InvalidIdentity | FormIssue::DuplicateIdentity | FormIssue::RepeatedSection
        );
        if !self.collect {
            return;
        }
        self.diagnostics.push(FormDiagnostic {
            issue,
            range: node.range(),
            key: key(node),
        });
    }

    fn element(
        &mut self,
        node: Node<'_, '_>,
        root: bool,
    ) -> Result<Option<FormElement>, FormParseError> {
        self.elements += 1;
        if self.elements > MAX_FORM_ELEMENTS {
            return Err(FormParseError::TooLarge);
        }
        let kind = if root {
            Some(ElementKind::Form)
        } else {
            (node.tag_name().namespace() == Some(FORM_NAMESPACE))
                .then(|| ElementKind::from_xml_name(node.tag_name().name()))
                .flatten()
        };
        if kind.is_none() || (!root && kind == Some(ElementKind::Form)) {
            self.issue(node, FormIssue::UnknownElement);
        }
        let local = if root {
            Some(ElementKey::Root)
        } else if let Some(id) = node.attribute("id").and_then(|id| id.parse::<i64>().ok()) {
            if !self.identities.insert(id) {
                self.issue(node, FormIssue::DuplicateIdentity);
            }
            Some(ElementKey::Xml(id))
        } else {
            self.issue(node, FormIssue::InvalidIdentity);
            None
        };
        let name = node.attribute("name");
        if !root && kind != Some(ElementKind::AutoCommandBar) && name.is_none_or(str::is_empty) {
            self.issue(node, FormIssue::MissingName);
        }
        let mut element = self.collect.then(|| FormElement {
            identity: local.map(|key| ElementIdentity {
                source: self.source.to_owned(),
                part: self.part,
                key,
            }),
            kind,
            xml_name: key(node),
            name: name.map(str::to_owned),
            range: node.range(),
            qualifiers: located_qualifiers(node),
            properties: Vec::new(),
            children: Vec::new(),
            auxiliary: Vec::new(),
            in_child_items: false,
        });
        let mut sections = HashSet::new();
        self.check_structural_text(node);
        for child in node.children().filter(Node::is_element) {
            let tag = child.tag_name();
            let own = tag.namespace() == Some(FORM_NAMESPACE);
            if own && root && tag.name() == "BaseForm" {
                if self.part == FormPart::StoredBase || !sections.insert("BaseForm") {
                    self.issue(child, FormIssue::UnsupportedStructure);
                }
            } else if own && tag.name() == "ChildItems" {
                self.check_structural_text(child);
                if !sections.insert("ChildItems") {
                    self.issue(child, FormIssue::RepeatedSection);
                }
                for item in child.children().filter(Node::is_element) {
                    let item = self.element(item, false)?;
                    if let (Some(element), Some(mut item)) = (&mut element, item) {
                        item.in_child_items = true;
                        if item
                            .kind
                            .is_some_and(|kind| kind.family() == ElementFamily::Auxiliary)
                        {
                            element.auxiliary.push(item);
                        } else {
                            element.children.push(item);
                        }
                    }
                }
            } else if own && root && matches!(tag.name(), "Attributes" | "Commands" | "Parameters")
            {
                if !sections.insert(tag.name()) {
                    self.issue(child, FormIssue::RepeatedSection);
                }
                if self.collect {
                    self.definitions(child);
                }
            } else if own
                && ElementKind::from_xml_name(tag.name()).is_some_and(|kind| {
                    matches!(
                        kind.family(),
                        ElementFamily::Auxiliary | ElementFamily::Addition
                    )
                })
            {
                let child = self.element(child, false)?;
                if let (Some(element), Some(child)) = (&mut element, child) {
                    element.auxiliary.push(child);
                }
            } else if let Some(element) = &mut element {
                element.properties.push(self.property(child));
            }
        }
        Ok(element)
    }

    fn property(&mut self, node: Node<'_, '_>) -> LocatedProperty {
        let mut diagnostics = Vec::new();
        let property = metadata_parser::values::property(node, &mut diagnostics);
        for diagnostic in diagnostics {
            self.diagnostics.push(FormDiagnostic {
                issue: FormIssue::UnsupportedProperty,
                range: diagnostic.range,
                key: key(node),
            });
        }
        LocatedProperty {
            property,
            range: node.range(),
        }
    }

    fn definitions(&mut self, section: Node<'_, '_>) {
        self.check_structural_text(section);
        let expected = match section.tag_name().name() {
            "Attributes" => "Attribute",
            "Commands" => "Command",
            "Parameters" => "Parameter",
            _ => return,
        };
        for node in section.children().filter(Node::is_element) {
            if expected == "Attribute"
                && node.has_tag_name((FORM_NAMESPACE, "ConditionalAppearance"))
            {
                let property = self.property(node);
                self.attribute_properties.push(property);
                continue;
            }
            if !node.has_tag_name((FORM_NAMESPACE, expected)) {
                self.issue(node, FormIssue::UnknownDefinition);
            }
            let definition = FormDefinition {
                xml_name: key(node),
                name: node.attribute("name").map(str::to_owned),
                range: node.range(),
                qualifiers: qualifiers(node),
                properties: node
                    .children()
                    .filter(Node::is_element)
                    .map(|child| self.property(child))
                    .collect(),
            };
            match expected {
                "Attribute" => self.attributes.push(definition),
                "Command" => self.commands.push(definition),
                _ => self.parameters.push(definition),
            }
        }
    }
    fn check_structural_text(&mut self, node: Node<'_, '_>) {
        if node
            .children()
            .filter(Node::is_text)
            .any(|text| text.text().is_some_and(|text| !text.trim().is_empty()))
        {
            self.issue(node, FormIssue::UnsupportedStructure);
        }
    }
}

fn key(node: Node<'_, '_>) -> PropertyKey {
    PropertyKey {
        namespace: node.tag_name().namespace().map(str::to_owned),
        name: node.tag_name().name().to_owned(),
    }
}

fn qualifiers(node: Node<'_, '_>) -> Vec<(PropertyKey, String)> {
    node.attributes()
        .map(|attribute| (attribute_key(attribute), attribute.value().to_owned()))
        .collect()
}

fn located_qualifiers(node: Node<'_, '_>) -> Vec<LocatedQualifier> {
    node.attributes()
        .map(|attribute| LocatedQualifier {
            key: attribute_key(attribute),
            text: attribute.value().to_owned(),
            range: attribute.range(),
        })
        .collect()
}

fn attribute_key(attribute: Attribute<'_, '_>) -> PropertyKey {
    PropertyKey {
        namespace: attribute.namespace().map(str::to_owned),
        name: attribute.name().to_owned(),
    }
}
