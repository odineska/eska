//! Exact single named reference declarations in ordinary catalog/document and register fields.
use super::super::{CFG, CORE, K, MAX_MEMBER_PATH_BYTES, MD};
use crate::project::{
    designer_source::{LogicalLocation, identity_parts},
    metadata_edit::types::REFERENCE_TYPES,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_rename::validate_name,
};

pub(super) fn scope(parts: &[LogicalLocation]) -> bool {
    matches!(parts,
        [owner, attr] if matches!(owner.kind, K::Catalog | K::Document) && attr.kind == K::Attribute
    ) || matches!(parts,
        [owner, field] if matches!(
            (owner.kind, field.kind),
            (K::InformationRegister, K::Dimension | K::Resource | K::Attribute)
                | (K::AccumulationRegister | K::AccountingRegister, K::Dimension | K::Attribute)
        )
    ) || matches!(parts,
        [owner, table, attr] if matches!(owner.kind, K::Catalog | K::Document)
            && table.kind == K::TabularSection && attr.kind == K::Attribute
    )
}

/// Other declared types, type sets, composites and owners retain their previous presentation.
#[must_use]
pub fn direct_reference_type_profile(id: &ObjectId) -> bool {
    identity_parts(id).is_ok_and(|parts| scope(&parts))
}

// Choose the exact observed type vocabulary, not a heuristic based on a suffix.
fn candidate(field: &MetadataProperty) -> Option<(&MetadataProperty, K, &str)> {
    if field.key.namespace.as_deref() != Some(MD) || field.key.name != "Type" {
        return None;
    }
    let MetadataValue::Record(fields) = &field.value else {
        return None;
    };
    let [reference] = fields.as_slice() else {
        return None;
    };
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
    Some((reference, K::from_xml_tag(tag).ok()?, name))
}

/// The shape alone suppresses generic IDE fallback, including malformed qualifiers.
#[must_use]
pub fn is_direct_reference_type_candidate(field: &MetadataProperty) -> bool {
    candidate(field).is_some()
}

pub(super) fn selection(field: &MetadataProperty) -> Option<(K, &str)> {
    let (reference, kind, name) = candidate(field)?;
    let MetadataValue::QualifiedText { text, .. } = &reference.value else {
        return None;
    };
    (field.qualifiers.is_empty()
        && reference.qualifiers.is_empty()
        && text.len() <= MAX_MEMBER_PATH_BYTES
        && text.trim() == text
        && text.contains(':')
        && validate_name(name).is_ok())
    .then_some((kind, name))
}
