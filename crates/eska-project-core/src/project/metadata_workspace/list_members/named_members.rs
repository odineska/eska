//! Exact declarations of separately stored children; never open their payloads.
use super::{K, ListMember, MemberIssue, Row, WorkspaceError, root_scalars::unique_field};
use crate::project::{
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::{MetadataReference, ParsedDescriptor, ParsedObject, PropertiesMode},
    metadata_rename::same_name,
    metadata_workspace::ProjectSession,
};

pub(super) fn declared_named_child<'a>(
    parsed: &'a ParsedDescriptor,
    owner: &ObjectId,
    kind: K,
    name: &str,
) -> Result<&'a MetadataReference, MemberIssue> {
    let mut matches = parsed
        .references
        .iter()
        .filter(|r| r.kind == kind && &r.owner == owner && same_name(&r.name, name));
    let child = matches.next().ok_or(MemberIssue::Missing)?;
    if matches.next().is_some() || parsed.noncanonical_ids.contains(&child.id) {
        return Err(MemberIssue::Unavailable);
    }
    if child.name != name {
        return Err(MemberIssue::Missing);
    }
    Ok(child)
}

impl ProjectSession {
    /// Confirm the actual main template's type, without reading Ext/Template.xml.
    pub(super) fn report_main_template(
        &mut self,
        parsed: &ParsedDescriptor,
        root: &ParsedObject,
        row: &Row<'_>,
        emit: &mut impl FnMut(ListMember<'_>),
    ) {
        let [(K::Report, _), (K::Template, name)] = row.parts.as_slice() else {
            return;
        };
        let target = declared_named_child(parsed, root.metadata.id(), K::Template, name)
            .and_then(|child| {
                let parsed = self.load(&child.id, PropertiesMode::All).map_err(|error| {
                    match error {
                        WorkspaceError::MissingSource(_) => MemberIssue::Missing,
                        _ => MemberIssue::Unavailable,
                    }
                })?;
                self.verify_source(&child.id).map_err(|_| MemberIssue::Unavailable)?;
                let target = parsed.canonical_root(&child.id).ok_or(MemberIssue::Unavailable)?;
                let Some((_, field)) = target.properties.as_deref().and_then(|fields| unique_field(fields, "TemplateType")) else {
                    return Err(MemberIssue::Unavailable);
                };
                if !matches!(&field.property.value, MetadataValue::Text(raw) if raw == "DataCompositionSchema") {
                    return Err(MemberIssue::Unavailable);
                }
                Ok(parsed)
            });
        match target {
            Ok(target) => row.present(Ok(&[root, &target.objects[0]]), emit),
            Err(issue) => row.present(Err(issue), emit),
        }
    }
}
