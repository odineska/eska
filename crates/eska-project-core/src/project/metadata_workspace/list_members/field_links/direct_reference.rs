//! Exact named reference declarations in verified own metadata fields.
use super::super::{
    CFG, CORE, K, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, MD, RootBatchKinds, Row, collision_key,
};
use crate::project::{
    designer_source::{LogicalLocation, identity_parts},
    metadata_edit::types::REFERENCE_TYPES,
    metadata_model::{
        MetadataProperty, MetadataValue, ObjectId, type_description::TypeDescription,
    },
    metadata_rename::validate_name,
};
use std::collections::HashSet;

const fn tabular_attribute_owner(kind: K) -> bool {
    matches!(
        kind,
        K::Catalog
            | K::Document
            | K::Report
            | K::DataProcessor
            | K::BusinessProcess
            | K::ExchangePlan
            | K::ChartOfAccounts
            | K::ChartOfCalculationTypes
            | K::ChartOfCharacteristicTypes
    )
}

pub(super) fn scope(parts: &[LogicalLocation]) -> bool {
    matches!(parts,
        [owner, attr] if (tabular_attribute_owner(owner.kind) || owner.kind == K::Task) && attr.kind == K::Attribute
    ) || matches!(parts,
        [owner, field] if matches!(
            (owner.kind, field.kind),
            (K::InformationRegister | K::AccumulationRegister, K::Dimension | K::Resource | K::Attribute)
                | (K::AccountingRegister, K::Dimension | K::Attribute)
        )
    ) || matches!(parts,
        [owner, table, attr] if tabular_attribute_owner(owner.kind)
            && table.kind == K::TabularSection && attr.kind == K::Attribute
    )
}

/// Dynamic type sets, unknown mixed shapes and other owners retain their previous presentation.
#[must_use]
pub fn direct_reference_type_profile(id: &ObjectId) -> bool {
    identity_parts(id).is_ok_and(|parts| scope(&parts))
}

// Choose the exact observed type vocabulary, not a heuristic based on a suffix.
fn named_reference(reference: &MetadataProperty) -> Option<(K, &str)> {
    if reference.key.namespace.as_deref() != Some(CORE) || reference.key.name != "Type" {
        return None;
    }
    let MetadataValue::QualifiedText { key, .. } = &reference.value else {
        return None;
    };
    if key.namespace.as_deref() != Some(CFG) {
        return None;
    }
    let (family, name) = key.name.split_once('.')?;
    let (_, tag) = REFERENCE_TYPES
        .iter()
        .find(|(prefix, _)| *prefix == family)?;
    Some((K::from_xml_tag(tag).ok()?, name))
}

/// A single explicitly named set links to its declaration, not its expanded types.
fn named_type_set(field: &MetadataProperty) -> Option<(K, &str)> {
    if field.key.namespace.as_deref() != Some(CORE) || field.key.name != "TypeSet" {
        return None;
    }
    let MetadataValue::QualifiedText { key, .. } = &field.value else {
        return None;
    };
    if key.namespace.as_deref() != Some(CFG) {
        return None;
    }
    let (family, name) = key.name.split_once('.')?;
    let kind = match family {
        "DefinedType" => K::DefinedType,
        "Characteristic" => K::ChartOfCharacteristicTypes,
        _ => return None,
    };
    Some((kind, name))
}

fn primitive(field: &MetadataProperty) -> bool {
    field.key.namespace.as_deref() == Some(CORE)
        && field.key.name == "Type"
        && matches!(&field.value, MetadataValue::QualifiedText { key, .. }
            if key.namespace.as_deref() == Some("http://www.w3.org/2001/XMLSchema")
                && matches!(key.name.as_str(), "string" | "decimal" | "dateTime" | "boolean"))
}

fn qualifier_shape(field: &MetadataProperty) -> bool {
    field.key.namespace.as_deref() == Some(CORE)
        && matches!(
            field.key.name.as_str(),
            "StringQualifiers" | "NumberQualifiers" | "DateQualifiers"
        )
}

/// Explicit declarations only; a single named set is not a dynamic family.
fn candidate(field: &MetadataProperty) -> Option<(&[MetadataProperty], bool)> {
    if field.key.namespace.as_deref() != Some(MD) || field.key.name != "Type" {
        return None;
    }
    let MetadataValue::Record(fields) = &field.value else {
        return None;
    };
    if let [reference] = fields.as_slice()
        && named_type_set(reference).is_some()
    {
        return Some((fields, false));
    }
    if !fields.is_empty() && fields.iter().all(|field| named_reference(field).is_some()) {
        return Some((fields, false));
    }
    let mut named = false;
    let mut constrained = false;
    for row in fields {
        if named_reference(row).is_some() {
            named = true;
        } else if primitive(row) {
            constrained |= matches!(&row.value, MetadataValue::QualifiedText { key, .. } if key.name != "boolean");
        } else if !qualifier_shape(row) {
            return None;
        }
    }
    (named && constrained).then_some((fields, true))
}

