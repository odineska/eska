//! Read existing field links without changing their writer or runtime semantics.
mod choice_form;
mod choice_values;
mod design_fill;
mod direct_reference;
pub use choice_values::{
    ChoiceValueLocation, is_choice_array_candidate, is_choice_array_value_candidate,
    is_choice_value_candidate,
};
pub use direct_reference::{
    direct_reference_type_profile, is_defined_type_members_candidate,
    is_direct_reference_type_candidate,
};
mod standard_links;
pub use design_fill::{
    is_empty_fill_candidate, is_empty_fill_reference, is_enum_fill_candidate,
    is_predefined_fill_candidate,
};
pub use standard_links::{
    StandardFieldLink, StandardFieldMember, is_standard_empty_candidate, standard_empty_profile,
    standard_link_list,
};

use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MAX_MEMBERS, MD, MemberIssue, READABLE, XSI,
    collision_key, member_parts, own_fields::scalar,
};
use crate::project::{
    ProjectType,
    designer_source::identity_parts,
    metadata_edit::{choice_fields::standard, choice_links},
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::{LocatedProperty, ParsedDescriptor, ParsedObject},
    metadata_rename::{same_name, validate_name},
    metadata_workspace::ProjectSession,
};

#[must_use]
pub const fn supports_field_links(kind: K) -> bool {
    matches!(kind, K::Attribute | K::Dimension | K::Resource)
}
/// Link sources share the same owner scope, but have independent row structures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldLinkList {
    Type,
    ChoiceParameters,
}
impl FieldLinkList {
    #[must_use]
    pub const fn property(self) -> &'static str {
        match self {
            Self::Type => "LinkByType",
            Self::ChoiceParameters => "ChoiceParameterLinks",
        }
    }
}

pub struct FieldLinkMember<'a> {
    pub standard: Option<&'a str>,
    pub member: ListMember<'a>,
}

