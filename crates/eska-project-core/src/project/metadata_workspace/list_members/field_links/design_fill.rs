//! Saved named enum values and explicit empty references are separate read projections.
use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MD, MemberIssue, READABLE, XSI, inline_path, member_parts,
};
use crate::project::{
    metadata_model::{MetadataProperty, MetadataValue},
    metadata_parser::ParsedObject,
    metadata_rename::validate_name,
    metadata_workspace::ProjectSession,
};

fn typed_raw(field: &MetadataProperty) -> Option<&str> {
    if field.key.name != "FillValue" {
        return None;
    }
    match &field.value {
        MetadataValue::TypedText { text, key }
            if key.namespace.as_deref() == Some(READABLE) && key.name == "DesignTimeRef" =>
        {
            Some(text)
        }
        _ => None,
    }
}

fn strict_raw(field: &MetadataProperty) -> Option<&str> {
    if field.key.namespace.as_deref() != Some(MD) {
        return None;
    }
    let [(attr, _)] = field.qualifiers.as_slice() else {
        return None;
    };
    if attr.namespace.as_deref() != Some(XSI) || attr.name != "type" {
        return None;
    }
    let raw = typed_raw(field)?;
    (raw.len() <= MAX_MEMBER_PATH_BYTES).then_some(raw)
}

/// Recognize the observed typed named-value family even if its wrapper is malformed.
#[must_use]
pub fn is_enum_fill_candidate(field: &MetadataProperty) -> bool {
    typed_raw(field).is_some_and(|raw| {
        let raw = raw.trim();
        raw.starts_with("Enum.") && raw.split('.').nth(2) == Some("EnumValue")
    })
}

fn empty_kind(tag: &str) -> bool {
    matches!(
        tag,
        "Catalog"
            | "Enum"
            | "ChartOfCharacteristicTypes"
            | "ChartOfAccounts"
            | "Document"
            | "BusinessProcess"
    )
}

/// Only the observed saved empty-reference families; other references keep their own paths.
#[must_use]
pub fn is_empty_fill_candidate(field: &MetadataProperty) -> bool {
    typed_raw(field).is_some_and(|raw| {
        let mut tokens = raw.trim().split('.');
        tokens.next().is_some_and(empty_kind) && tokens.nth(1) == Some("EmptyRef")
    })
}

/// The explicit marker is a saved empty literal, not a resolved metadata target.
/// No descriptor I/O or runtime/type-domain inference is needed for this presentation.
#[must_use]
pub fn is_empty_fill_reference(field: &MetadataProperty) -> bool {
    let Some(raw) = strict_raw(field) else {
        return false;
    };
    let mut tokens = raw.split('.');
    let (Some(tag), Some(name), Some("EmptyRef"), None) =
        (tokens.next(), tokens.next(), tokens.next(), tokens.next())
    else {
        return false;
    };
    empty_kind(tag) && validate_name(name).is_ok()
}

pub(super) fn parts(field: &MetadataProperty) -> Option<Vec<(K, &str)>> {
    let parts = member_parts(strict_raw(field)?)?;
    matches!(parts.as_slice(), [(K::Enum, _), (K::EnumValue, _)]).then_some(parts)
}

pub(super) fn matches_saved(object: &ParsedObject, provided: &MetadataProperty) -> bool {
    let Some(properties) = object.properties.as_deref() else {
        return false;
    };
    let mut matching = properties.iter().filter(|p| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == "FillValue"
    });
    matching.next().is_some_and(|p| &p.property == provided) && matching.next().is_none()
}

impl ProjectSession {
    pub(super) fn resolve_enum_fill(
        &mut self,
        parts: &[(K, &str)],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        let [(K::Enum, name), (K::EnumValue, value)] = parts else {
            return;
        };
        let declarations = self.root_declarations(K::Enum, [*name]);
        let declared = declarations
            .get(name)
            .ok_or(MemberIssue::Missing)
            .and_then(|id| id.as_ref().ok_or(MemberIssue::Unavailable));
        let parsed = declared.and_then(|id| self.member_descriptor(id));
        let path = match &parsed {
            Ok(parsed) => parsed
                .objects
                .first()
                .ok_or(MemberIssue::Unavailable)
                .and_then(|root| inline_path(parsed, root, parts)),
            Err(issue) => Err(*issue),
        };
        emit(ListMember {
            index: None,
            kind: K::EnumValue,
            name: value,
            path: path.as_deref().map_err(|issue| *issue),
        });
    }
}
