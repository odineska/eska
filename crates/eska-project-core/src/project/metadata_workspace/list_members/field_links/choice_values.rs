//! Named enum choices in scalar values and proven fixed arrays are saved references, not execution.
use super::super::Row;
use super::{K, MAX_MEMBERS, XSI, collision_key, design_fill, member_parts};
use crate::project::{
    metadata_edit::choice_links,
    metadata_model::{MetadataProperty, MetadataValue},
};
use std::collections::HashMap;

const APP: &str = "http://v8.1c.ru/8.2/managed-application/core";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const STRIDE: usize = MAX_MEMBERS + 1;

/// An original row and optional array member, without allocating a parallel lookup table.
#[derive(Clone, Copy)]
pub struct ChoiceValueLocation {
    pub row: usize,
    pub element: Option<usize>,
}

impl ChoiceValueLocation {
    const fn encode(row: usize, element: Option<usize>) -> usize {
        row * STRIDE
            + match element {
                Some(index) => index + 1,
                None => 0,
            }
    }

    pub(super) const fn decode(index: usize) -> Self {
        Self {
            row: index / STRIDE,
            element: (index % STRIDE).checked_sub(1),
        }
    }
}

/// Separate direct scalar values from fixed arrays and other typed reference contexts.
#[must_use]
pub fn is_choice_enum_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "value" && design_fill::is_named_enum_value(field)
}

/// Lexical candidate for blocking generic fallback, not proof of the array's `QName`.
#[must_use]
pub fn is_choice_array_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "value"
        && matches!(field.value, MetadataValue::Record(_))
        && field.qualifiers.iter().any(|(key, raw)| {
            key.namespace.as_deref() == Some(XSI)
                && key.name == "type"
                && raw.trim().rsplit(':').next() == Some("FixedArray")
        })
}

#[must_use]
pub fn is_choice_array_enum_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "Value" && design_fill::is_named_enum_value(field)
}

fn loose_name(row: &MetadataProperty) -> Option<&str> {
    if row.key.name != "item" {
        return None;
    }
    row.qualifiers.iter().find_map(|(key, value)| {
        (key.namespace.is_none() && key.name == "name").then_some(value.as_str())
    })
}

fn sole_type(field: &MetadataProperty) -> bool {
    matches!(field.qualifiers.as_slice(), [(key, _)] if key.namespace.as_deref() == Some(XSI) && key.name == "type")
}

fn enum_parts(value: &MetadataProperty) -> Option<Vec<(K, &str)>> {
    if !sole_type(value) || !design_fill::is_named_enum_value(value) {
        return None;
    }
    let parts = member_parts(design_fill::typed_design_raw(value)?)?;
    matches!(parts.as_slice(), [(K::Enum, _), (K::EnumValue, _)]).then_some(parts)
}

fn row_value(row: &MetadataProperty) -> Option<&MetadataProperty> {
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
    (value.key.namespace.as_deref() == Some(APP) && value.key.name == "value").then_some(value)
}

/// Retain original row/member indices and unique parameter names.
/// The array's resolved namespace is checked separately against parser evidence.
pub(super) fn rows(provided: &[MetadataProperty]) -> Vec<Row<'_>> {
    if provided.len() > MAX_MEMBERS {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for (index, row) in provided.iter().enumerate() {
        let Some(value) = row_value(row) else {
            continue;
        };
        if let Some(parts) = enum_parts(value) {
            rows.push(Row {
                index: Some(ChoiceValueLocation::encode(index, None)),
                parts,
            });
        } else if is_choice_array_candidate(value)
            && sole_type(value)
            && let MetadataValue::Record(elements) = &value.value
            && elements.len() <= MAX_MEMBERS
            && elements
                .iter()
                .all(|el| el.key.namespace.as_deref() == Some(CORE) && el.key.name == "Value")
        {
            for (position, element) in elements.iter().enumerate() {
                if let Some(parts) = enum_parts(element) {
                    rows.push(Row {
                        index: Some(ChoiceValueLocation::encode(index, Some(position))),
                        parts,
                    });
                    if rows.len() > MAX_MEMBERS {
                        return Vec::new();
                    }
                }
            }
        }
        if rows.len() > MAX_MEMBERS {
            return Vec::new();
        }
    }
    if !rows.is_empty() && provided.len() > 1 {
        let mut names = HashMap::new();
        for name in provided.iter().filter_map(loose_name) {
            *names.entry(collision_key(name)).or_insert(0_usize) += 1;
        }
        rows.retain(|row| {
            row.index
                .map(ChoiceValueLocation::decode)
                .and_then(|loc| provided.get(loc.row))
                .and_then(loose_name)
                .is_some_and(|name| names.get(&collision_key(name)) == Some(&1))
        });
    }
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    rows
}
