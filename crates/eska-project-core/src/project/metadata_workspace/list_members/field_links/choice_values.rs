//! Saved design-time choices in scalar values and proven fixed arrays, not execution.
use super::super::Row;
use super::{K, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, XSI, collision_key, design_fill, member_parts};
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
pub fn is_choice_value_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "value" && design_candidate(field)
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
pub fn is_choice_array_value_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "Value" && design_candidate(field)
}

fn design_candidate(field: &MetadataProperty) -> bool {
    design_fill::is_named_enum_value(field)
        || design_fill::is_empty_design_candidate(field)
        || design_fill::is_predefined_design_candidate(field)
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

#[derive(Clone, Copy)]
pub(super) enum Other<'a> {
    Empty,
    Predefined {
        kind: K,
        name: &'a str,
        value: &'a str,
    },
}

impl<'a> Other<'a> {
    pub const fn owner(self) -> Option<(K, &'a str)> {
        match self {
            Self::Empty => None,
            Self::Predefined { kind, name, .. } => Some((kind, name)),
        }
    }
}

#[derive(Default)]
pub(super) struct Choices<'a> {
    pub enums: Vec<Row<'a>>,
    pub others: Vec<(ChoiceValueLocation, Other<'a>)>,
}

impl<'a> Choices<'a> {
    pub const fn is_empty(&self) -> bool {
        self.enums.is_empty() && self.others.is_empty()
    }

    const fn len(&self) -> usize {
        self.enums.len() + self.others.len()
    }

    fn push(&mut self, value: &'a MetadataProperty, location: ChoiceValueLocation) {
        if let Some(parts) = enum_parts(value) {
            self.enums.push(Row {
                index: Some(ChoiceValueLocation::encode(location.row, location.element)),
                parts,
            });
            return;
        }
        if !sole_type(value) {
            return;
        }
        let Some(raw) =
            design_fill::typed_design_raw(value).filter(|raw| raw.len() <= MAX_MEMBER_PATH_BYTES)
        else {
            return;
        };
        if design_fill::is_empty_design_reference(raw) {
            self.others.push((location, Other::Empty));
        } else if let Some(design_fill::Selection::Predefined { kind, name, value }) =
            design_fill::predefined_selection(raw)
        {
            self.others
                .push((location, Other::Predefined { kind, name, value }));
        }
    }

    pub fn retain(&mut self, mut valid: impl FnMut(ChoiceValueLocation) -> bool) {
        self.enums.retain(|row| {
            row.index
                .map(ChoiceValueLocation::decode)
                .is_some_and(&mut valid)
        });
        self.others.retain(|(loc, _)| valid(*loc));
    }
}

/// Retain original row/member indices and unique parameter names.
/// The array's resolved namespace is checked separately against parser evidence.
pub(super) fn rows(provided: &[MetadataProperty]) -> Choices<'_> {
    if provided.len() > MAX_MEMBERS {
        return Choices::default();
    }
    let mut choices = Choices::default();
    for (index, row) in provided.iter().enumerate() {
        let Some(value) = row_value(row) else {
            continue;
        };
        if is_choice_array_candidate(value)
            && sole_type(value)
            && let MetadataValue::Record(elements) = &value.value
            && elements.len() <= MAX_MEMBERS
            && elements
                .iter()
                .all(|el| el.key.namespace.as_deref() == Some(CORE) && el.key.name == "Value")
        {
            for (position, element) in elements.iter().enumerate() {
                choices.push(
                    element,
                    ChoiceValueLocation {
                        row: index,
                        element: Some(position),
                    },
                );
                if choices.len() > MAX_MEMBERS {
                    return Choices::default();
                }
            }
        } else {
            choices.push(
                value,
                ChoiceValueLocation {
                    row: index,
                    element: None,
                },
            );
        }
        if choices.len() > MAX_MEMBERS {
            return Choices::default();
        }
    }
    if !choices.is_empty() && provided.len() > 1 {
        let mut names = HashMap::new();
        for name in provided.iter().filter_map(loose_name) {
            *names.entry(collision_key(name)).or_insert(0_usize) += 1;
        }
        choices.retain(|loc| {
            provided
                .get(loc.row)
                .and_then(loose_name)
                .is_some_and(|name| names.get(&collision_key(name)) == Some(&1))
        });
    }
    choices.enums.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    choices
}
