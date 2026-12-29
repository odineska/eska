//! Scalar named enum choice parameters are saved values, not choice-filter execution.
use super::super::Row;
use super::{K, MAX_MEMBERS, XSI, collision_key, design_fill, member_parts};
use crate::project::{
    metadata_edit::choice_links,
    metadata_model::{MetadataProperty, MetadataValue},
};
use std::collections::HashMap;

const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";

/// Separate direct scalar values from fixed arrays and other typed reference contexts.
#[must_use]
pub fn is_choice_enum_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "value" && design_fill::is_named_enum_value(field)
}

fn loose_name(row: &MetadataProperty) -> Option<&str> {
    if row.key.name != "item" {
        return None;
    }
    row.qualifiers.iter().find_map(|(key, value)| {
        (key.namespace.is_none() && key.name == "name").then_some(value.as_str())
    })
}

fn scalar(row: &MetadataProperty) -> Option<Vec<(K, &str)>> {
    if row.key.namespace.as_deref() != Some(APP) || row.qualifiers.len() != 1 {
        return None;
    }
    if !choice_links::valid_name(loose_name(row)?) {
        return None;
    }
    let MetadataValue::Record(children) = &row.value else {
        return None;
    };
    let [value] = children.as_slice() else {
        return None;
    };
    if value.key.namespace.as_deref() != Some(APP) || !is_choice_enum_candidate(value) {
        return None;
    }
    let [(attr, _)] = value.qualifiers.as_slice() else {
        return None;
    };
    if attr.namespace.as_deref() != Some(XSI) || attr.name != "type" {
        return None;
    }
    let parts = member_parts(design_fill::typed_design_raw(value)?)?;
    matches!(parts.as_slice(), [(K::Enum, _), (K::EnumValue, _)]).then_some(parts)
}

/// Retain original row indices and require a unique parameter name even among malformed rows.
pub(super) fn rows(provided: &[MetadataProperty]) -> Vec<Row<'_>> {
    if provided.len() > MAX_MEMBERS {
        return Vec::new();
    }
    let mut rows: Vec<_> = provided
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            Some(Row {
                index: Some(index),
                parts: scalar(row)?,
            })
        })
        .collect();
    if !rows.is_empty() && provided.len() > 1 {
        let mut names = HashMap::new();
        for name in provided.iter().filter_map(loose_name) {
            *names.entry(collision_key(name)).or_insert(0_usize) += 1;
        }
        rows.retain(|row| {
            row.index
                .and_then(|index| provided.get(index))
                .and_then(loose_name)
                .is_some_and(|name| names.get(&collision_key(name)) == Some(&1))
        });
    }
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    rows
}