/// A single source descriptor can provide both field links and saved enum values.
pub enum FieldPropertyMember<'a> {
    Link(FieldLinkList, FieldLinkMember<'a>),
    SavedFill(ListMember<'a>),
    ChoiceValue(ChoiceValueLocation, ListMember<'a>),
    ChoiceEmpty(ChoiceValueLocation),
    ChoiceForm(ListMember<'a>),
    DeclaredReference(ListMember<'a>),
}

/// Type-related selectors share the same verified field owner as links and fill values.
#[derive(Clone, Copy, Default)]
pub struct FieldTypeSelections<'a> {
    pub choice_form: Option<(&'a MetadataProperty, &'a MetadataProperty)>,
    pub declared_reference: Option<&'a MetadataProperty>,
}

fn raw_link(fields: &[MetadataProperty]) -> Option<&str> {
    let [data, index] = fields else { return None };
    let plain = |field: &MetadataProperty, name| {
        field.key.namespace.as_deref() == Some(READABLE)
            && field.key.name == name
            && field.qualifiers.is_empty()
    };
    if !plain(data, "DataPath") || !plain(index, "LinkItem") {
        return None;
    }
    match (&data.value, &index.value) {
        (MetadataValue::Text(raw), MetadataValue::Text(index))
            if raw.len() <= MAX_MEMBER_PATH_BYTES && index.parse::<u32>().is_ok() =>
        {
            Some(raw)
        }
        _ => None,
    }
}
fn matched_record<'a>(
    current: &'a ParsedObject,
    name: &str,
    fields: &[MetadataProperty],
) -> Option<&'a LocatedProperty> {
    let properties = current.properties.as_deref()?;
    let mut matching = properties
        .iter()
        .filter(|p| p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == name);
    let field = matching.next()?;
    (matching.next().is_none()
        && field.property.qualifiers.is_empty()
        && matches!(&field.property.value, MetadataValue::Record(rows) if rows == fields))
    .then_some(field)
}

fn matches_record(current: &ParsedObject, name: &str, fields: &[MetadataProperty]) -> bool {
    matched_record(current, name, fields).is_some()
}

fn choice_row(row: &MetadataProperty) -> Option<(&str, &str)> {
    if row.key.namespace.as_deref() != Some(READABLE)
        || row.key.name != "Link"
        || !row.qualifiers.is_empty()
    {
        return None;
    }
    let MetadataValue::Record(fields) = &row.value else {
        return None;
    };
    let [name, data, change] = fields.as_slice() else {
        return None;
    };
    let plain = |field: &MetadataProperty, key| {
        field.key.namespace.as_deref() == Some(READABLE)
            && field.key.name == key
            && field.qualifiers.is_empty()
    };
    if !plain(name, "Name")
        || !plain(change, "ValueChange")
        || data.key.namespace.as_deref() != Some(READABLE)
        || data.key.name != "DataPath"
    {
        return None;
    }
    let [(attr, _)] = data.qualifiers.as_slice() else {
        return None;
    };
    if attr.namespace.as_deref() != Some(XSI) || attr.name != "type" {
        return None;
    }
    match (&name.value, &data.value, &change.value) {
        (
            MetadataValue::Text(name),
            MetadataValue::TypedText { text, key },
            MetadataValue::Text(change),
        ) if key.namespace.as_deref() == Some("http://www.w3.org/2001/XMLSchema")
            && key.name == "string"
            && choice_links::valid_name(name)
            && text.len() <= MAX_MEMBER_PATH_BYTES
            && matches!(change.as_str(), "Clear" | "DontChange") =>
        {
            Some((name, text))
        }
        _ => None,
    }
}

/// Existing distinct parameter names may explicitly use the same field.
/// Only duplicate names are ambiguous. No map is needed for one row.
fn visit_choice_rows<'a>(fields: &'a [MetadataProperty], mut emit: impl FnMut(usize, &'a str)) {
    if let [row] = fields {
        if let Some((_, raw)) = choice_row(row) {
            emit(0, raw);
        }
        return;
    }
    let mut unique = std::collections::HashMap::with_capacity(fields.len());
    for (index, row) in fields.iter().enumerate() {
        let Some((name, raw)) = choice_row(row) else {
            continue;
        };
        unique
            .entry(collision_key(name))
            .and_modify(|v| *v = None)
            .or_insert(Some((index, raw)));
    }
    for (index, raw) in unique.into_values().flatten() {
        emit(index, raw);
    }
}

/// A single named inline path is checked with linear sibling lookup, avoiding a
/// map of every field when opening just one property card.
pub(super) fn inline_path<'a>(
    parsed: &'a ParsedDescriptor,
    root: &'a ParsedObject,
    parts: &[(K, &str)],
) -> Result<Vec<&'a ParsedObject>, MemberIssue> {
    let mut path = Vec::with_capacity(parts.len());
    path.push(root);
    for &(kind, name) in parts.iter().skip(1) {
        let parent = path.last().ok_or(MemberIssue::Unavailable)?;
        let mut matches = parsed.objects.iter().filter(|object| {
            let meta = &object.metadata;
            meta.kind() == kind
                && meta.parent() == Some(parent.metadata.id())
                && same_name(meta.name(), name)
        });
        let object = matches.next().ok_or(MemberIssue::Missing)?;
        if matches.next().is_some()
            || parsed.noncanonical_ids.contains(object.metadata.id())
            || parent
                .children
                .iter()
                .filter(|child| *child == object.metadata.id())
                .count()
                != 1
        {
            return Err(MemberIssue::Unavailable);
        }
        if object.metadata.name() != name {
            return Err(MemberIssue::Missing);
        }
        path.push(object);
    }
    Ok(path)
}

fn scope_contains(current: &[(K, &str)], scope: &[(K, &str)]) -> bool {
    let Some((_, parent)) = current.split_last() else {
        return false;
    };
    parent == scope
        || (parent.len() == 2 && parent[1].0 == K::TabularSection && scope == &parent[..1])
}

