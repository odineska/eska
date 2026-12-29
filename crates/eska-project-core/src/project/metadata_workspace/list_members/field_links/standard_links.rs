//! The observed saved standard-attribute overrides use the same field link validation.
use super::super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, MD, READABLE, XSI, member_parts,
};
use super::{FieldLinkList, FieldLinkMember, design_fill, raw_link, visit_choice_rows};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::ParsedObject,
    metadata_rename::{same_name, validate_name},
    metadata_workspace::ProjectSession,
};

/// Only the observed saved override profiles are admitted.
#[must_use]
pub fn standard_link_list(kind: K, name: &str) -> Option<FieldLinkList> {
    match (kind, name) {
        (K::Catalog, "Parent") => Some(FieldLinkList::ChoiceParameters),
        (K::AccountingRegister, "ExtDimension1" | "ExtDimension2" | "ExtDimension3") => {
            Some(FieldLinkList::Type)
        }
        _ => None,
    }
}
pub struct StandardFieldLink<'a> {
    /// None means the separate virtual standard attribute card.
    pub row: Option<usize>,
    pub property: usize,
    pub list: FieldLinkList,
    pub link: FieldLinkMember<'a>,
}

/// Saved empty literals in the observed standard attribute families.
#[must_use]
pub fn standard_empty_profile(kind: K, name: &str) -> bool {
    matches!(
        (kind, name),
        (K::Catalog, "Parent" | "Owner" | "Ref")
            | (K::ChartOfAccounts | K::ChartOfCharacteristicTypes, "Parent")
            | (K::BusinessProcess, "HeadTask")
    )
}

/// The lexical marker only prevents generic fallback in these saved contexts.
#[must_use]
pub fn is_standard_empty_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "FillValue"
        && design_fill::typed_design_raw(field).is_some_and(|raw| {
            let mut parts = raw.trim().split('.');
            matches!(
                parts.next(),
                Some("Catalog" | "ChartOfAccounts" | "ChartOfCharacteristicTypes" | "Task")
            ) && parts.nth(1) == Some("EmptyRef")
        })
}

pub enum StandardFieldMember<'a> {
    Link(StandardFieldLink<'a>),
    Empty { row: Option<usize>, property: usize },
}

