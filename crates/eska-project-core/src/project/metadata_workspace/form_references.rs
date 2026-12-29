//! Direct selectors of forms belonging to one inspected configuration object.

use super::{ObjectSummary, ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_edit::catalog,
    metadata_model::{MetadataKind, MetadataProperty, MetadataValue, NodeId, ObjectId},
    metadata_parser::{LoadError, MD_NAMESPACE, ParsedDescriptor, PropertiesMode},
    metadata_rename::validate_name,
};
use std::{collections::BTreeMap, sync::Arc};

const SELECTORS: [&str; 20] = [
    "DefaultObjectForm",
    "DefaultListForm",
    "DefaultChoiceForm",
    "DefaultFolderForm",
    "DefaultFolderChoiceForm",
    "DefaultRecordForm",
    "DefaultForm",
    "DefaultSettingsForm",
    "DefaultVariantForm",
    "DefaultReportForm",
    "DefaultReportVariantForm",
    "DefaultReportSettingsForm",
    "DefaultSaveForm",
    "DefaultLoadForm",
    "AuxiliaryObjectForm",
    "AuxiliaryListForm",
    "AuxiliaryChoiceForm",
    "AuxiliaryFolderForm",
    "AuxiliaryFolderChoiceForm",
    "AuxiliaryRecordForm",
];

/// One slot per direct selector, including empty and malformed occurrences.
/// An empty sheet needs no heap allocations or descriptor lookups.
#[derive(Default)]
pub struct FormSelectors<'a> {
    fields: [Option<(usize, &'a str)>; SELECTORS.len()],
}

impl<'a> FormSelectors<'a> {
    /// Collect while projecting the original property list. A handled selector
    /// must not fall through to generic lookup of arbitrary dotted paths.
    pub fn collect(&mut self, index: usize, field: &'a MetadataProperty) -> bool {
        let key = &field.key;
        if !key.name.ends_with("Form") {
            return false;
        }
        let Some(slot) = SELECTORS.iter().position(|&name| name == key.name) else {
            return false;
        };
        if key.namespace.as_deref() != Some(MD_NAMESPACE) {
            return true;
        }
        let text = match &field.value {
            MetadataValue::Text(raw) if field.qualifiers.is_empty() => raw.as_str(),
            _ => "",
        };
        let unique = self.fields[slot].is_none();
        self.fields[slot] = Some((index, if unique { text } else { "" }));

        // Keep the existing IDE presentation of unset values.
        !matches!(&field.value, MetadataValue::Text(s) | MetadataValue::TypedText { text: s, .. } if s.is_empty())
    }

    fn candidates(&self) -> impl Iterator<Item = (&'static str, usize, &'a str)> {
        SELECTORS
            .into_iter()
            .zip(&self.fields)
            .filter_map(|(key, slot)| {
                let (index, raw) = slot.filter(|(_, raw)| !raw.is_empty())?;
                Some((key, index, raw))
            })
    }

    /// Only observed non-local selector families are admitted.
    pub(in crate::project::metadata_workspace) fn nonlocal_candidates(
        &self,
        owner: MetadataKind,
    ) -> impl Iterator<Item = (&'static str, usize, &'a str)> {
        self.candidates()
            .filter(move |(key, _, raw)| match (owner, *key) {
                (MetadataKind::Document, "DefaultChoiceForm") => raw
                    .strip_prefix("DocumentJournal.")
                    .and_then(|s| s.split_once(".Form."))
                    .is_some_and(|(journal, form)| {
                        validate_name(journal).is_ok() && validate_name(form).is_ok()
                    }),
                (MetadataKind::Configuration, _)
                | (
                    MetadataKind::Report,
                    "DefaultForm" | "DefaultSettingsForm" | "DefaultVariantForm",
                )
                | (MetadataKind::Constant | MetadataKind::DataProcessor, "DefaultForm") => raw
                    .strip_prefix("CommonForm.")
                    .is_some_and(|s| validate_name(s).is_ok()),
                _ => false,
            })
    }

    /// Original indices of non-local selectors in the inspected sheet.
    pub fn nonlocal_indices(&self, owner: MetadataKind) -> impl Iterator<Item = usize> {
        self.nonlocal_candidates(owner).map(|(_, index, _)| index)
    }

    /// Resolve each distinct name once, including missing and unavailable targets.
    pub fn resolve(&self, project: &mut ProjectSession, id: &ObjectId) -> Vec<FormReference<'a>> {
        let mut targets = BTreeMap::<&str, (Vec<usize>, Option<&ObjectId>)>::new();
        let mut candidates = self.candidates().peekable();
        if candidates.peek().is_none() {
            return Vec::new();
        }
        let Ok(owner) = project.object(id) else {
            return Vec::new();
        };
        if owner.parent.is_some() || validate_name(&owner.name).is_err() {
            return Vec::new();
        }
        for (key, index, raw) in candidates {
            if let Some(name) = own_form_name(owner, key, raw) {
                targets.entry(name).or_default().0.push(index);
            }
        }
        if targets.is_empty() {
            return Vec::new();
        }
        let parsed = project.form_owner(id);
        if let Some(parsed) = &parsed {
            for item in &parsed.references {
                if item.kind == MetadataKind::Form
                    && &item.owner == id
                    && let Some((_, declaration)) = targets.get_mut(item.name.as_str())
                {
                    *declaration = Some(&item.id);
                }
            }
        }
        targets
            .into_iter()
            .map(|(name, (indices, declaration))| {
                let target =
                    match (&parsed, declaration) {
                        (Some(owner), Some(form)) if !owner.noncanonical_ids.contains(form) => {
                            project.form_summary(form)
                        }
                        (Some(_), None) => Err(WorkspaceError::UnknownObject(
                            ObjectId::from_parts(Some(id), MetadataKind::Form.as_str(), name),
                        )),
                        _ => Err(WorkspaceError::BrokenAncestry(NodeId::Object(id.clone()))),
                    };
                FormReference {
                    name,
                    indices,
                    target,
                }
            })
            .collect()
    }
}

