//! Bind explicit characteristic fields to their declared source, not runtime values.
use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, MD, READABLE, Row, member_parts,
    own_fields::scalar,
};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::ParsedObject,
    metadata_rename::validate_name,
    metadata_workspace::ProjectSession,
};
use std::collections::HashMap;

const GROUPS: [&str; 2] = ["CharacteristicTypes", "CharacteristicValues"];
const KEYS: [[&str; 5]; 2] = [
    [
        "KeyField",
        "TypesFilterField",
        "TypesFilterValue",
        "DataPathField",
        "MultipleValuesUseField",
    ],
    [
        "ObjectField",
        "TypeField",
        "ValueField",
        "MultipleValuesKeyField",
        "MultipleValuesOrderField",
    ],
];
#[must_use]
pub const fn supports_characteristic_fields(kind: K) -> bool {
    matches!(kind, K::Document | K::Catalog | K::ChartOfCalculationTypes)
}
#[must_use]
pub fn is_characteristic_field(name: &str) -> bool {
    name != "TypesFilterValue" && (KEYS[0].contains(&name) || KEYS[1].contains(&name))
}
pub struct CharacteristicField<'a> {
    pub row: usize,
    pub group: usize,
    pub field: usize,
    /// A standard selector navigates to its explicitly declared source card.
    pub standard: Option<&'a str>,
    pub member: ListMember<'a>,
}

fn key(field: &MetadataProperty, name: &str) -> bool {
    field.key.namespace.as_deref() == Some(READABLE) && field.key.name == name
}
fn record(field: &MetadataProperty) -> Option<&[MetadataProperty]> {
    match &field.value {
        MetadataValue::Record(fields) => Some(fields),
        _ => None,
    }
}
fn characteristic_groups(row: &MetadataProperty) -> Option<&[MetadataProperty]> {
    let groups = record(row)?;
    (key(row, "Characteristic")
        && row.qualifiers.is_empty()
        && groups.len() == GROUPS.len()
        && groups.iter().zip(GROUPS).all(|(g, name)| key(g, name)))
    .then_some(groups)
}
fn group_source(group: &MetadataProperty, number: usize) -> Option<(&str, &[MetadataProperty])> {
    let [(qualifier, source)] = group.qualifiers.as_slice() else {
        return None;
    };
    if qualifier.namespace.is_some()
        || qualifier.name != "from"
        || source.len() > MAX_MEMBER_PATH_BYTES
    {
        return None;
    }
    let fields = record(group)?;
    if fields.len() != KEYS[number].len()
        || !fields
            .iter()
            .zip(KEYS[number])
            .all(|(f, name)| key(f, name))
    {
        return None;
    }
    Some((source, fields))
}
const fn allowed_source(group: usize, parts: &[(K, &str)]) -> bool {
    match group {
        0 => matches!(
            parts,
            [(K::Catalog | K::ChartOfCharacteristicTypes, _)]
                | [(K::Catalog, _), (K::TabularSection, _)]
        ),
        1 => matches!(
            parts,
            [(K::InformationRegister, _)]
                | [
                    (K::Catalog | K::Document | K::ChartOfCalculationTypes, _),
                    (K::TabularSection, _)
                ]
        ),
        _ => false,
    }
}
fn own_kind(group: usize, field: usize, parts: &[(K, &str)], class: &str) -> Option<K> {
    match (group, field, parts, class) {
        (0, 0 | 1, [(K::Catalog, _), (K::TabularSection, _)], "Attribute")
        | (1, 1 | 2, [(_, _), (K::TabularSection, _)], "Attribute") => Some(K::Attribute),
        (1, 0 | 1, [(K::InformationRegister, _)], "Dimension") => Some(K::Dimension),
        (1, 2, [(K::InformationRegister, _)], "Resource") => Some(K::Resource),
        _ => None,
    }
}
fn standard_allowed(group: usize, field: usize, parts: &[(K, &str)], name: &str) -> bool {
    matches!(
        (group, field, parts, name),
        (
            0,
            0,
            [(K::Catalog | K::ChartOfCharacteristicTypes, _)],
            "Ref"
        ) | (
            0,
            0 | 1 | 3,
            [(K::Catalog, _), (K::TabularSection, _)],
            "Ref"
        ) | (0, 1, [(K::Catalog, _)], "Parent")
            | (0, 1, [(K::ChartOfCharacteristicTypes, _)], "DeletionMark")
            | (1, 0, [(_, _), (K::TabularSection, _)], "Ref")
    )
}
fn exact_list(root: &ParsedObject, rows: &[MetadataProperty]) -> bool {
    let Some(properties) = root.properties.as_deref() else {
        return false;
    };
    let mut matching = properties.iter().filter(|p| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == "Characteristics"
    });
    let Some(property) = matching.next() else {
        return false;
    };
    matching.next().is_none()
        && property.property.qualifiers.is_empty()
        && record(&property.property) == Some(rows)
}