fn find_empty<'a>(
    kind: K,
    name: &str,
    properties: &'a [MetadataProperty],
) -> Option<(usize, &'a MetadataProperty)> {
    if !standard_empty_profile(kind, name) {
        return None;
    }
    let mut matches = properties
        .iter()
        .enumerate()
        .filter(|(_, p)| p.key.namespace.as_deref() == Some(READABLE) && p.key.name == "FillValue");
    let (index, field) = matches.next()?;
    if matches.next().is_some()
        || !matches!(field.qualifiers.as_slice(), [(key, _)] if key.namespace.as_deref()==Some(XSI) && key.name=="type")
    {
        return None;
    }
    let raw = design_fill::typed_design_raw(field)?;
    if raw.len() > MAX_MEMBER_PATH_BYTES {
        return None;
    }
    let mut parts = raw.split('.');
    let (Some(tag), Some(target), Some("EmptyRef"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let allowed = match (kind, name) {
        (K::Catalog, "Parent" | "Ref") => tag == "Catalog",
        (K::Catalog, "Owner") => matches!(
            tag,
            "Catalog" | "ChartOfAccounts" | "ChartOfCharacteristicTypes"
        ),
        (K::ChartOfAccounts, "Parent") => tag == "ChartOfAccounts",
        (K::ChartOfCharacteristicTypes, "Parent") => tag == "ChartOfCharacteristicTypes",
        (K::BusinessProcess, "HeadTask") => tag == "Task",
        _ => false,
    };
    (allowed && validate_name(target).is_ok()).then_some((index, field))
}

fn record(field: &MetadataProperty) -> Option<&[MetadataProperty]> {
    match &field.value {
        MetadataValue::Record(fields) => Some(fields),
        _ => None,
    }
}
fn loose_name(field: &MetadataProperty) -> Option<&str> {
    (field.key.name == "StandardAttribute").then_some(())?;
    field
        .qualifiers
        .iter()
        .find(|(key, _)| key.namespace.is_none() && key.name == "name")
        .map(|(_, name)| name.as_str())
}
fn row_name(field: &MetadataProperty) -> Option<&str> {
    if field.key.namespace.as_deref() != Some(READABLE) || field.qualifiers.len() != 1 {
        return None;
    }
    loose_name(field)
}
fn find_link(
    properties: &[MetadataProperty],
    list: FieldLinkList,
) -> Option<(usize, &[MetadataProperty])> {
    let mut matching = properties.iter().enumerate().filter(|(_, p)| {
        p.key.namespace.as_deref() == Some(READABLE) && p.key.name == list.property()
    });
    let (index, field) = matching.next()?;
    if matching.next().is_some() || !field.qualifiers.is_empty() {
        return None;
    }
    let rows = record(field)?;
    (!rows.is_empty() && rows.len() <= MAX_MEMBERS).then_some((index, rows))
}
fn root_rows(root: &ParsedObject) -> Option<&[MetadataProperty]> {
    let mut matching = root.properties.as_deref()?.iter().filter(|p| {
        p.property.key.namespace.as_deref() == Some(MD)
            && p.property.key.name == "StandardAttributes"
    });
    let property = &matching.next()?.property;
    if matching.next().is_some() || !property.qualifiers.is_empty() {
        return None;
    }
    record(property)
}
fn has_projection(kind: K, standard: Option<&str>, fields: &[MetadataProperty]) -> bool {
    let saved = |name, fields: &[MetadataProperty]| {
        find_empty(kind, name, fields).is_some()
            || standard_link_list(kind, name)
                .and_then(|list| find_link(fields, list))
                .is_some()
    };
    if let Some(name) = standard {
        return saved(name, fields);
    }
    fields.iter().any(|row| {
        row_name(row)
            .zip(record(row))
            .is_some_and(|(name, fields)| saved(name, fields))
    })
}

impl ProjectSession {
    /// The root sheet and the virtual standard card must both belong to the
    /// exact saved override, not a fabricated standard metadata object.
    pub fn standard_field_members(
        &mut self,
        id: &ObjectId,
        standard: Option<&str>,
        provided: &[MetadataProperty],
        mut emit: impl FnMut(StandardFieldMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        if !has_projection(kind, standard, provided) {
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
        let Some(rows) = root_rows(root) else { return };
        if rows.len() > MAX_MEMBERS || (standard.is_none() && rows != provided) {
            return;
        }
        let Some(available) = self.standard_link_context_names(root) else {
            return;
        };
        for (ri, row) in rows.iter().enumerate() {
            let Some(name) = row_name(row) else { continue };
            if standard.is_some_and(|filter| filter != name)
                || !available.iter().any(|n| n == name)
                || rows
                    .iter()
                    .filter_map(loose_name)
                    .filter(|other| same_name(other, name))
                    .count()
                    != 1
            {
                continue;
            }
            let Some(fields) = record(row) else { continue };
            if let Some((pi, field)) = find_empty(kind, name, fields) {
                if standard.is_none() {
                    emit(StandardFieldMember::Empty {
                        row: Some(ri),
                        property: pi,
                    });
                } else if let Some((pi, actual)) = find_empty(kind, name, provided)
                    && actual == field
                {
                    emit(StandardFieldMember::Empty {
                        row: None,
                        property: pi,
                    });
                }
            }
            let Some(list) = standard_link_list(kind, name) else {
                continue;
            };
            let Some((pi, fields)) = find_link(fields, list) else {
                continue;
            };
            let (row_index, property) = if standard.is_some() {
                let Some((pi, actual)) = find_link(provided, list) else {
                    continue;
                };
                if actual != fields {
                    continue;
                }
                (None, pi)
            } else {
                (Some(ri), pi)
            };
            let mut visit = |index, raw| {
                self.resolve_standard_override(root, list, raw, index, |link| {
                    emit(StandardFieldMember::Link(StandardFieldLink {
                        row: row_index,
                        property,
                        list,
                        link,
                    }));
                });
            };
            match list {
                FieldLinkList::Type => {
                    if let Some(raw) = raw_link(fields) {
                        visit(0, raw);
                    }
                }
                FieldLinkList::ChoiceParameters => visit_choice_rows(fields, visit),
            }
        }
    }

    fn resolve_standard_override(
        &mut self,
        root: &ParsedObject,
        list: FieldLinkList,
        raw: &str,
        index: usize,
        mut emit: impl FnMut(FieldLinkMember<'_>),
    ) {
        let Some((owner, name)) = raw.rsplit_once(".StandardAttribute.") else {
            return;
        };
        let Some(parts) = member_parts(owner) else {
            return;
        };
        let [(kind, owner)] = parts.as_slice() else {
            return;
        };
        if *kind != root.metadata.kind()
            || *owner != root.metadata.name()
            || !matches!(
                (list, *kind, name),
                (FieldLinkList::ChoiceParameters, K::Catalog, "Owner")
                    | (FieldLinkList::Type, K::AccountingRegister, "Account")
            )
        {
            return;
        }
        if !self.field_link_standard(root, name) {
            return;
        }
        emit(FieldLinkMember {
            standard: Some(name),
            member: ListMember {
                index: Some(index),
                kind: *kind,
                name: owner,
                path: Ok(&[root]),
            },
        });
    }
}