fn own_form_name<'a>(owner: &ObjectSummary, key: &str, raw: &'a str) -> Option<&'a str> {
    let tag = owner.kind.designer_tag();
    let path = raw.strip_prefix(tag)?.strip_prefix('.')?;
    let name = path.strip_prefix(&owner.name)?.strip_prefix(".Form.")?;
    validate_name(name).ok()?;
    let field = catalog::field(tag, MD_NAMESPACE, key)?;
    (field.property
        && (field.model_type == "BasicForm" || field.model_type.strip_suffix("Form") == Some(tag)))
    .then_some(name)
}

/// A single target can supply several properties on the same sheet.
pub struct FormReference<'a> {
    pub name: &'a str,
    pub indices: Vec<usize>,
    pub target: Result<ObjectSummary, WorkspaceError>,
}

impl ProjectSession {
    fn form_owner(&mut self, owner: &ObjectId) -> Option<Arc<ParsedDescriptor>> {
        if self.project().configuration().project_type() != ProjectType::Configuration
            || self.noncanonical_root_ids.contains(self.source.root().id())
            || self.noncanonical_root_ids.contains(owner)
        {
            return None;
        }
        // The owner's declaration belongs to Configuration.xml, not to the form.
        self.verify_source(&self.source.root().id().clone()).ok()?;
        let parsed = self.load(owner, PropertiesMode::All).ok()?;
        // A normal load also accepts inline descendants. Only a descriptor root
        // may own these selectors, and it must be checked before tree expansion.
        if parsed.objects.first()?.metadata.id() != owner || parsed.noncanonical_ids.contains(owner)
        {
            return None;
        }
        if !self.expanded.contains(owner) {
            self.expand_parsed(owner, &parsed).ok()?;
        }
        Some(parsed)
    }

    fn form_summary(&mut self, id: &ObjectId) -> Result<ObjectSummary, WorkspaceError> {
        let parsed = self.load(id, PropertiesMode::Summary)?;
        let form = parsed
            .objects
            .first()
            .filter(|object| object.metadata.id() == id && !parsed.noncanonical_ids.contains(id))
            .ok_or_else(|| WorkspaceError::Load(LoadError::ObjectNotFound(id.clone())))?;
        self.verify_source(id)?;
        let mut summary = self.object(id)?.clone();
        summary.synonyms.clone_from(&form.synonyms);
        summary.uuid = Some(form.metadata.uuid().to_owned());
        Ok(summary)
    }
}