impl ProjectSession {
    pub fn characteristic_fields(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(CharacteristicField<'_>),
    ) {
        if fields.is_empty()
            || fields.len() > MAX_MEMBERS
            || self.project().configuration().project_type() != ProjectType::Configuration
        {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        if !supports_characteristic_fields(kind) {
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
        if !exact_list(root, fields) {
            return;
        }
        let rows = self.characteristic_rows(fields);
        if rows.is_empty() {
            return;
        }
        self.resolve_rows(id, kind, &rows, &mut |member| {
            let Some(index) = member.index else { return };
            let (row, group, field) = (index / 10, index % 10 / 5, index % 5);
            let Some(value) = fields
                .get(row)
                .and_then(record)
                .and_then(|groups| groups.get(group))
                .and_then(record)
                .and_then(|items| items.get(field))
                .map(|f| &f.value)
            else {
                return;
            };
            let MetadataValue::Text(raw) = value else {
                return;
            };
            let standard = raw.rsplit_once(".StandardAttribute.").map(|(_, name)| name);
            emit(CharacteristicField {
                row,
                group,
                field,
                standard,
                member,
            });
        });
    }

    fn characteristic_rows<'a>(&mut self, fields: &'a [MetadataProperty]) -> Vec<Row<'a>> {
        let mut rows = Vec::new();
        let mut parent_available = HashMap::new();
        for (ri, row) in fields.iter().enumerate() {
            let Some(groups) = characteristic_groups(row) else {
                continue;
            };
            for (gi, group) in groups.iter().enumerate() {
                let Some((source, items)) = group_source(group, gi) else {
                    continue;
                };
                let Some(parts) = member_parts(source) else {
                    continue;
                };
                if !allowed_source(gi, &parts) {
                    continue;
                }
                for (fi, field) in items.iter().enumerate() {
                    if !is_characteristic_field(&field.key.name) || !field.qualifiers.is_empty() {
                        continue;
                    }
                    let MetadataValue::Text(raw) = &field.value else {
                        continue;
                    };
                    if raw.len() > MAX_MEMBER_PATH_BYTES {
                        continue;
                    }
                    let Some((class, name)) = raw
                        .strip_prefix(source)
                        .and_then(|tail| tail.strip_prefix('.'))
                        .and_then(|tail| tail.split_once('.'))
                    else {
                        continue;
                    };
                    if validate_name(name).is_err() {
                        continue;
                    }
                    let mut target = parts.clone();
                    if class == "StandardAttribute" {
                        if !standard_allowed(gi, fi, &parts, name) {
                            continue;
                        }
                        if name == "Parent"
                            && !*parent_available
                                .entry(parts[0].1)
                                .or_insert_with(|| self.characteristic_parent_available(parts[0].1))
                        {
                            continue;
                        }
                    } else {
                        let Some(kind) = own_kind(gi, fi, &parts, class) else {
                            continue;
                        };
                        target.push((kind, name));
                    }
                    if rows.len() == MAX_MEMBERS {
                        return Vec::new();
                    }
                    rows.push(Row {
                        index: Some(ri * 10 + gi * 5 + fi),
                        parts: target,
                    });
                }
            }
        }
        rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        rows
    }

    fn characteristic_parent_available(&mut self, name: &str) -> bool {
        let id = ObjectId::from_parts(None, K::Catalog.as_str(), name);
        let Some(parsed) = self.list_owner(&id) else {
            return false;
        };
        if self.verify_source(&id).is_err() {
            return false;
        }
        parsed
            .canonical_root(&id)
            .is_some_and(|root| matches!(scalar(root, "Hierarchical"), Ok(Some("true" | "1"))))
    }
}
