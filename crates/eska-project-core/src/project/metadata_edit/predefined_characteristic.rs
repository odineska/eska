//! Change a predefined characteristic's type membership without generating qualifier defaults.

use super::{
    EditError, EditPlan, Replacement, ScalarSchema, TypeDomain, patch,
    predefined::NS,
    schema::{CORE, MD},
    types,
};
use crate::project::metadata_model::PropertyKey;
use roxmltree::{Document, Node};
use std::fmt::Write as _;

const DOMAIN: TypeDomain = TypeDomain::PredefinedCharacteristic;

pub fn key() -> PropertyKey {
    PropertyKey {
        name: "Type".to_owned(),
        namespace: Some(NS.to_owned()),
    }
}

pub struct Description<'a, 'input> {
    node: Node<'a, 'input>,
    members: Vec<(PropertyKey, Node<'a, 'input>)>,
}

impl<'a, 'input> Description<'a, 'input> {
    pub fn from_chart(document: &'a Document<'input>) -> Result<Self, EditError> {
        let chart = child(document.root_element(), MD, "ChartOfCharacteristicTypes")?;
        let properties = child(chart, MD, "Properties")?;
        Self::read(child(properties, MD, "Type")?)
    }

    pub fn from_item(item: Node<'a, 'input>) -> Result<Self, EditError> {
        let folder = child(item, NS, "IsFolder")?;
        if !matches!(folder.text(), Some("false" | "0"))
            || folder.attributes().len() != 0
            || folder.children().any(|node| !node.is_text())
            || item
                .children()
                .any(|node| node.has_tag_name((NS, "ChildItems")))
        {
            return Err(EditError::UnsupportedValue);
        }
        Self::read(child(item, NS, "Type")?)
    }

    fn read(node: Node<'a, 'input>) -> Result<Self, EditError> {
        if node.attributes().len() != 0
            || node
                .descendants()
                .any(|node| node.is_comment() || node.is_pi())
            || node.children().any(|node| {
                node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty())
            })
        {
            return Err(EditError::UnsupportedValue);
        }
        types::validate_members(node, |key, set| types::supported(key) && !set)?;
        let members: Vec<_> = node
            .children()
            .filter(|node| node.has_tag_name((CORE, "Type")))
            .filter_map(|node| Some((types::key(node)?, node)))
            .collect();
        let description = Self { node, members };
        super::type_sets::validate(DOMAIN, &description.keys())?;
        // Never reinterpret dead qualifiers from a separate member that doesn't exist.
        if node.children().filter(Node::is_element).any(|node| {
            node.tag_name().name() != "Type"
                && !description.members.iter().any(|(key, _)| {
                    types::qualifier(key).is_some_and(|(name, _)| name == node.tag_name().name())
                })
        }) {
            return Err(EditError::UnsupportedValue);
        }
        Ok(description)
    }

    pub fn keys(&self) -> Vec<PropertyKey> {
        self.members.iter().map(|(key, _)| key.clone()).collect()
    }

    pub fn validate_subset(&self, chart: &Self) -> Result<(), EditError> {
        for (key, _) in &self.members {
            if !chart.contains(key)
                || !qualifiers_fit(key, self.qualifier(key), chart.qualifier(key))?
            {
                return Err(EditError::InvalidValue);
            }
        }
        Ok(())
    }

    fn contains(&self, key: &PropertyKey) -> bool {
        self.members.iter().any(|(candidate, _)| candidate == key)
    }

    fn qualifier(&self, key: &PropertyKey) -> Option<Node<'a, 'input>> {
        let (tag, _) = types::qualifier(key)?;
        self.node
            .children()
            .find(|node| node.has_tag_name((CORE, tag)))
    }

    /// Keep surviving lexical bytes and put new types before qualifiers in native order.
    pub fn replace(
        &self,
        input: &str,
        chart: &Self,
        keys: &[PropertyKey],
    ) -> Result<EditPlan, EditError> {
        self.validate_subset(chart)?;
        super::type_sets::validate(DOMAIN, keys)?;
        if keys.iter().any(|key| !chart.contains(key)) {
            return Err(EditError::InvalidValue);
        }
        if self.members.len() == keys.len() && keys.iter().all(|key| self.contains(key)) {
            return patch::replacements_plan(input, Vec::new());
        }
        let mut edits = Vec::new();
        for (key, node) in &self.members {
            if keys.contains(key) {
                continue;
            }
            for node in std::iter::once(*node).chain(self.qualifier(key)) {
                edits.push(Replacement {
                    range: node.range(),
                    text: String::new(),
                });
            }
        }
        let mut insert_members = String::new();
        let mut insert_qualifiers = String::new();
        for key in keys.iter().filter(|key| !self.contains(key)) {
            let namespace =
                super::escape_attribute(key.namespace.as_deref().ok_or(EditError::InvalidValue)?)?;
            let value = super::escape_xml(&key.name)?;
            let _ = write!(
                insert_members,
                "<eskaCore:Type xmlns:eskaCore=\"{CORE}\" xmlns:eskaValue=\"{namespace}\">eskaValue:{value}</eskaCore:Type>"
            );
            if let Some(qualifier) = chart.qualifier(key) {
                insert_qualifiers.push_str(&qualifier_xml(qualifier)?);
            }
        }
        if !insert_members.is_empty() {
            if let Some(qualifier) = self
                .node
                .children()
                .find(|node| node.is_element() && !node.has_tag_name((CORE, "Type")))
            {
                let offset = qualifier.range().start;
                edits.push(Replacement {
                    range: offset..offset,
                    text: insert_members,
                });
            } else {
                insert_qualifiers.insert_str(0, &insert_members);
            }
        }
        if !insert_qualifiers.is_empty() {
            edits.push(patch::empty_content(input, self.node, insert_qualifiers)?);
        }
        patch::replacements_plan(input, edits)
    }
}

