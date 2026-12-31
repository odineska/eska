//! Exact saved scalar selectors on canonical root objects.
use super::{K, ListMember, MD, Row, field_links::inline_path, member_parts};
use crate::project::{
    ProjectType,
    metadata_model::{MetadataValue, ObjectId},
    metadata_parser::LocatedProperty,
    metadata_workspace::{FormSelectors, ProjectSession},
};

/// Supported properties and their required metadata target kinds.
#[must_use]
pub const fn root_scalar_properties(kind: K) -> &'static [(&'static str, K)] {
    match kind {
        K::Report => &[
            ("VariantsStorage", K::SettingsStorage),
            ("MainDataCompositionSchema", K::Template),
        ],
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
            ("MainAddressingAttribute", K::AddressingAttribute),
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

pub(super) fn unique_field<'a>(
    fields: &'a [LocatedProperty],
    name: &str,
) -> Option<(usize, &'a LocatedProperty)> {
    let mut matching = fields.iter().enumerate().filter(|(_, p)| {
        p.property.key.namespace.as_deref() == Some(MD) && p.property.key.name == name
    });
    let (index, field) = matching.next()?;
    (matching.next().is_none() && field.property.qualifiers.is_empty()).then_some((index, field))
}

/// Group exact saved non-local form selectors alongside other root properties.
pub(super) fn append_nonlocal_rows<'a>(
    kind: K,
    provided: &[LocatedProperty],
    forms: &FormSelectors<'a>,
    rows: &mut Vec<Row<'a>>,
) {
    for (name, index, raw) in forms.nonlocal_candidates(kind) {
        if unique_field(provided, name).is_some_and(|(i, field)| {
            i == index
                && matches!(&field.property.value, MetadataValue::Text(value) if value == raw)
        }) && let Some(parts) = member_parts(raw)
            && matches!(
                parts.as_slice(),
                [(K::CommonForm, _)] | [(K::DocumentJournal, _), (K::Form, _)]
            )
        {
            rows.push(Row {
                index: Some(index),
                parts,
            });
        }
    }
}

impl ProjectSession {
    /// Project only explicitly saved links of canonical root objects; no inverse traversal.
    /// Index identifies each original property, including multiple links to one target.
    pub fn root_scalar_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        emit: impl FnMut(ListMember<'_>),
    ) {
        self.root_scalar_and_nonlocal_form_members(id, provided, &FormSelectors::default(), emit);
    }

    /// Batch scalars and non-local form selectors of one inspected object.
    /// Keep the same freshness and declaration checks without rereading its configuration.
    pub fn root_scalar_and_nonlocal_form_members(
        &mut self,
        id: &ObjectId,
        provided: &[LocatedProperty],
        forms: &FormSelectors<'_>,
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
            let allowed = if expected == K::AddressingAttribute {
                matches!(parts.as_slice(), [(K::Task, task), (K::AddressingAttribute, _)] if *task == owner.name)
            } else if expected == K::Template {
                matches!(parts.as_slice(), [(K::Report, report), (K::Template, _)] if *report == owner.name)
            } else {
                matches!(parts.as_slice(), [(target, _)] if *target == expected)
            };
            if !allowed {
                continue;
            }
            rows.push(Row {
                index: Some(index),
                parts,
            });
        }
        append_nonlocal_rows(kind, provided, forms, &mut rows);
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
            if !unique_field(fields, &field.key.name)
                .is_some_and(|(_, saved)| &saved.property == field)
            {
                return false;
            }
            if matches!(
                row.parts.as_slice(),
                [(K::DocumentJournal, _), (K::Form, _)]
            ) {
                self.resolve_named_form_member(&row.parts, row.index, &mut emit);
                return false;
            }
            // The main addressing attribute must be an inline child of this very task.
            // Reuse the already verified descriptor rather than resolving the root again.
            if field.key.name == "MainAddressingAttribute" && kind == K::Task {
                let path = inline_path(&parsed, root, &row.parts);
                row.present(path.as_deref().map_err(|issue| *issue), &mut emit);
                return false;
            }
            // Only the registered descriptor of this report's actual DCS template.
            // The schema payload is never read or executed by this projection.
            if field.key.name == "MainDataCompositionSchema" && kind == K::Report {
                self.report_main_template(&parsed, root, row, &mut emit);
                return false;
            }
            true
        });
        rows.sort_unstable_by(|a, b| a.parts.cmp(&b.parts));
        self.resolve_rows(id, kind, &rows, &mut emit);
    }
}
