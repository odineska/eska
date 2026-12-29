//! Saved choice form of a concrete declared Catalog/Document reference field.
use super::{K, MD, member_parts};
use crate::project::{
    metadata_edit::types::CFG,
    metadata_model::{MetadataProperty, MetadataValue},
    metadata_parser::ParsedObject,
};
const CORE: &str = "http://v8.1c.ru/8.1/data/core";

pub(super) fn selection<'a>(
    field: &'a MetadataProperty,
    ty: &MetadataProperty,
) -> Option<Vec<(K, &'a str)>> {
    if field.key.namespace.as_deref() != Some(MD)
        || field.key.name != "ChoiceForm"
        || !field.qualifiers.is_empty()
        || ty.key.namespace.as_deref() != Some(MD)
        || ty.key.name != "Type"
        || !ty.qualifiers.is_empty()
    {
        return None;
    }
    let MetadataValue::Text(raw) = &field.value else {
        return None;
    };
    if raw.is_empty() {
        return None;
    }
    let MetadataValue::Record(fields) = &ty.value else {
        return None;
    };
    if fields
        .iter()
        .any(|f| f.key.namespace.as_deref() == Some(CORE) && f.key.name == "TypeSet")
    {
        return None;
    }
    let mut types = fields
        .iter()
        .filter(|f| f.key.namespace.as_deref() == Some(CORE) && f.key.name == "Type");
    let ty = types.next()?;
    if types.next().is_some() || !ty.qualifiers.is_empty() {
        return None;
    }
    let MetadataValue::QualifiedText { key, .. } = &ty.value else {
        return None;
    };
    if key.namespace.as_deref() != Some(CFG) {
        return None;
    }
    let (family, name) = key.name.split_once('.')?;
    let expected = match family {
        "CatalogRef" => K::Catalog,
        "DocumentRef" => K::Document,
        _ => return None,
    };
    let parts = member_parts(raw)?;
    matches!(parts.as_slice(),[(kind,owner),(K::Form,_)] if *kind==expected&&*owner==name)
        .then_some(parts)
}

pub(super) fn matches_saved(
    object: &ParsedObject,
    choice: &MetadataProperty,
    ty: &MetadataProperty,
) -> bool {
    let Some(fields) = object.properties.as_deref() else {
        return false;
    };
    let unique = |provided: &MetadataProperty| {
        let mut matching = fields.iter().filter(|p| p.property.key == provided.key);
        matching.next().is_some_and(|p| &p.property == provided) && matching.next().is_none()
    };
    unique(choice) && unique(ty)
}
