//! Service routine selectors target only their own BSL module.
use super::{
    K, ListMember, MAX_MEMBER_PATH_BYTES, field_links::inline_path, root_scalars::unique_field,
};
use crate::project::{
    ProjectType,
    designer_source::identity_parts,
    metadata_model::{MetadataValue, ModuleRole, ObjectId},
    metadata_parser::LocatedProperty,
    metadata_rename::{bsl::is_identifier, validate_name},
    metadata_workspace::ProjectSession,
};

impl ProjectSession {
    /// Check the exact saved routine selector and existing own module source.
    /// This does not read BSL or assert that the named routine is present, exported,
    /// or compatible with the service method's signature.
    pub fn service_routine_module(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        mut emit: impl FnMut(&str, ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let property = match identity.as_slice() {
            [owner, operation] if owner.kind == K::WebService && operation.kind == K::Operation => {
                "ProcedureName"
            }
            [owner, template, method]
                if owner.kind == K::HTTPService
                    && template.kind == K::URLTemplate
                    && method.kind == K::Method =>
            {
                "Handler"
            }
            _ => return,
        };
        let Some((index, field)) = unique_field(fields, property) else {
            return;
        };
        let MetadataValue::Text(routine) = &field.property.value else {
            return;
        };
        if routine.len() > MAX_MEMBER_PATH_BYTES
            || !is_identifier(routine)
            || identity
                .iter()
                .any(|part| validate_name(&part.name).is_err())
        {
            return;
        }
        let owner = &identity[0];
        let owner_id = ObjectId::from_parts(None, owner.kind.as_str(), &owner.name);
        let Some(parsed) = self.list_owner(&owner_id) else {
            return;
        };
        if self.verify_source(&owner_id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(&owner_id) else {
            return;
        };
        // At most three exact identity components; no additional heap allocation for the path.
        let mut parts = [(K::WebService, ""); 3];
        for (slot, part) in parts.iter_mut().zip(&identity) {
            *slot = (part.kind, part.name.as_str());
        }
        let Ok(path) = inline_path(&parsed, root, &parts[..identity.len()]) else {
            return;
        };
        let Some(current) = path.last() else { return };
        if current.metadata.id() != id
            || !current.properties.as_deref().is_some_and(|saved| {
                unique_field(saved, property)
                    .is_some_and(|(_, original)| original.property == field.property)
            })
            || !self
                .source
                .module(&owner_id, ModuleRole::Module)
                .is_ok_and(|source| source.is_some())
        {
            return;
        }
        emit(
            routine,
            ListMember {
                index: Some(index),
                kind: owner.kind,
                name: &owner.name,
                path: Ok(&[root]),
            },
        );
    }
}
