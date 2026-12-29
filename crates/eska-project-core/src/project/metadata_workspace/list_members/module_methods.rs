//! Event and job method selectors target common-module metadata, not executable routines.
use super::{
    EventSourceMember, K, ListMember, MAX_MEMBER_PATH_BYTES, Row, event_source_rows, member_parts,
    root_scalars::unique_field,
};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::LocatedProperty,
    metadata_rename::bsl::is_identifier,
    metadata_workspace::ProjectSession,
};

pub enum ModuleMethodMember<'a> {
    Method {
        name: &'a str,
        module: ListMember<'a>,
    },
    Source {
        property: usize,
        member: EventSourceMember<'a>,
    },
}

impl ProjectSession {
    /// Resolve saved method selectors and event source lists with one verified owner.
    /// The method name is retained verbatim. No BSL module is read or executed.
    pub fn module_method_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(ModuleMethodMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        let field_name = match kind {
            K::EventSubscription => "Handler",
            K::ScheduledJob => "MethodName",
            _ => return,
        };
        let method = unique_field(provided, field_name).and_then(|(index, field)| {
            let MetadataValue::Text(raw) = &field.property.value else {
                return None;
            };
            if raw.len() > MAX_MEMBER_PATH_BYTES {
                return None;
            }
            let (module, method) = raw.rsplit_once('.')?;
            let parts = member_parts(module)?;
            (matches!(parts.as_slice(), [(K::CommonModule, _)]) && is_identifier(method)).then_some(
                (
                    field,
                    method,
                    Row {
                        index: Some(index),
                        parts,
                    },
                ),
            )
        });
        let source = (kind == K::EventSubscription)
            .then(|| unique_field(provided, "Source"))
            .flatten()
            .and_then(|(index, property)| {
                let MetadataValue::Record(items) = &property.property.value else {
                    return None;
                };
                Some((index, property, items, event_source_rows(items)?))
            });
        if method.is_none() && source.is_none() {
            return;
        }
        let Some(parsed) = self.list_owner(id) else {
            return;
        };
        if self.verify_source(id).is_err() {
            return;
        }
        let Some(saved) = parsed
            .canonical_root(id)
            .and_then(|root| root.properties.as_deref())
        else {
            return;
        };
        let exact = |field: &LocatedProperty| {
            unique_field(saved, &field.property.key.name)
                .is_some_and(|(_, original)| original.property == field.property)
        };
        if let Some((field, method, row)) = method
            && exact(field)
        {
            self.resolve_rows(id, kind, &[row], &mut |module| {
                emit(ModuleMethodMember::Method {
                    name: method,
                    module,
                });
            });
        }
        if let Some((property, field, items, rows)) = source
            && exact(field)
        {
            self.emit_event_source_rows(id, items, rows, &mut |member| {
                emit(ModuleMethodMember::Source { property, member });
            });
        }
    }
}
