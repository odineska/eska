//! Root configuration selectors resolve only registered, current descriptors.
use super::{K, ListMember, MAX_MEMBERS, Row, member_parts, root_scalars::unique_field, rows};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::{LocatedProperty, ParsedDescriptor, PropertiesMode},
    metadata_workspace::{FormSelectors, ProjectSession},
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub enum ConfigurationSelector {
    Scalar,
    DefaultRoles(usize),
}

#[must_use]
pub const fn configuration_scalar_properties() -> &'static [(&'static str, K)] {
    &[
        ("DefaultLanguage", K::Language),
        ("DefaultStyle", K::Style),
        ("ReportsVariantsStorage", K::SettingsStorage),
    ]
}

impl ProjectSession {
    pub(super) fn configuration_selector_owner(
        &mut self,
        id: &ObjectId,
    ) -> Option<Arc<ParsedDescriptor>> {
        if id != self.source.root().id() || self.noncanonical_root_ids.contains(id) {
            return None;
        }
        let parsed = self.load(id, PropertiesMode::All).ok()?;
        self.verify_source(id).ok()?;
        parsed.canonical_root(id)?;
        Some(parsed)
    }

    /// Observe only saved, uniquely declared values of the real configuration root.
    /// Role descriptors are read as summaries; no rights, effective access or inverse lists.
    pub fn configuration_selector_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        forms: &FormSelectors<'_>,
        mut emit: impl FnMut(ConfigurationSelector, ListMember<'_>),
    ) {
        if self.project().configuration().project_type() != ProjectType::Configuration
            || id != self.source.root().id()
        {
            return;
        }
        let mut scalars = Vec::new();
        for &(name, expected) in configuration_scalar_properties() {
            let Some((index, field)) = unique_field(provided, name) else {
                continue;
            };
            let MetadataValue::Text(raw) = &field.property.value else {
                continue;
            };
            let Some(parts) = member_parts(raw) else {
                continue;
            };
            if matches!(parts.as_slice(), [(kind, _)] if *kind == expected) {
                scalars.push(Row {
                    index: Some(index),
                    parts,
                });
            }
        }
        // Existing common form selectors and new scalar preferences share the
        // same verified root. Do not reread the large Configuration.xml twice.
        for (name, index, raw) in forms.nonlocal_candidates(K::Configuration) {
            if unique_field(provided, name).is_some_and(|(i, field)| {
                i == index
                    && matches!(&field.property.value, MetadataValue::Text(value) if value == raw)
            }) && let Some(parts) = member_parts(raw)
                && matches!(parts.as_slice(), [(K::CommonForm, _)])
            {
                scalars.push(Row {
                    index: Some(index),
                    parts,
                });
            }
        }
        let role_list = unique_field(provided, "DefaultRoles").and_then(|(index, field)| {
            let MetadataValue::Record(items) = &field.property.value else {
                return None;
            };
            (!items.is_empty() && items.len() <= MAX_MEMBERS).then_some((index, field, items))
        });
        if scalars.is_empty() && role_list.is_none() {
            return;
        }
        let Some(parsed) = self.configuration_selector_owner(id) else {
            return;
        };
        let Some(saved) = parsed
            .canonical_root(id)
            .and_then(|root| root.properties.as_deref())
        else {
            return;
        };
        scalars.retain(|row| {
            let Some(field) = row.index.and_then(|index| provided.get(index)) else {
                return false;
            };
            unique_field(saved, &field.property.key.name)
                .is_some_and(|(_, original)| original.property == field.property)
        });
        scalars.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        self.resolve_rows(id, K::Configuration, &scalars, &mut |member| {
            emit(ConfigurationSelector::Scalar, member);
        });
        if let Some((property, field, items)) = role_list
            && unique_field(saved, "DefaultRoles")
                .is_some_and(|(_, original)| original.property == field.property)
        {
            let roles = rows(K::Configuration, items, None, false);
            self.resolve_rows(id, K::Configuration, &roles, &mut |member| {
                emit(ConfigurationSelector::DefaultRoles(property), member);
            });
        }
    }
}
