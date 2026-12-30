//! A Web-service operation's routine name belongs only to its own BSL module.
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
    /// or compatible with the operation's signature.
    pub fn web_service_operation_module(
        &mut self,
        id: &ObjectId,
        fields: &[LocatedProperty],
        mut emit: impl FnMut(&str, ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Some((index, field)) = unique_field(fields, "ProcedureName") else {
            return;
        };
        let MetadataValue::Text(method) = &field.property.value else {
            return;
        };
        if method.len() > MAX_MEMBER_PATH_BYTES || !is_identifier(method) {
            return;
        }
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let [owner, operation] = identity.as_slice() else {
            return;
        };
        if owner.kind != K::WebService
            || operation.kind != K::Operation
            || validate_name(&owner.name).is_err()
            || validate_name(&operation.name).is_err()
        {
            return;
        }
        let owner_id = ObjectId::from_parts(None, K::WebService.as_str(), &owner.name);
        let Some(parsed) = self.list_owner(&owner_id) else {
            return;
        };
        if self.verify_source(&owner_id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(&owner_id) else {
            return;
        };
        let Ok(path) = inline_path(
            &parsed,
            root,
            &[
                (K::WebService, &owner.name),
                (K::Operation, &operation.name),
            ],
        ) else {
            return;
        };
        let Some(current) = path.last() else { return };
        if current.metadata.id() != id
            || !current.properties.as_deref().is_some_and(|saved| {
                unique_field(saved, "ProcedureName")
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
            method,
            ListMember {
                index: Some(index),
                kind: K::WebService,
                name: &owner.name,
                path: Ok(&[root]),
            },
        );
    }
}
