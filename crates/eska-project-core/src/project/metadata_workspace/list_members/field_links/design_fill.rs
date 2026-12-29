//! Saved named and empty design-time values are separate read projections.
use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MD, MemberIssue, READABLE, XSI, inline_path, member_parts,
};
use crate::project::{
    designer_source::identity_parts,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::{ParsedDescriptor, ParsedObject, PropertiesMode},
    metadata_rename::{same_name, validate_name},
    metadata_workspace::{ProjectSession, WorkspaceError},
};
use std::sync::Arc;

pub(super) fn typed_design_raw(field: &MetadataProperty) -> Option<&str> {
    match &field.value {
        MetadataValue::TypedText { text, key }
            if key.namespace.as_deref() == Some(READABLE) && key.name == "DesignTimeRef" =>
        {
            Some(text)
        }
        _ => None,
    }
}

fn typed_raw(field: &MetadataProperty) -> Option<&str> {
    (field.key.name == "FillValue").then_some(())?;
    typed_design_raw(field)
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
    field.key.name == "FillValue" && is_named_enum_value(field)
}

pub(super) fn is_named_enum_value(field: &MetadataProperty) -> bool {
    typed_design_raw(field).is_some_and(|raw| {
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
    field.key.name == "FillValue" && is_empty_design_candidate(field)
}

pub(super) fn is_empty_design_candidate(field: &MetadataProperty) -> bool {
    typed_design_raw(field).is_some_and(|raw| {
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
    is_empty_design_reference(raw)
}

pub(super) fn is_empty_design_reference(raw: &str) -> bool {
    let mut tokens = raw.split('.');
    let (Some(tag), Some(name), Some("EmptyRef"), None) =
        (tokens.next(), tokens.next(), tokens.next(), tokens.next())
    else {
        return false;
    };
    empty_kind(tag) && validate_name(name).is_ok()
}

fn predefined_kind(tag: &str) -> Option<K> {
    match tag {
        "Catalog" => Some(K::Catalog),
        "ChartOfAccounts" => Some(K::ChartOfAccounts),
        "ChartOfCharacteristicTypes" => Some(K::ChartOfCharacteristicTypes),
        _ => None,
    }
}

/// Recognize observed named literals independently of the field's current type.
#[must_use]
pub fn is_predefined_fill_candidate(field: &MetadataProperty) -> bool {
    field.key.name == "FillValue" && is_predefined_design_candidate(field)
}

pub(super) fn is_predefined_design_candidate(field: &MetadataProperty) -> bool {
    typed_design_raw(field).is_some_and(|raw| {
        let mut tokens = raw.trim().split('.');
        let (Some(tag), Some(_), Some(item), None) =
            (tokens.next(), tokens.next(), tokens.next(), tokens.next())
        else {
            return false;
        };
        predefined_kind(tag).is_some() && item != "EmptyRef"
    })
}

pub(super) enum Selection<'a> {
    Enum(Vec<(K, &'a str)>),
    Predefined {
        kind: K,
        name: &'a str,
        value: &'a str,
    },
}

pub(super) fn selection(field: &MetadataProperty) -> Option<Selection<'_>> {
    let raw = strict_raw(field)?;
    if is_enum_fill_candidate(field) {
        let parts = member_parts(raw)?;
        return matches!(parts.as_slice(), [(K::Enum, _), (K::EnumValue, _)])
            .then_some(Selection::Enum(parts));
    }
    predefined_selection(raw)
}

pub(super) fn predefined_selection(raw: &str) -> Option<Selection<'_>> {
    let mut tokens = raw.split('.');
    let (Some(tag), Some(name), Some(value), None) =
        (tokens.next(), tokens.next(), tokens.next(), tokens.next())
    else {
        return None;
    };
    let kind = predefined_kind(tag)?;
    (value != "EmptyRef" && validate_name(name).is_ok() && validate_name(value).is_ok())
        .then_some(Selection::Predefined { kind, name, value })
}

const fn issue(error: &WorkspaceError) -> MemberIssue {
    match error {
        WorkspaceError::MissingSource(_) => MemberIssue::Missing,
        _ => MemberIssue::Unavailable,
    }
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
    /// Resolve a saved name in the declared predefined payload without expanding its tree.
    pub(super) fn resolve_predefined_fill(
        &mut self,
        kind: K,
        name: &str,
        value: &str,
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        self.resolve_predefined_values(kind, name, std::iter::once(((), value)), |(), member| {
            emit(member);
        });
    }

    /// Read and verify the owning descriptor and its predefined payload only once
    /// per group in the current request; never retain a proof across requests.
    pub(super) fn resolve_predefined_values<'a, I: Copy>(
        &mut self,
        kind: K,
        name: &str,
        values: impl IntoIterator<Item = (I, &'a str)>,
        mut emit: impl FnMut(I, ListMember<'_>),
    ) {
        let mut values = values.into_iter().peekable();
        let Some((_, probe_name)) = values.peek() else {
            return;
        };
        let verified = self.predefined_payload(kind, name, probe_name);
        for (index, value) in values {
            match &verified {
                Ok((descriptor, parsed)) => present_predefined(
                    kind,
                    name,
                    value,
                    &descriptor.objects[0],
                    parsed,
                    |member| emit(index, member),
                ),
                Err(issue) => emit(
                    index,
                    ListMember {
                        index: None,
                        kind: K::PredefinedItem,
                        name: value,
                        path: Err(*issue),
                    },
                ),
            }
        }
    }

    fn predefined_payload(
        &mut self,
        kind: K,
        name: &str,
        probe_name: &str,
    ) -> Result<(Arc<ParsedDescriptor>, Arc<ParsedDescriptor>), MemberIssue> {
        let declarations = self.root_declarations(kind, [name]);
        let declared = declarations
            .get(name)
            .ok_or(MemberIssue::Missing)?
            .as_ref()
            .ok_or(MemberIssue::Unavailable)?;
        let descriptor = self.member_descriptor(declared)?;
        let owner = descriptor.objects.first().ok_or(MemberIssue::Unavailable)?;
        let owner_id = owner.metadata.id();
        // A probe ID identifies the physical payload even for a nested item.
        let probe = ObjectId::from_parts(Some(owner_id), K::PredefinedItem.as_str(), probe_name);
        let parsed = if let Some(parsed) = self.cached_descriptor_summary(&probe) {
            self.verify_source(&probe).map(|()| parsed)
        } else {
            self.load_predefined(owner_id, PropertiesMode::Summary)
        }
        .map_err(|error| issue(&error))?;
        Ok((descriptor, parsed))
    }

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

fn present_predefined(
    kind: K,
    name: &str,
    value: &str,
    owner: &ParsedObject,
    parsed: &ParsedDescriptor,
    mut emit: impl FnMut(ListMember<'_>),
) {
    let mut failure = |issue| {
        emit(ListMember {
            index: None,
            kind: K::PredefinedItem,
            name: value,
            path: Err(issue),
        });
    };
    let mut matching = parsed.objects.iter().filter(|object| {
        object.metadata.kind() == K::PredefinedItem && same_name(object.metadata.name(), value)
    });
    let Some(item) = matching.next() else {
        failure(MemberIssue::Missing);
        return;
    };
    if matching.next().is_some() {
        failure(MemberIssue::Unavailable);
        return;
    }
    if item.metadata.name() != value {
        failure(MemberIssue::Missing);
        return;
    }
    let valid = identity_parts(item.metadata.id()).is_ok_and(|identity| {
        let [first, rest @ ..] = identity.as_slice() else {
            return false;
        };
        first.kind == kind
            && first.name == name
            && !rest.is_empty()
            && rest
                .iter()
                .all(|part| part.kind == K::PredefinedItem && validate_name(&part.name).is_ok())
    });
    if !valid || parsed.noncanonical_ids.contains(item.metadata.id()) {
        failure(MemberIssue::Unavailable);
        return;
    }
    // The prior presentation names only the owning catalog/plan, even for nested values.
    emit(ListMember {
        index: None,
        kind: K::PredefinedItem,
        name: value,
        path: Ok(&[owner, item]),
    });
}