fn complete_mixed(field: &MetadataProperty, fields: &[MetadataProperty]) -> bool {
    let Some(description) = TypeDescription::parse(field) else {
        return false;
    };
    description.complete && fields.iter().all(|row| {
        if primitive(row) {
            let MetadataValue::QualifiedText { key, text } = &row.value else { return false };
            text.trim() == text && text.contains(':') && text.len() <= MAX_MEMBER_PATH_BYTES
                && (key.name == "boolean" || description.qualifiers.contains_key(key.name.as_str()))
        } else if qualifier_shape(row) {
            matches!(&row.value, MetadataValue::Record(leaves) if leaves.iter().all(|leaf| matches!(leaf.value, MetadataValue::Text(_))))
        } else {
            true
        }
    })
}

/// The shape alone suppresses generic IDE fallback, including malformed qualifiers.
#[must_use]
pub fn is_direct_reference_type_candidate(field: &MetadataProperty) -> bool {
    candidate(field).is_some()
}

/// Root declarations have a separate verified owner path; this is not an
/// extension of the inline field-owner rule.
#[must_use]
pub const fn root_type_members_profile(kind: K) -> bool {
    matches!(
        kind,
        K::DefinedType | K::Constant | K::SessionParameter | K::ChartOfCharacteristicTypes
    )
}

/// Directly enumerated named references and supported primitives. Only the
/// observed constant profile also permits a single named defined type.
#[must_use]
pub fn is_root_type_members_candidate(kind: K, field: &MetadataProperty) -> bool {
    root_type_members_profile(kind) && candidate(field).is_some_and(|(rows, _)| {
        rows.iter().any(|row| named_reference(row).is_some())
            || (kind == K::Constant && matches!(rows, [row] if named_type_set(row).is_some_and(|(target, _)| target == K::DefinedType)))
    })
}

fn target(reference: &MetadataProperty) -> Option<(K, &str)> {
    let (kind, name) = named_reference(reference).or_else(|| named_type_set(reference))?;
    let MetadataValue::QualifiedText { text, .. } = &reference.value else {
        return None;
    };
    (reference.qualifiers.is_empty()
        && text.len() <= MAX_MEMBER_PATH_BYTES
        && text.trim() == text
        && text.contains(':')
        && validate_name(name).is_ok())
    .then_some((kind, name))
}

pub(super) enum Selection<'a> {
    Single(Row<'a>),
    Multiple(Vec<Row<'a>>),
}

impl<'a> Selection<'a> {
    /// Reuse the bounded canonical root summaries for multi-target types.
    pub(super) fn batch_kinds(&self) -> RootBatchKinds {
        let multiple = |kind| {
            self.rows()
                .iter()
                .filter(|row| row.parts[0].0 == kind)
                .nth(1)
                .is_some()
        };
        RootBatchKinds {
            documents: multiple(K::Document),
            catalogs: multiple(K::Catalog),
        }
    }

    pub(super) fn rows(&self) -> &[Row<'a>] {
        match self {
            Self::Single(row) => std::slice::from_ref(row),
            Self::Multiple(rows) => rows,
        }
    }
}

pub(super) fn selection(field: &MetadataProperty) -> Option<Selection<'_>> {
    let (fields, mixed) = candidate(field)?;
    if !field.qualifiers.is_empty()
        || fields.len() > MAX_MEMBERS
        || (mixed && !complete_mixed(field, fields))
    {
        return None;
    }
    if let [reference] = fields {
        return Some(Selection::Single(Row {
            index: Some(0),
            parts: vec![target(reference)?],
        }));
    }
    let mut rows = Vec::with_capacity(fields.len());
    let mut seen = HashSet::with_capacity(fields.len());
    for (index, reference) in fields.iter().enumerate() {
        if mixed && (primitive(reference) || qualifier_shape(reference)) {
            continue;
        }
        let (kind, name) = target(reference)?;
        if !seen.insert((kind, collision_key(name))) {
            return None;
        }
        rows.push(Row {
            index: Some(index),
            parts: vec![(kind, name)],
        });
    }
    // Group by metadata family once for root-declaration validation. Original XML
    // order remains encoded in the row index, independent of resolution order.
    rows.sort_unstable_by_key(|row| row.parts[0]);
    Some(Selection::Multiple(rows))
}
