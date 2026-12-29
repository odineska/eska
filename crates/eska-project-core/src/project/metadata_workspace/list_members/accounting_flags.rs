//! Saved register flags belong to the register's selected chart of accounts.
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

#[must_use]
pub const fn accounting_flag_properties(kind: K) -> &'static [(&'static str, K)] {
    match kind {
        K::Dimension => &[("AccountingFlag", K::AccountingFlag)],
        K::Resource => &[
            ("AccountingFlag", K::AccountingFlag),
            ("ExtDimensionAccountingFlag", K::ExtDimensionAccountingFlag),
        ],
        _ => &[],
    }
}

impl ProjectSession {
    /// Resolve only exact saved flags of the selected, registered chart of accounts.
    pub fn accounting_flag_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(identity) = identity_parts(id) else {
            return;
        };
        let [owner, field] = identity.as_slice() else {
            return;
        };
        if owner.kind != K::AccountingRegister {
            return;
        }
        let mut rows = Vec::new();
        for &(name, expected) in accounting_flag_properties(field.kind) {
            let Some((index, property)) = unique_field(provided, name) else {
                continue;
            };
            let MetadataValue::Text(raw) = &property.property.value else {
                continue;
            };
            let Some(parts) = member_parts(raw) else {
                continue;
            };
            if matches!(parts.as_slice(), [(K::ChartOfAccounts, _), (kind, _)] if *kind == expected)
            {
                rows.push(Row {
                    index: Some(index),
                    parts,
                });
            }
        }
        if rows.is_empty() {
            return;
        }
        let owner_id = ObjectId::from_parts(None, K::AccountingRegister.as_str(), &owner.name);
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
        let Some((_, selected)) = unique_field(root_fields, "ChartOfAccounts") else {
            return;
        };
        let MetadataValue::Text(selected) = &selected.property.value else {
            return;
        };
        let Some(selected) = member_parts(selected) else {
            return;
        };
        let [(K::ChartOfAccounts, chart)] = selected.as_slice() else {
            return;
        };
        let Ok(path) = inline_path(
            &parsed,
            root,
            &[
                (K::AccountingRegister, &owner.name),
                (field.kind, &field.name),
            ],
        ) else {
            return;
        };
        let Some(current) = path.last() else { return };
        if current.metadata.id() != id {
            return;
        }
        let Some(saved_fields) = current.properties.as_deref() else {
            return;
        };
        rows.retain(|row| {
            let Some(property) = row.index.and_then(|index| provided.get(index)) else {
                return false;
            };
            row.parts[0].1 == *chart
                && unique_field(saved_fields, &property.property.key.name)
                    .is_some_and(|(_, saved)| saved.property == property.property)
        });
        rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        self.resolve_rows(id, field.kind, &rows, &mut emit);
    }
}
