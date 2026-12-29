//! Named enum values saved in a field's `FillValue` are navigation, not type validation.
use super::{K, ListMember, MD, MemberIssue, READABLE, XSI, inline_path, member_parts};
use crate::project::{
    metadata_model::{MetadataProperty, MetadataValue},
    metadata_parser::ParsedObject,
    metadata_workspace::ProjectSession,
};

/// Recognize the observed typed named-value family even if its wrapper is malformed.
/// `EmptyRef`, predefined items, and opaque values keep their independent paths.
#[must_use]
pub fn is_enum_fill_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "FillValue"
        && matches!(&field.value, MetadataValue::TypedText { text, key }
            if key.namespace.as_deref() == Some(READABLE) && key.name == "DesignTimeRef"
                && text.trim().starts_with("Enum.")
                && text.trim().split('.').nth(2) == Some("EnumValue"))
}

pub(super) fn parts(field: &MetadataProperty) -> Option<Vec<(K, &str)>> {
    if field.key.namespace.as_deref() != Some(MD) || !is_enum_fill_candidate(field) {
        return None;
    }
    let [(attr, _)] = field.qualifiers.as_slice() else {
        return None;
    };
    if attr.namespace.as_deref() != Some(XSI) || attr.name != "type" {
        return None;
    }
    let MetadataValue::TypedText { text, .. } = &field.value else {
        return None;
    };
    let parts = member_parts(text)?;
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