/// Keep existing narrower qualifiers; stale wider settings must not be published or restored.
fn qualifiers_fit(
    key: &PropertyKey,
    child: Option<Node<'_, '_>>,
    parent: Option<Node<'_, '_>>,
) -> Result<bool, EditError> {
    let Some((kind, defaults)) = types::qualifier(key) else {
        return Ok(true);
    };
    let read = |node: Option<Node<'_, '_>>| {
        defaults
            .iter()
            .map(|(field, default)| {
                node.map_or_else(
                    || Ok((*default).to_owned()),
                    |node| {
                        node.children()
                            .find(|node| node.has_tag_name((CORE, *field)))
                            .and_then(|leaf| leaf.text())
                            .map(str::to_owned)
                            .ok_or(EditError::UnsupportedValue)
                    },
                )
            })
            .collect::<Result<Vec<_>, _>>()
    };
    let child = read(child)?;
    let parent = read(parent)?;
    let small = child.iter().map(String::as_str).collect::<Vec<_>>();
    let big = parent.iter().map(String::as_str).collect::<Vec<_>>();
    let number = |value: &str| value.parse::<u32>().map_err(|_| EditError::InvalidValue);
    Ok(match (kind, small.as_slice(), big.as_slice()) {
        ("StringQualifiers", [a, mode], [b, parent_mode]) => {
            let (a, b) = (number(a)?, number(b)?);
            matches!(parent_mode, &"Fixed" | &"Variable")
                && matches!(mode, &"Fixed" | &"Variable")
                && if *parent_mode == "Fixed" {
                    a == b && mode == parent_mode
                } else {
                    b == 0 || (a != 0 && a <= b)
                }
        }
        (
            "NumberQualifiers",
            [digits, fraction, sign],
            [outer_digits, outer_fraction, outer_sign],
        ) => {
            let (digits, fraction) = (number(digits)?, number(fraction)?);
            let (outer_digits, outer_fraction) = (number(outer_digits)?, number(outer_fraction)?);
            let whole_digits =
                |digits: u32, fraction| digits.checked_sub(fraction).ok_or(EditError::InvalidValue);
            let inner_whole = whole_digits(digits, fraction)?;
            let outer_whole = whole_digits(outer_digits, outer_fraction)?;
            matches!(sign, &"Any" | &"Nonnegative")
                && matches!(outer_sign, &"Any" | &"Nonnegative")
                && (sign == outer_sign || *outer_sign == "Any")
                && fraction <= outer_fraction
                && inner_whole <= outer_whole
        }
        ("DateQualifiers", [inner], [outer]) => {
            matches!(inner, &"Date" | &"Time" | &"DateTime")
                && (inner == outer || *outer == "DateTime")
        }
        _ => false,
    })
}

fn qualifier_xml(node: Node<'_, '_>) -> Result<String, EditError> {
    let name = node.tag_name().name();
    let mut result = format!("<eskaCore:{name} xmlns:eskaCore=\"{CORE}\">");
    for child in node.children().filter(Node::is_element) {
        let leaf = child.tag_name().name();
        let value = super::escape_xml(child.text().ok_or(EditError::UnsupportedValue)?)?;
        let _ = write!(result, "<eskaCore:{leaf}>{value}</eskaCore:{leaf}>");
    }
    let _ = write!(result, "</eskaCore:{name}>");
    Ok(result)
}

fn child<'a, 'input>(
    node: Node<'a, 'input>,
    namespace: &str,
    name: &str,
) -> Result<Node<'a, 'input>, EditError> {
    let mut children = node
        .children()
        .filter(|node| node.has_tag_name((namespace, name)));
    children
        .next()
        .filter(|_| children.next().is_none())
        .ok_or(EditError::UnsupportedValue)
}

pub fn schema(item: Node<'_, '_>) -> Result<ScalarSchema, EditError> {
    Ok(ScalarSchema::Types {
        domain: DOMAIN,
        keys: Description::from_item(item)?.keys(),
    })
}
