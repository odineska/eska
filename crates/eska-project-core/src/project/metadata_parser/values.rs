//! Normalize metadata property values while retaining unknown qualified fields.

use roxmltree::Node;

use super::{Diagnostic, MD_NAMESPACE, ParseIssue, simple_text};
use crate::project::metadata_model::{
    LocalizedText, MetadataProperty, MetadataValue, PropertyKey, ValueIssue,
};

const CORE_NAMESPACE: &str = "http://v8.1c.ru/8.1/data/core";

/// Extract a localized string without discarding malformed entries or duplicate languages.
pub(super) fn localized(node: Node<'_, '_>) -> Option<Vec<LocalizedText>> {
    if node
        .children()
        .filter(Node::is_text)
        .any(|node| !node.text().unwrap_or_default().trim().is_empty())
    {
        return None;
    }
    let mut result = Vec::new();
    for item in node.children().filter(Node::is_element) {
        if !item.has_tag_name((CORE_NAMESPACE, "item")) {
            return None;
        }
        if item
            .children()
            .filter(Node::is_text)
            .any(|text| !text.text().unwrap_or_default().trim().is_empty())
        {
            return None;
        }
        let mut language = None;
        let mut content = None;
        for field in item.children().filter(Node::is_element) {
            let target = if field.has_tag_name((CORE_NAMESPACE, "lang")) {
                &mut language
            } else if field.has_tag_name((CORE_NAMESPACE, "content")) {
                &mut content
            } else {
                return None;
            };
            if target.is_some() {
                return None;
            }
            *target = Some(simple_text(field)?);
        }
        let language = language.filter(|language| !language.trim().is_empty())?;
        if result
            .iter()
            .any(|text: &LocalizedText| text.language == language)
        {
            return None;
        }
        result.push(LocalizedText {
            language,
            content: content?,
        });
    }
    Some(result)
}

/// Capture the container `QName` while the original namespace scope is available.
/// The sparse sidecar is needed only for exact managed-application choice arrays.
pub(super) fn collect_choice_fixed_arrays(node: Node<'_, '_>, proofs: &mut Vec<(usize, usize)>) {
    const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    if !node.has_tag_name((MD_NAMESPACE, "ChoiceParameters")) {
        return;
    }
    for (index, row) in node.children().filter(Node::is_element).enumerate() {
        if !row.has_tag_name((APP, "item")) {
            continue;
        }
        let mut values = row.children().filter(Node::is_element);
        let Some(value) = values.next() else { continue };
        if values.next().is_some() || !value.has_tag_name((APP, "value")) {
            continue;
        }
        let Some(raw) = value.attribute((XSI, "type")) else {
            continue;
        };
        let raw = raw.trim();
        let (prefix, local) = raw
            .split_once(':')
            .map_or((None, raw), |(prefix, local)| (Some(prefix), local));
        if local == "FixedArray" && value.lookup_namespace_uri(prefix) == Some(CORE_NAMESPACE) {
            proofs.push((node.range().start, index));
        }
    }
}

/// Preserve qualified keys and annotations rather than guessing scalar types from text.
pub fn property(node: Node<'_, '_>, diagnostics: &mut Vec<Diagnostic>) -> MetadataProperty {
    let tag = node.tag_name();
    let value = if node.has_tag_name((MD_NAMESPACE, "Synonym")) {
        localized(node).map_or(
            MetadataValue::Unsupported(ValueIssue::InvalidLocalizedText),
            MetadataValue::Localized,
        )
    } else if let Some(text) = simple_text(node) {
        if let Some(key) = type_reference(node, &text) {
            MetadataValue::QualifiedText { text, key }
        } else if let Some(key) = node
            .attribute(("http://www.w3.org/2001/XMLSchema-instance", "type"))
            .and_then(|name| qualified_name(node, name))
        {
            MetadataValue::TypedText { text, key }
        } else {
            MetadataValue::Text(text)
        }
    } else if node
        .children()
        .filter(Node::is_text)
        .any(|node| !node.text().unwrap_or_default().trim().is_empty())
    {
        MetadataValue::Unsupported(ValueIssue::MixedContent)
    } else {
        MetadataValue::Record(
            node.children()
                .filter(Node::is_element)
                .map(|node| property(node, diagnostics))
                .collect(),
        )
    };
    if matches!(value, MetadataValue::Unsupported(_))
        && !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.range == node.range())
    {
        diagnostics.push(Diagnostic {
            range: node.range(),
            issue: ParseIssue::UnsupportedValue,
        });
    }
    MetadataProperty {
        key: PropertyKey {
            namespace: tag.namespace().map(str::to_owned),
            name: tag.name().to_owned(),
        },
        qualifiers: node
            .attributes()
            .map(|attribute| {
                (
                    PropertyKey {
                        namespace: attribute.namespace().map(str::to_owned),
                        name: attribute.name().to_owned(),
                    },
                    attribute.value().to_owned(),
                )
            })
            .collect(),
        value,
    }
}

/// Resolve schema-defined type `QNames` at their declaration, including type sets and XDTO fields.
fn type_reference(node: Node<'_, '_>, text: &str) -> Option<PropertyKey> {
    if !((node.tag_name().namespace() == Some(CORE_NAMESPACE)
        && matches!(node.tag_name().name(), "Type" | "TypeSet"))
        || (node.tag_name().namespace() == Some(MD_NAMESPACE)
            && matches!(
                node.tag_name().name(),
                "XDTOValueType" | "XDTOReturningValueType"
            )))
    {
        return None;
    }
    qualified_name(node, text)
}

/// Resolve a `QName` at its declaration site, preserving renamed or rebound XML prefixes.
fn qualified_name(node: Node<'_, '_>, text: &str) -> Option<PropertyKey> {
    let text = text.trim();
    let (prefix, name) = text
        .split_once(':')
        .map_or((None, text), |(prefix, name)| (Some(prefix), name));
    if name.is_empty() || name.contains(':') || text.contains(char::is_whitespace) {
        return None;
    }
    Some(PropertyKey {
        namespace: Some(node.lookup_namespace_uri(prefix)?.to_owned()),
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod choice_array_tests {
    use super::collect_choice_fixed_arrays;
    use roxmltree::Document;

    #[test]
    fn only_the_resolved_fixed_array_namespace_supplies_proof() {
        let xml = r#"<ChoiceParameters xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:a="http://v8.1c.ru/8.2/managed-application/core" xmlns:t="http://www.w3.org/2001/XMLSchema-instance" xmlns:renamed="http://v8.1c.ru/8.1/data/core" xmlns:bad="urn:foreign"><a:item name="First"><a:value t:type="renamed:FixedArray"/></a:item><a:item name="Wrong"><a:value t:type="bad:FixedArray"/></a:item><a:item name="Another"><a:value xmlns="http://v8.1c.ru/8.1/data/core" t:type="FixedArray"/></a:item></ChoiceParameters>"#;
        let parsed = Document::parse(xml).unwrap();
        let root = parsed.root_element();
        let mut proofs = Vec::new();
        collect_choice_fixed_arrays(root, &mut proofs);
        assert_eq!(
            proofs,
            vec![(root.range().start, 0), (root.range().start, 2)]
        );
    }
}
