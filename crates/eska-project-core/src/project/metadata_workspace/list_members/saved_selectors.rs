//! Exact saved picture and command-group selectors on canonical owners.
use super::{K, ListMember, MD, READABLE, Row, field_links::inline_path, member_parts};
use crate::project::{
    ProjectType,
    designer_source::identity_parts,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::{LocatedProperty, ParsedDescriptor, PropertiesMode},
    metadata_workspace::ProjectSession,
};
use std::sync::Arc;

#[must_use]
pub const fn supports_picture_reference(kind: K) -> bool {
    matches!(
        kind,
        K::Subsystem | K::Command | K::CommonCommand | K::CommandGroup
    )
}

/// The only saved group selector owners; native group enumerations are not links.
#[must_use]
pub const fn supports_command_group(kind: K) -> bool {
    matches!(kind, K::Command | K::CommonCommand)
}

#[derive(Clone, Copy)]
pub enum SavedSelector {
    Picture(usize),
    CommandGroup,
}

fn unique<'a>(fields: &'a [LocatedProperty], name: &str) -> Option<(usize, &'a LocatedProperty)> {
    let mut matching = fields.iter().enumerate().filter(|(_, f)| {
        f.property.key.namespace.as_deref() == Some(MD) && f.property.key.name == name
    });
    let (index, field) = matching.next()?;
    (matching.next().is_none() && field.property.qualifiers.is_empty()).then_some((index, field))
}

fn reference(field: &MetadataProperty) -> Option<(usize, &str)> {
    let MetadataValue::Record(fields) = &field.value else {
        return None;
    };
    let mut matching = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| f.key.name == "Ref");
    let (index, field) = matching.next()?;
    if matching.next().is_some()
        || field.key.namespace.as_deref() != Some(READABLE)
        || !field.qualifiers.is_empty()
    {
        return None;
    }
    let MetadataValue::Text(raw) = &field.value else {
        return None;
    };
    Some((index, raw))
}

fn picture(fields: &[LocatedProperty]) -> Option<(usize, Row<'_>)> {
    let (index, field) = unique(fields, "Picture")?;
    let (child, raw) = reference(&field.property)?;
    if !raw.starts_with("CommonPicture.") {
        return None;
    }
    let parts = member_parts(raw)?;
    matches!(parts.as_slice(), [(K::CommonPicture, _)]).then_some((
        child,
        Row {
            index: Some(index),
            parts,
        },
    ))
}

fn group(fields: &[LocatedProperty]) -> Option<Row<'_>> {
    let (index, field) = unique(fields, "Group")?;
    let MetadataValue::Text(raw) = &field.property.value else {
        return None;
    };
    if !raw.starts_with("CommandGroup.") {
        return None;
    }
    let parts = member_parts(raw)?;
    matches!(parts.as_slice(), [(K::CommandGroup, _)]).then_some(Row {
        index: Some(index),
        parts,
    })
}

impl ProjectSession {
    /// Validate the saved source once per object, even if a command has both
    /// Picture and Group references. Only actual metadata targets are projected.
    pub fn saved_selector_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(SavedSelector, ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        if !supports_picture_reference(kind) {
            return;
        }
        let picture = picture(provided);
        let group = supports_command_group(kind)
            .then(|| group(provided))
            .flatten();
        if picture.is_none() && group.is_none() {
            return;
        }
        let Some(parsed) = self.selector_owner(id, kind) else {
            return;
        };
        let Some(fields) = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == id)
            .and_then(|object| object.properties.as_deref())
        else {
            return;
        };
        let matches = |row: &Row<'_>, name| {
            row.index
                .and_then(|i| provided.get(i))
                .is_some_and(|field| {
                    unique(fields, name).is_some_and(|(_, saved)| saved.property == field.property)
                })
        };
        if let Some((reference, row)) = picture
            && matches(&row, "Picture")
        {
            self.resolve_rows(id, kind, &[row], &mut |member| {
                emit(SavedSelector::Picture(reference), member);
            });
        }
        if let Some(row) = group
            && matches(&row, "Group")
        {
            self.resolve_rows(id, kind, &[row], &mut |member| {
                emit(SavedSelector::CommandGroup, member);
            });
        }
    }

    fn selector_owner(&mut self, id: &ObjectId, kind: K) -> Option<Arc<ParsedDescriptor>> {
        if kind == K::Subsystem {
            self.subsystem_list_owner(id)?;
            let parsed = self.load(id, PropertiesMode::All).ok()?;
            self.verify_source(id).ok()?;
            parsed.canonical_root(id)?;
            return Some(parsed);
        }
        if kind != K::Command {
            let parsed = self.list_owner(id)?;
            self.verify_source(id).ok()?;
            return Some(parsed);
        }
        let parts = identity_parts(id).ok()?;
        let [owner, command] = parts.as_slice() else {
            return None;
        };
        if command.kind != K::Command
            || !matches!(
                owner.kind,
                K::Catalog
                    | K::Document
                    | K::DocumentJournal
                    | K::DataProcessor
                    | K::Report
                    | K::ChartOfAccounts
                    | K::InformationRegister
            )
        {
            return None;
        }
        let root_id = ObjectId::from_parts(None, owner.kind.as_str(), &owner.name);
        let parsed = self.list_owner(&root_id)?;
        self.verify_source(&root_id).ok()?;
        let root = parsed.canonical_root(&root_id)?;
        let path = inline_path(
            &parsed,
            root,
            &[(owner.kind, &owner.name), (command.kind, &command.name)],
        )
        .ok()?;
        if path.last()?.metadata.id() != id {
            return None;
        }
        Some(parsed)
    }
}
