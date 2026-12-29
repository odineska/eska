//! Exact, observed scalar root selectors. The target kind is part of the property contract.
use super::{K, ListMember, MD, Row, member_parts};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::LocatedProperty,
    metadata_workspace::ProjectSession,
};

/// Supported properties and their required root metadata kinds.
#[must_use]
pub const fn root_scalar_properties(kind: K) -> &'static [(&'static str, K)] {
    match kind {
        K::Report => &[("VariantsStorage", K::SettingsStorage)],
        K::Document => &[("Numerator", K::DocumentNumerator)],
        K::BusinessProcess => &[("Task", K::Task)],
        K::ChartOfCharacteristicTypes => &[("CharacteristicExtValues", K::Catalog)],
        K::ChartOfAccounts => &[("ExtDimensionTypes", K::ChartOfCharacteristicTypes)],
        K::AccountingRegister => &[("ChartOfAccounts", K::ChartOfAccounts)],
        K::CommonAttribute => &[
            ("DataSeparationValue", K::SessionParameter),
            ("DataSeparationUse", K::SessionParameter),
            ("ConditionalSeparation", K::Constant),
        ],
        K::Task => &[
            ("Addressing", K::InformationRegister),
            ("CurrentPerformer", K::SessionParameter),
        ],
        _ => &[],
    }
}

#[must_use]
pub fn root_scalar_target(kind: K, property: &str) -> Option<K> {
    root_scalar_properties(kind)
        .iter()
        .find_map(|(name, target)| (*name == property).then_some(*target))
}

fn unique_field<'a>(
    fields: &'a [LocatedProperty],
    name: &str,
) -> Option<(usize, &'a LocatedProperty)> {
    let mut matching = fields.iter().enumerate().filter(|(_, p)| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == name
    });
    let (index, field) = matching.next()?;
    (matching.next().is_none() && field.property.qualifiers.is_empty()).then_some((index, field))
}

impl ProjectSession {
    /// Project only explicitly saved, canonical root-object links; no inverse traversal.
    /// Index identifies each original property, including multiple links to one target.
    pub fn root_scalar_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        mut emit: impl FnMut(ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration {
            return;
        }
        let Ok(owner) = self.object(id) else { return };
        let kind = owner.kind;
        let mut rows = Vec::new();
        for &(name, expected) in root_scalar_properties(kind) {
            let Some((index, field)) = unique_field(provided, name) else {
                continue;
            };
            let MetadataValue::Text(raw) = &field.property.value else {
                continue;
            };
            let Some(parts) = member_parts(raw) else {
                continue;
            };
            if !matches!(parts.as_slice(), [(target, _)] if *target == expected) {
                continue;
            }
            rows.push(Row {
                index: Some(index),
                parts,
            });
        }
        if rows.is_empty() {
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
        let Some(fields) = root.properties.as_deref() else {
            return;
        };
        rows.retain(|row| {
            let Some(field) = row.index.and_then(|index| provided.get(index)) else {
                return false;
            };
            let field = &field.property;
            unique_field(fields, &field.key.name).is_some_and(|(_, saved)| &saved.property == field)
        });
        rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        self.resolve_rows(id, kind, &rows, &mut emit);
    }
}
