//! Decode stored type descriptions independently of filesystem targets or localization.
use super::{MetadataProperty, MetadataValue, PropertyKey};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const XS: &str = "http://www.w3.org/2001/XMLSchema";
fn key_is(key: &PropertyKey, namespace: &str, name: &str) -> bool {
    key.namespace.as_deref() == Some(namespace) && key.name == name
}
fn text(value: &MetadataValue) -> Option<&str> {
    match value {
        MetadataValue::Text(text)
        | MetadataValue::QualifiedText { text, .. }
        | MetadataValue::TypedText { text, .. } => Some(text),
        _ => None,
    }
}

/// Match each group by expanded primitive name, independently of the member order.
pub struct TypeDescription<'a> {
    pub members: Vec<&'a PropertyKey>,
    pub qualifiers: BTreeMap<&'static str, Qualifier<'a>>,
    pub complete: bool,
}

impl<'a> TypeDescription<'a> {
    #[must_use]
    pub fn parse(field: &'a MetadataProperty) -> Option<Self> {
        let MetadataValue::Record(fields) = &field.value else {
            return None;
        };
        let mut qualifiers = BTreeMap::new();
        let mut keys = BTreeSet::new();
        let mut members = Vec::new();
        let mut complete = field.qualifiers.is_empty();
        for child in fields {
            if !child.qualifiers.is_empty() {
                return None;
            }
            if key_is(&child.key, CORE, "Type") || key_is(&child.key, CORE, "TypeSet") {
                let MetadataValue::QualifiedText { key, .. } = &child.value else {
                    return None;
                };
                members.push(key);
                let unique = keys.insert((key.namespace.as_deref(), key.name.as_str()));
                complete &= unique
                    && qualifiers.is_empty()
                    && !(child.key.name == "TypeSet" && key.namespace.as_deref() == Some(XS));
            } else {
                let qualifier = parse_qualifier(child)?;
                complete &= qualifier.constraints.is_some();
                if qualifiers.insert(qualifier.primitive, qualifier).is_some() {
                    return None;
                }
            }
        }
        if keys.is_empty()
            || qualifiers
                .keys()
                .any(|name| !keys.contains(&(Some(XS), *name)))
        {
            return None;
        }
        Some(Self {
            members,
            complete: complete && !qualifiers.is_empty(),
            qualifiers,
        })
    }
}

/// Only explicit, complete groups have machine-readable dimensions. The existing detail
/// caption can also describe a partial group without supplying any missing defaults.
pub struct Qualifier<'a> {
    primitive: &'static str,
    pub field: &'a MetadataProperty,
    pub constraints: Option<Constraints<'a>>,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Constraints<'a> {
    String {
        length: u32,
        allowed_length: &'a str,
    },
    Number {
        digits: u32,
        fraction_digits: u32,
        allowed_sign: &'a str,
    },
    Date {
        date_fractions: &'a str,
    },
}

fn constraints<'a>(primitive: &str, values: &BTreeMap<&str, &'a str>) -> Option<Constraints<'a>> {
    let number = |name: &str| {
        let raw = values.get(name)?;
        if !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        raw.parse::<u32>().ok()
    };
    match primitive {
        "string" => {
            let length = number("Length")?;
            let allowed_length = *values.get("AllowedLength")?;
            (i32::try_from(length).is_ok() && matches!(allowed_length, "Variable" | "Fixed"))
                .then_some(Constraints::String {
                    length,
                    allowed_length,
                })
        }
        "decimal" => {
            let digits = number("Digits")?;
            let fraction_digits = number("FractionDigits")?;
            let allowed_sign = *values.get("AllowedSign")?;
            ((1..=38).contains(&digits)
                && fraction_digits <= digits
                && matches!(allowed_sign, "Any" | "Nonnegative"))
            .then_some(Constraints::Number {
                digits,
                fraction_digits,
                allowed_sign,
            })
        }
        "dateTime" => {
            let date_fractions = *values.get("DateFractions")?;
            matches!(date_fractions, "Date" | "DateTime" | "Time")
                .then_some(Constraints::Date { date_fractions })
        }
        _ => None,
    }
}

/// A closed list prevents future or foreign constraints from being hidden in a compact row.
fn parse_qualifier(field: &MetadataProperty) -> Option<Qualifier<'_>> {
    if field.key.namespace.as_deref() != Some(CORE) {
        return None;
    }
    let (primitive, names): (_, &[&str]) = match field.key.name.as_str() {
        "StringQualifiers" => ("string", &["Length", "AllowedLength"]),
        "NumberQualifiers" => ("decimal", &["Digits", "FractionDigits", "AllowedSign"]),
        "DateQualifiers" => ("dateTime", &["DateFractions"]),
        "BinaryDataQualifiers" => ("base64Binary", &["Length", "AllowedLength"]),
        _ => return None,
    };
    let MetadataValue::Record(fields) = &field.value else {
        return None;
    };
    let mut values = BTreeMap::new();
    for child in fields {
        let name = child.key.name.as_str();
        let raw = text(&child.value)?;
        if !child.qualifiers.is_empty()
            || child.key.namespace.as_deref() != Some(CORE)
            || !names.contains(&name)
            || raw.trim().is_empty()
            || values.insert(name, raw).is_some()
        {
            return None;
        }
    }
    (!fields.is_empty()).then(|| Qualifier {
        primitive,
        field,
        constraints: constraints(primitive, &values),
    })
}