impl ProjectSession {
    pub fn field_property_members(
        &mut self,
        id: &ObjectId,
        lists: &[(FieldLinkList, &[MetadataProperty])],
        fill: Option<&MetadataProperty>,
        choice_values: &[MetadataProperty],
        type_selections: FieldTypeSelections<'_>,
        mut emit: impl FnMut(FieldPropertyMember<'_>),
    ) {
        let fill = fill
            .and_then(|field| design_fill::selection(field).map(|selection| (field, selection)));
        let mut values = choice_values::rows(choice_values);
        let choice_form = type_selections.choice_form.and_then(|(field, ty)| {
            choice_form::selection(field, ty).map(|parts| (field, ty, parts))
        });
        let declared = type_selections
            .declared_reference
            .and_then(|field| direct_reference::selection(field).map(|target| (field, target)));
        if self.project().configuration().project_type() != ProjectType::Configuration
            || (fill.is_none()
                && choice_form.is_none()
                && declared.is_none()
                && values.is_empty()
                && !lists
                    .iter()
                    .any(|(_, fields)| !fields.is_empty() && fields.len() <= MAX_MEMBERS))
            || !self.object(id).is_ok_and(|o| supports_field_links(o.kind))
        {
            return;
        }
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let [root_part, rest @ ..] = identity.as_slice() else {
            return;
        };
        if !matches!(rest,[field] if supports_field_links(field.kind))
            && !matches!(rest,[section,field] if section.kind==K::TabularSection&&field.kind==K::Attribute)
        {
            return;
        }
        let current = identity
            .iter()
            .map(|p| (p.kind, p.name.as_str()))
            .collect::<Vec<_>>();
        let root_id = ObjectId::from_parts(None, root_part.kind.as_str(), &root_part.name);
        let Some(parsed) = self.list_owner(&root_id) else {
            return;
        };
        if self.verify_source(&root_id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(&root_id) else {
            return;
        };
        let Ok(path) = inline_path(&parsed, root, &current) else {
            return;
        };
        let Some(object) = path.last() else { return };
        if object.metadata.id() != id {
            return;
        }
        self.resolve_field_lists(&parsed, root, &current, object, lists, &mut emit);
        if let Some((field, selection)) = declared
            && direct_reference::scope(&identity)
            && object.properties.as_deref().is_some_and(|saved| {
                super::root_scalars::unique_field(saved, "Type")
                    .is_some_and(|(_, original)| original.property == *field)
            })
        {
            self.resolve_rows_with_document_batch(
                id,
                selection.batch_documents(),
                selection.rows(),
                &mut |member| {
                    emit(FieldPropertyMember::DeclaredReference(member));
                },
            );
        }

        if let Some((field, ty, parts)) = choice_form
            && object.metadata.kind() == K::Attribute
            && choice_form::matches_saved(object, field, ty)
        {
            self.resolve_named_form_member(&parts, None, |member| {
                emit(FieldPropertyMember::ChoiceForm(member));
            });
        }
        if let Some((field, selection)) = fill
            && design_fill::matches_saved(object, field)
        {
            let emit = |member: ListMember<'_>| emit(FieldPropertyMember::SavedFill(member));
            match selection {
                design_fill::Selection::Enum(parts) => self.resolve_enum_fill(&parts, emit),
                design_fill::Selection::Predefined { kind, name, value } => {
                    self.resolve_predefined_fill(kind, name, value, emit);
                }
            }
        }
        if !values.is_empty()
            && let Some(saved) = matched_record(object, "ChoiceParameters", choice_values)
        {
            values.retain(|loc| {
                loc.element.is_none()
                    || parsed
                        .choice_fixed_arrays
                        .contains(&(saved.range.start, loc.row))
            });
            self.resolve_choice_values(id, object.metadata.kind(), values, &mut emit);
        }
    }

    /// A root `DefinedType` declaration uses its exact own descriptor, not the
    /// inline field-owner path. The same row resolver preserves declared order.
    pub fn defined_type_members(
        &mut self,
        id: &ObjectId,
        field: &MetadataProperty,
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration
            || !self
                .object(id)
                .is_ok_and(|owner| owner.kind == K::DefinedType && owner.parent.is_none())
            || !is_defined_type_members_candidate(field)
        {
            return;
        }
        let Some(selection) = direct_reference::selection(field) else {
            return;
        };
        let Some(parsed) = self.list_owner(id) else {
            return;
        };
        if self.verify_source(id).is_err()
            || !parsed
                .canonical_root(id)
                .and_then(|root| root.properties.as_deref())
                .is_some_and(|saved| {
                    super::root_scalars::unique_field(saved, "Type")
                        .is_some_and(|(_, original)| original.property == *field)
                })
        {
            return;
        }
        self.resolve_rows_with_document_batch(
            id,
            selection.batch_documents(),
            selection.rows(),
            &mut emit,
        );
    }

    fn resolve_field_lists(
        &mut self,
        parsed: &ParsedDescriptor,
        root: &ParsedObject,
        current: &[(K, &str)],
        object: &ParsedObject,
        lists: &[(FieldLinkList, &[MetadataProperty])],
        emit: &mut impl FnMut(FieldPropertyMember<'_>),
    ) {
        for &(list, fields) in lists {
            if fields.is_empty()
                || fields.len() > MAX_MEMBERS
                || !matches_record(object, list.property(), fields)
            {
                continue;
            }
            match list {
                FieldLinkList::Type => {
                    if let Some(raw) = raw_link(fields) {
                        self.resolve_field_link(parsed, root, current, raw, 0, |member| {
                            emit(FieldPropertyMember::Link(list, member));
                        });
                    }
                }
                FieldLinkList::ChoiceParameters => visit_choice_rows(fields, |index, raw| {
                    self.resolve_field_link(parsed, root, current, raw, index, |member| {
                        emit(FieldPropertyMember::Link(list, member));
                    });
                }),
            }
        }
    }

    fn resolve_choice_values(
        &mut self,
        id: &ObjectId,
        kind: K,
        mut values: choice_values::Choices<'_>,
        emit: &mut impl FnMut(FieldPropertyMember<'_>),
    ) {
        self.resolve_rows(id, kind, &values.enums, &mut |member| {
            if let Some(location) = member.index.map(ChoiceValueLocation::decode) {
                emit(FieldPropertyMember::ChoiceValue(location, member));
            }
        });
        // Group by exact owner so a multi-value array needs one fresh payload read.
        values
            .others
            .sort_unstable_by_key(|(_, other)| other.owner());
        for group in values
            .others
            .chunk_by(|(_, a), (_, b)| a.owner() == b.owner())
        {
            if let Some((kind, name)) = group[0].1.owner() {
                self.resolve_predefined_values(
                    kind,
                    name,
                    group.iter().filter_map(|(location, other)| match other {
                        choice_values::Other::Predefined { value, .. } => Some((*location, *value)),
                        choice_values::Other::Empty => None,
                    }),
                    |location, member| emit(FieldPropertyMember::ChoiceValue(location, member)),
                );
            } else {
                for &(location, _) in group {
                    emit(FieldPropertyMember::ChoiceEmpty(location));
                }
            }
        }
    }

    fn resolve_field_link(
        &mut self,
        parsed: &ParsedDescriptor,
        root: &ParsedObject,
        current: &[(K, &str)],
        raw: &str,
        index: usize,
        mut emit: impl FnMut(FieldLinkMember<'_>),
    ) {
        let (source, standard) = raw
            .rsplit_once(".StandardAttribute.")
            .map_or((raw, None), |(owner, name)| (owner, Some(name)));
        let Some(parts) = member_parts(source) else {
            return;
        };
        let Some(&(kind, name)) = parts.last() else {
            return;
        };
        if parts.first() != current.first() {
            return;
        }
        if let Some(standard) = standard {
            if validate_name(standard).is_err() || !scope_contains(current, &parts) {
                return;
            }
        } else if !supports_field_links(kind)
            || parts == current
            || !scope_contains(current, &parts[..parts.len() - 1])
        {
            return;
        }
        let resolved = inline_path(parsed, root, &parts);
        if let Some(standard) = standard {
            let Ok(path) = &resolved else { return };
            let Some(owner) = path.last() else { return };
            if !self.field_link_standard(owner, standard) {
                return;
            }
        }
        emit(FieldLinkMember {
            standard,
            member: ListMember {
                index: Some(index),
                kind,
                name,
                path: resolved.as_deref().map_err(|issue| *issue),
            },
        });
    }

    fn field_link_standard(&mut self, owner: &ParsedObject, name: &str) -> bool {
        let kind = owner.metadata.kind();
        if kind == K::Document
            && name == "Number"
            && ["NumberType", "Numerator", "NumberLength"]
                .iter()
                .any(|n| scalar(owner, n).is_err())
        {
            return false;
        }
        let has_owners = kind == K::Catalog && name == "Owner" && self.catalog_has_owners(owner);
        standard::fields_for(
            kind.designer_tag(),
            &self.standard_attribute_compatibility,
            &|field| scalar(owner, field).ok().flatten(),
            has_owners,
        )
        .contains(&name)
    }
}
