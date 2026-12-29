//! Direct non-local form selectors and exact separately stored form declarations.
use super::{K, ListMember, MD, MemberIssue, Row, member_parts};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::PropertiesMode,
    metadata_rename::same_name,
    metadata_workspace::{FormSelectors, ProjectSession},
};

impl ProjectSession {
    /// Resolve the exact form descriptor without expanding its parent's tree or loading form content.
    pub(super) fn resolve_named_form_member(
        &mut self,
        parts: &[(K, &str)],
        index: Option<usize>,
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        let [(kind, owner), (K::Form, name)] = parts else {
            return;
        };
        let mut fail = |issue| {
            emit(ListMember {
                index,
                kind: K::Form,
                name,
                path: Err(issue),
            });
        };
        let roots = self.root_declarations(*kind, [*owner]);
        let declared = roots
            .get(owner)
            .ok_or(MemberIssue::Missing)
            .and_then(|id| id.as_ref().ok_or(MemberIssue::Unavailable));
        let parsed = match declared.and_then(|id| self.member_descriptor(id)) {
            Ok(parsed) => parsed,
            Err(issue) => {
                fail(issue);
                return;
            }
        };
        let Some(root) = parsed.objects.first() else {
            fail(MemberIssue::Unavailable);
            return;
        };
        let mut matches = parsed.references.iter().filter(|r| {
            r.kind == K::Form && &r.owner == root.metadata.id() && same_name(&r.name, name)
        });
        let Some(form) = matches.next() else {
            fail(MemberIssue::Missing);
            return;
        };
        if matches.next().is_some() || parsed.noncanonical_ids.contains(&form.id) {
            fail(MemberIssue::Unavailable);
            return;
        }
        if form.name != *name {
            fail(MemberIssue::Missing);
            return;
        }
        let target = match self.member_descriptor(&form.id) {
            Ok(parsed) => parsed,
            Err(issue) => {
                fail(issue);
                return;
            }
        };
        let Some(target) = target.canonical_root(&form.id) else {
            fail(MemberIssue::Unavailable);
            return;
        };
        emit(ListMember {
            index,
            kind: K::Form,
            name,
            path: Ok(&[root, target]),
        });
    }
}

impl ProjectSession {
    /// Validate the saved selector without expanding the other object's tree.
    pub fn nonlocal_form_members(
        &mut self,
        id: &ObjectId,
        selectors: &FormSelectors<'_>,
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        let mut candidates = selectors.nonlocal_candidates(kind).peekable();
        if candidates.peek().is_none() {
            return;
        }
        let parsed = if kind == K::Configuration && id == self.source.root().id() {
            if self.noncanonical_root_ids.contains(id) {
                return;
            }
            self.load(id, PropertiesMode::All).ok()
        } else {
            self.list_owner(id)
        };
        let Some(parsed) = parsed else { return };
        if self.verify_source(id).is_err() {
            return;
        }
        let Some(fields) = parsed
            .canonical_root(id)
            .and_then(|root| root.properties.as_deref())
        else {
            return;
        };
        let mut common = Vec::new();
        for (key, index, raw) in candidates {
            let mut matching = fields.iter().filter(|p| {
                p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == key
            });
            let Some(field) = matching.next() else {
                continue;
            };
            if matching.next().is_some()
                || !field.property.qualifiers.is_empty()
                || !matches!(&field.property.value,MetadataValue::Text(value) if value==raw)
            {
                continue;
            }
            let Some(parts) = member_parts(raw) else {
                continue;
            };
            match parts.as_slice() {
                [(K::CommonForm, _)] => common.push(Row {
                    index: Some(index),
                    parts,
                }),
                [(K::DocumentJournal, _), (K::Form, _)] => {
                    self.resolve_named_form_member(&parts, Some(index), &mut emit);
                }
                _ => (),
            }
        }
        common.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        if !common.is_empty() {
            self.resolve_rows(id, kind, &common, &mut emit);
        }
    }
}
