//! Explicit same-owner field selectors, not a runtime input/search calculation.
use super::{K, ListMember, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, MD, READABLE, Row, collision_key};
use crate::project::{
    ProjectType,
    metadata_edit::choice_fields::standard,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::ParsedObject,
    metadata_rename::validate_name,
    metadata_workspace::ProjectSession,
};
use std::collections::HashMap;

#[must_use]
pub const fn supports_input_by_string(kind: K) -> bool {
    matches!(
        kind,
        K::Catalog
            | K::Document
            | K::ChartOfAccounts
            | K::ChartOfCharacteristicTypes
            | K::ChartOfCalculationTypes
            | K::BusinessProcess
            | K::Task
            | K::ExchangePlan
    )
}

/// A standard attribute keeps the existing owner-card target; an own attribute
/// has its own exact metadata identity.
pub enum InputByStringMember<'a> {
    Standard {
        name: &'a str,
        owner: ListMember<'a>,
    },
    Attribute(ListMember<'a>),
}

fn standard_field(kind: K, name: &str) -> bool {
    match kind {
        K::Catalog
        | K::ChartOfAccounts
        | K::ChartOfCharacteristicTypes
        | K::ChartOfCalculationTypes
        | K::ExchangePlan => matches!(name, "Code" | "Description"),
        K::Document | K::BusinessProcess => name == "Number",
        K::Task => matches!(name, "Number" | "Description"),
        _ => false,
    }
}

fn scalar<'a>(root: &'a ParsedObject, name: &str) -> Result<Option<&'a str>, ()> {
    let mut fields =
        root.properties.as_deref().ok_or(())?.iter().filter(|p| {
            p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == name
        });
    let Some(field) = fields.next() else {
        return Ok(None);
    };
    if fields.next().is_some() || !field.property.qualifiers.is_empty() {
        return Err(());
    }
    match &field.property.value {
        MetadataValue::Text(text) => Ok(Some(text)),
        _ => Err(()),
    }
}

fn available(root: &ParsedObject, kind: K, name: &str) -> bool {
    // Only the observed explicit positive length profiles are admitted.
    let key = match name {
        "Code" => "CodeLength",
        "Description" => "DescriptionLength",
        "Number" => "NumberLength",
        _ => return false,
    };
    if !scalar(root, key)
        .is_ok_and(|v| v.and_then(|t| t.parse::<u32>().ok()).is_some_and(|n| n > 0))
    {
        return false;
    }
    if kind == K::Document
        && ["NumberType", "Numerator"]
            .iter()
            .any(|n| scalar(root, n).is_err())
    {
        return false;
    }
    standard::fields_for(
        kind.designer_tag(),
        "",
        &|field| scalar(root, field).ok().flatten(),
        false,
    )
    .contains(&name)
}

impl ProjectSession {
    pub fn input_by_string_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(InputByStringMember<'_>),
    ) {
        if fields.is_empty()
            || fields.len() > MAX_MEMBERS
            || self.project().configuration().project_type() != ProjectType::Configuration
        {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        if !supports_input_by_string(kind) {
            return;
        }
        let Some(parsed) = self.list_owner(id) else {
            return;
        };
        if self.verify_source(id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(id) else {
            return;
        };
        let Some(properties) = root.properties.as_deref() else {
            return;
        };
        let mut matching = properties.iter().filter(|p| {
            p.property.key.namespace.as_deref() == Some(MD)
                && p.property.key.name == "InputByString"
        });
        let Some(property) = matching.next() else {
            return;
        };
        if matching.next().is_some()
            || !property.property.qualifiers.is_empty()
            || !matches!(&property.property.value,MetadataValue::Record(rows) if rows==fields)
        {
            return;
        }
        let mut unique = HashMap::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            if field.key.namespace.as_deref() != Some(READABLE)
                || field.key.name != "Field"
                || !field.qualifiers.is_empty()
            {
                continue;
            }
            let MetadataValue::Text(raw) = &field.value else {
                continue;
            };
            if raw.len() > MAX_MEMBER_PATH_BYTES {
                continue;
            }
            let mut parts = raw.split('.');
            let (Some(tag), Some(owner), Some(class), Some(name), None) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next(),
            ) else {
                continue;
            };
            if tag != kind.designer_tag()
                || owner != root.metadata.name()
                || validate_name(name).is_err()
                || !matches!(class, "Attribute" | "StandardAttribute")
            {
                continue;
            }
            unique
                .entry(collision_key(raw))
                .and_modify(|v| *v = None)
                .or_insert(Some((index, class, name)));
        }
        let mut attributes = Vec::new();
        for (index, class, name) in unique.into_values().flatten() {
            if class == "StandardAttribute" {
                if standard_field(kind, name) && available(root, kind, name) {
                    emit(InputByStringMember::Standard {
                        name,
                        owner: ListMember {
                            index: Some(index),
                            kind,
                            name: root.metadata.name(),
                            path: Ok(&[root]),
                        },
                    });
                }
            } else {
                attributes.push(Row {
                    index: Some(index),
                    parts: vec![(kind, root.metadata.name()), (K::Attribute, name)],
                });
            }
        }
        if !attributes.is_empty() {
            self.inline_members(&parsed, &attributes, &mut vec![root], &mut |member| {
                emit(InputByStringMember::Attribute(member));
            });
        }
    }
}
