//! Read the declared type link without changing its existing writer or runtime semantics.
use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, MD, MemberIssue, READABLE, member_parts,
    own_fields::scalar,
};
use crate::project::{
    ProjectType,
    designer_source::identity_parts,
    metadata_edit::choice_fields::standard,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::{ParsedDescriptor, ParsedObject},
    metadata_rename::{same_name, validate_name},
    metadata_workspace::ProjectSession,
};

#[must_use]
pub const fn supports_type_link_field(kind: K) -> bool {
    matches!(kind, K::Attribute | K::Dimension | K::Resource)
}
pub struct TypeLinkMember<'a> {
    pub standard: Option<&'a str>,
    pub member: ListMember<'a>,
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
fn matches_link(current: &ParsedObject, fields: &[MetadataProperty]) -> bool {
    let Some(properties) = current.properties.as_deref() else {
        return false;
    };
    let mut matching = properties.iter().filter(|p| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == "LinkByType"
    });
    let Some(field) = matching.next() else {
        return false;
    };
    matching.next().is_none()
        && field.property.qualifiers.is_empty()
        && matches!(&field.property.value,MetadataValue::Record(rows) if rows==fields)
}

/// A single named inline path is checked with linear sibling lookup, avoiding a
/// map of every field when opening just one property card.
fn inline_path<'a>(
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
    pub fn type_link_member(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(TypeLinkMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration
            || !self
                .object(id)
                .is_ok_and(|o| supports_type_link_field(o.kind))
        {
            return;
        }
        let Some(raw) = raw_link(fields) else { return };
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let [root_part, rest @ ..] = identity.as_slice() else {
            return;
        };
        if !matches!(rest,[field] if supports_type_link_field(field.kind))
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
        if !inline_path(&parsed, root, &current)
            .ok()
            .and_then(|path| path.last().copied())
            .is_some_and(|object| object.metadata.id() == id && matches_link(object, fields))
        {
            return;
        }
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
            if validate_name(standard).is_err() || !scope_contains(&current, &parts) {
                return;
            }
        } else if !supports_type_link_field(kind)
            || parts == current
            || !scope_contains(&current, &parts[..parts.len() - 1])
        {
            return;
        }
        let resolved = inline_path(&parsed, root, &parts);
        if let Some(standard) = standard {
            let Ok(path) = &resolved else { return };
            let Some(owner) = path.last() else { return };
            if !self.type_link_standard(owner, standard) {
                return;
            }
        }
        emit(TypeLinkMember {
            standard,
            member: ListMember {
                index: Some(0),
                kind,
                name,
                path: resolved.as_deref().map_err(|issue| *issue),
            },
        });
    }

    fn type_link_standard(&mut self, owner: &ParsedObject, name: &str) -> bool {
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
