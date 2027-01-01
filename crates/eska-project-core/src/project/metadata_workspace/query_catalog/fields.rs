//! Query columns differ from record-object properties, particularly for correspondence accounting.

use super::{QueryFieldChoice, QuerySessionError, standard_name};
use crate::project::{
    metadata_edit::choice_fields::standard,
    metadata_model::{LocalizedText, MetadataKind},
    metadata_parser::{ParsedDescriptor, ParsedObject},
    query::QueryError,
};
use roxmltree::{Document, Node};
use std::collections::BTreeMap;

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const MAX_SYNONYM_WIRE_BYTES: usize = 1024 * 1024;

/// Merge actual declared fields and owner-dependent standard columns without scanning any other descriptor.
pub(super) fn append(
    document: &Document<'_>,
    parsed: &ParsedDescriptor,
    selected: &ParsedObject,
    category: MetadataKind,
    field_synonyms: bool,
    fields: &mut BTreeMap<String, QueryFieldChoice>,
) -> Result<(), QuerySessionError> {
    let mut synonym_budget = if field_synonyms {
        MAX_SYNONYM_WIRE_BYTES.saturating_sub(
            fields
                .values()
                .flat_map(|field| &field.synonyms)
                .map(label_wire_cost)
                .sum::<usize>(),
        )
    } else {
        0
    };
    let node = object_node(document, selected)?;
    let correspondence = category == MetadataKind::AccountingRegister
        && matches!(property(node, "Correspondence"), Some("true" | "1"));
    for object in parsed.objects.iter().filter(|object| {
        object.metadata.parent() == Some(selected.metadata.id())
            && matches!(
                object.metadata.kind(),
                MetadataKind::Attribute
                    | MetadataKind::Dimension
                    | MetadataKind::Resource
                    | MetadataKind::Requisite
            )
    }) {
        let name = object.metadata.name();
        let split = correspondence
            && matches!(
                object.metadata.kind(),
                MetadataKind::Dimension | MetadataKind::Resource
            )
            && matches!(
                property(object_node(document, object)?, "Balance"),
                Some("false" | "0")
            );
        if split {
            for (russian, english) in [("Дт", "Dr"), ("Кт", "Cr")] {
                insert(
                    fields,
                    &format!("{name}{russian}"),
                    &format!("{name}{english}"),
                );
            }
        } else if field_synonyms {
            insert_with_synonyms(fields, name, name, &object.synonyms, &mut synonym_budget);
        } else {
            insert(fields, name, name);
        }
    }
    // Unknown compatibility must not enable version-dependent columns.
    for english in standard::fields(node, "") {
        if english == "Account" && correspondence {
            insert(fields, "СчетДт", "AccountDr");
            insert(fields, "СчетКт", "AccountCr");
        } else if let Some(russian) = standard_name(english) {
            insert(fields, russian, english);
        }
    }
    if matches!(
        selected.metadata.kind(),
        MetadataKind::TabularSection | MetadataKind::Enum
    ) {
        insert(fields, "Ссылка", "Ref");
    }
    Ok(())
}

/// Equivalent base/extension columns share one semantic key while preserving both query spellings.
pub(super) fn insert(
    fields: &mut BTreeMap<String, QueryFieldChoice>,
    russian: &str,
    english: &str,
) {
    insert_with_synonyms(fields, russian, english, &[], &mut 0);
}

/// The parser already read declared localized labels; inferred and platform-generated columns keep none.
fn insert_with_synonyms(
    fields: &mut BTreeMap<String, QueryFieldChoice>,
    russian: &str,
    english: &str,
    synonyms: &[LocalizedText],
    budget: &mut usize,
) {
    fields
        .entry(english.to_lowercase())
        .or_insert_with(|| QueryFieldChoice {
            russian: russian.to_owned(),
            english: english.to_owned(),
            synonyms: synonyms
                .iter()
                .filter(|text| {
                    !text.language.is_empty()
                        && text.language.len() <= 64
                        && !text.content.trim().is_empty()
                        && text.content.len() <= 1024
                })
                .take(32)
                .filter_map(|text| {
                    let cost = label_wire_cost(text);
                    if cost > *budget {
                        return None;
                    }
                    *budget -= cost;
                    Some(text.clone())
                })
                .collect(),
        });
}

/// Upper bound for JSON string escapes and the item envelope, not a retained-byte estimate.
const fn label_wire_cost(text: &LocalizedText) -> usize {
    64 + 6 * (text.language.len() + text.content.len())
}

/// A field must map to its real namespace-aware object, never to a similarly named nested property.
pub(super) fn object_node<'a>(
    document: &'a Document<'_>,
    object: &ParsedObject,
) -> Result<Node<'a, 'a>, QuerySessionError> {
    document
        .descendants()
        .find(|node| node.is_element() && node.range() == object.range)
        .ok_or_else(|| QueryError::InvalidXml.into())
}

/// Direct owner properties decide the physical query-column layout.
pub(super) fn property<'a>(object: Node<'a, '_>, name: &str) -> Option<&'a str> {
    object
        .children()
        .find(|node| node.has_tag_name((MD, "Properties")))?
        .children()
        .find(|node| node.has_tag_name((MD, name)))?
        .text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_optional_label_budget_keeps_every_technical_field() {
        let mut fields = BTreeMap::new();
        let label = LocalizedText {
            language: "ru".into(),
            content: "Отображаемое имя".into(),
        };
        let labels = [label.clone(), label.clone()];
        let mut budget = label_wire_cost(&label);
        insert_with_synonyms(&mut fields, "First", "First", &labels, &mut budget);
        insert_with_synonyms(&mut fields, "Second", "Second", &labels, &mut budget);
        assert_eq!(budget, 0);
        assert_eq!(fields["first"].synonyms, vec![label]);
        assert_eq!(fields["second"].synonyms, Vec::<LocalizedText>::new());
        assert_eq!(fields["second"].english, "Second");
    }
}
