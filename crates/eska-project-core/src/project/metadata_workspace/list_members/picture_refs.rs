//! Exact saved common-picture references, including inline commands and nested subsystems.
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

fn picture(fields: &[LocatedProperty]) -> Option<(usize, &LocatedProperty)> {
    let mut matching = fields.iter().enumerate().filter(|(_, f)| {
        f.property.key.namespace.as_deref() == Some(MD) && f.property.key.name == "Picture"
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

impl ProjectSession {
    /// Verify only the observed owner and exact registered common-picture target.
    /// The member index identifies the original Picture property; reference is its original child.
    pub fn picture_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(usize, ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        if !supports_picture_reference(kind) {
            return;
        }
        let Some((index, field)) = picture(provided) else {
            return;
        };
        let Some((reference, raw)) = reference(&field.property) else {
            return;
        };
        let Some(parts) = member_parts(raw) else {
            return;
        };
        if !matches!(parts.as_slice(), [(K::CommonPicture, _)]) {
            return;
        }
        let Some(parsed) = self.picture_owner(id, kind) else {
            return;
        };
        let Some(object) = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == id)
        else {
            return;
        };
        let Some((_, saved)) = object.properties.as_deref().and_then(picture) else {
            return;
        };
        if saved.property != field.property {
            return;
        }
        let row = Row {
            index: Some(index),
            parts,
        };
        self.resolve_rows(id, kind, &[row], &mut |member| emit(reference, member));
    }

    fn picture_owner(&mut self, id: &ObjectId, kind: K) -> Option<Arc<ParsedDescriptor>> {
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
