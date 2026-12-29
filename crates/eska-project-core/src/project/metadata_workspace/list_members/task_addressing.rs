//! Addressing dimensions are scoped to the information register selected by the task.
use super::{
    K, ListMember, Row, field_links::inline_path, member_parts, root_scalars::unique_field,
};
use crate::project::{
    ProjectType,
    designer_source::identity_parts,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::LocatedProperty,
    metadata_workspace::ProjectSession,
};

impl ProjectSession {
    /// Resolve only an exact saved dimension of this task's addressing register.
    /// Other registers, foreign task children and unregistered descriptors are not targets.
    pub fn addressing_dimension_member(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Some((index, field)) = unique_field(provided, "AddressingDimension") else {
            return;
        };
        let MetadataValue::Text(raw) = &field.property.value else {
            return;
        };
        let Some(parts) = member_parts(raw) else {
            return;
        };
        let [(K::InformationRegister, register), (K::Dimension, _)] = parts.as_slice() else {
            return;
        };
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let [owner, attribute] = identity.as_slice() else {
            return;
        };
        if owner.kind != K::Task || attribute.kind != K::AddressingAttribute {
            return;
        }
        let owner_id = ObjectId::from_parts(None, K::Task.as_str(), &owner.name);
        let Some(parsed) = self.list_owner(&owner_id) else {
            return;
        };
        if self.verify_source(&owner_id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(&owner_id) else {
            return;
        };
        let Some(root_fields) = root.properties.as_deref() else {
            return;
        };
        let Some((_, addressing)) = unique_field(root_fields, "Addressing") else {
            return;
        };
        let MetadataValue::Text(selected) = &addressing.property.value else {
            return;
        };
        if !matches!(member_parts(selected).as_deref(), Some([(K::InformationRegister, name)]) if name == register)
        {
            return;
        }
        let Ok(path) = inline_path(
            &parsed,
            root,
            &[
                (K::Task, &owner.name),
                (K::AddressingAttribute, &attribute.name),
            ],
        ) else {
            return;
        };
        let Some(current) = path.last() else { return };
        if current.metadata.id() != id
            || !current.properties.as_deref().is_some_and(|fields| {
                unique_field(fields, "AddressingDimension")
                    .is_some_and(|(_, saved)| saved.property == field.property)
            })
        {
            return;
        }
        self.resolve_rows(
            id,
            K::AddressingAttribute,
            &[Row {
                index: Some(index),
                parts,
            }],
            &mut emit,
        );
    }
}
