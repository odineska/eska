//! Direct declared catalog owners; not an inverse or transitive ownership relation.
use super::{K, ListMember, MAX_MEMBERS, MD, Row, collision_key, member_parts, member_text};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataProperty, MetadataValue, ObjectId},
    metadata_parser::ParsedObject,
    metadata_rename::same_name,
    metadata_workspace::ProjectSession,
};
use std::collections::HashSet;

fn owner_fields(root: &ParsedObject) -> Option<&[MetadataProperty]> {
    let properties = root.properties.as_deref()?;
    let mut matching = properties.iter().filter(|p| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == "Owners"
    });
    let property = &matching.next()?.property;
    if matching.next().is_some() || !property.qualifiers.is_empty() {
        return None;
    }
    match &property.value {
        MetadataValue::Record(items) if !items.is_empty() && items.len() <= MAX_MEMBERS => {
            Some(items)
        }
        _ => None,
    }
}

/// Return only a complete known selector list, with exact owner domains.
fn owner_rows<'a>(root: &ParsedObject, fields: &'a [MetadataProperty]) -> Option<Vec<Row<'a>>> {
    if root.metadata.kind() != K::Catalog || fields.is_empty() || fields.len() > MAX_MEMBERS {
        return None;
    }
    let mut unique = HashSet::new();
    let mut rows = Vec::with_capacity(fields.len());
    for (index, item) in fields.iter().enumerate() {
        let parts = member_parts(member_text(K::Catalog, item)?)?;
        let [(kind, name)] = parts.as_slice() else {
            return None;
        };
        if !matches!(
            kind,
            K::Catalog | K::ChartOfCharacteristicTypes | K::ChartOfAccounts
        ) || (*kind == K::Catalog && same_name(name, root.metadata.name()))
            || (fields.len() > 1 && !unique.insert((*kind, collision_key(name))))
        {
            return None;
        }
        rows.push(Row {
            index: Some(index),
            parts,
        });
    }
    rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
    Some(rows)
}
impl ProjectSession {
    /// Resolve direct, registered catalog owners with their source row indices, never dependent catalogs.
    pub fn catalog_owner_members(
        &mut self,
        id: &ObjectId,
        fields: &[MetadataProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if fields.is_empty()
            || fields.len() > MAX_MEMBERS
            || self.project().configuration().project_type() != ProjectType::Configuration
            || !self.object(id).is_ok_and(|owner| owner.kind == K::Catalog)
        {
            return;
        }
        let Some(parsed) = self.list_owner(id) else {
            return;
        };
        if self.verify_source(id).is_err() {
            return;
        }
        let Some(root) = parsed.canonical_root(id) else {
            return;
        };
        if owner_fields(root) != Some(fields) {
            return;
        }
        if let Some(rows) = owner_rows(root, fields) {
            self.resolve_rows(id, K::Catalog, &rows, &mut emit);
        }
    }

    /// The Owner standard field needs a complete, canonical and readable list.
    /// Reuse the exact direct owner domain rather than treating any text as an owner.
    pub(super) fn catalog_has_owners(&mut self, root: &ParsedObject) -> bool {
        let Some(rows) = owner_fields(root).and_then(|fields| owner_rows(root, fields)) else {
            return false;
        };
        let mut resolved = 0;
        self.resolve_rows(root.metadata.id(), K::Catalog, &rows, &mut |member| {
            if member.path.is_ok() {
                resolved += 1;
            }
        });
        resolved == rows.len()
    }
}
