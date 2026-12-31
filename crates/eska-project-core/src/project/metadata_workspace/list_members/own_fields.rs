//! Explicit same-owner selectors; neither runtime search nor effective data locking.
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

/// These lists use the same XML shape but their standard field domains differ.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnFieldList {
    InputByString,
    DataLockFields,
}

impl OwnFieldList {
    #[must_use]
    pub const fn property(self) -> &'static str {
        match self {
            Self::InputByString => "InputByString",
            Self::DataLockFields => "DataLockFields",
        }
    }

    #[must_use]
    pub const fn supports(self, kind: K) -> bool {
        match self {
            Self::InputByString => matches!(
                kind,
                K::Catalog
                    | K::Document
                    | K::ChartOfAccounts
                    | K::ChartOfCharacteristicTypes
                    | K::ChartOfCalculationTypes
                    | K::BusinessProcess
                    | K::Task
                    | K::ExchangePlan
            ),
            Self::DataLockFields => matches!(
                kind,
                K::Catalog | K::Document | K::BusinessProcess | K::Task | K::ExchangePlan
            ),
        }
    }

    #[must_use]
    pub fn matches_property(self, kind: K, property: &str) -> bool {
        self.supports(kind) && self.property() == property
    }
}

/// A standard attribute keeps the existing owner-card target; an own attribute
/// has its own exact metadata identity.
pub enum OwnFieldMember<'a> {
    Standard {
        name: &'a str,
        owner: ListMember<'a>,
    },
    Attribute(ListMember<'a>),
}

fn standard_field(list: OwnFieldList, kind: K, name: &str) -> bool {
    if list == OwnFieldList::DataLockFields {
        return match kind {
            K::Catalog => matches!(name, "Code" | "Description" | "Parent" | "Owner"),
            K::Document => name == "Date",
            K::BusinessProcess => name == "HeadTask",
            K::Task => name == "BusinessProcess",
            K::ExchangePlan => name == "Code",
            _ => false,
        };
    }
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

pub(super) fn scalar<'a>(root: &'a ParsedObject, name: &str) -> Result<Option<&'a str>, ()> {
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

fn available(root: &ParsedObject, kind: K, name: &str, has_owners: bool) -> bool {
    // Only the observed explicit positive length profiles are admitted.
    let key = match name {
        "Code" => "CodeLength",
        "Description" => "DescriptionLength",
        "Number" => "NumberLength",
        _ => "",
    };
    if !key.is_empty()
        && !scalar(root, key)
            .is_ok_and(|v| v.and_then(|t| t.parse::<u32>().ok()).is_some_and(|n| n > 0))
    {
        return false;
    }
    if kind == K::Document
        && name == "Number"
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
        has_owners,
    )
    .contains(&name)
}

/// Only the observed exact field rows in the current owner.
fn field_selector<'a>(
    field: &'a MetadataProperty,
    kind: K,
    owner: &str,
) -> Option<(bool, &'a str)> {
    if field.key.namespace.as_deref() != Some(READABLE)
        || field.key.name != "Field"
        || !field.qualifiers.is_empty()
    {
        return None;
    }
    let MetadataValue::Text(raw) = &field.value else {
        return None;
    };
    if raw.len() > MAX_MEMBER_PATH_BYTES {
        return None;
    }
    let mut parts = raw.split('.');
    let (Some(tag), Some(parent), Some(class), Some(name), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    if tag != kind.designer_tag() || owner != parent || validate_name(name).is_err() {
        return None;
    }
    match class {
        "StandardAttribute" => Some((true, name)),
        "Attribute" => Some((false, name)),
        _ => None,
    }
}

/// Single rows require no duplicate map. For multiple rows, all accepted paths
/// already share the exact owner, so fold only the field name and class.
fn visit_selectors<'a>(
    fields: &'a [MetadataProperty],
    kind: K,
    owner: &str,
    mut emit: impl FnMut(usize, bool, &'a str),
) {
    if let [field] = fields {
        if let Some((standard, name)) = field_selector(field, kind, owner) {
            emit(0, standard, name);
        }
        return;
    }
    let mut unique = HashMap::with_capacity(fields.len());
    for (index, field) in fields.iter().enumerate() {
        let Some((standard, name)) = field_selector(field, kind, owner) else {
            continue;
        };
        unique
            .entry((standard, collision_key(name)))
            .and_modify(|v| *v = None)
            .or_insert(Some((index, standard, name)));
    }
    for (index, standard, name) in unique.into_values().flatten() {
        emit(index, standard, name);
    }
}

impl ProjectSession {
    pub fn own_field_members(
        &mut self,
        id: &ObjectId,
        lists: &[(OwnFieldList, &[MetadataProperty])],
        mut emit: impl FnMut(OwnFieldList, OwnFieldMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        let valid = |list: OwnFieldList, fields: &[MetadataProperty]| {
            list.supports(kind) && !fields.is_empty() && fields.len() <= MAX_MEMBERS
        };
        if !lists.iter().any(|(list, fields)| valid(*list, fields)) {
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
        for &(list, fields) in lists {
            if !valid(list, fields) {
                continue;
            }
            let mut matching = properties.iter().filter(|p| {
                p.property.key.namespace.as_deref() == Some(MD)
                    && p.property.key.name == list.property()
            });
            let Some(property) = matching.next() else {
                continue;
            };
            if matching.next().is_some()
                || !property.property.qualifiers.is_empty()
                || !matches!(&property.property.value,MetadataValue::Record(rows) if rows==fields)
            {
                continue;
            }
            let mut attributes = Vec::new();
            visit_selectors(
                fields,
                kind,
                root.metadata.name(),
                |index, standard, name| {
                    if standard {
                        if standard_field(list, kind, name)
                            && available(
                                root,
                                kind,
                                name,
                                name == "Owner" && self.catalog_has_owners(root),
                            )
                        {
                            emit(
                                list,
                                OwnFieldMember::Standard {
                                    name,
                                    owner: ListMember {
                                        index: Some(index),
                                        kind,
                                        name: root.metadata.name(),
                                        path: Ok(&[root]),
                                    },
                                },
                            );
                        }
                    } else {
                        attributes.push(Row {
                            index: Some(index),
                            parts: vec![(kind, root.metadata.name()), (K::Attribute, name)],
                        });
                    }
                },
            );
            if !attributes.is_empty() {
                self.inline_members(&parsed, &attributes, &mut vec![root], &mut |member| {
                    emit(list, OwnFieldMember::Attribute(member));
                });
            }
        }
    }
}
