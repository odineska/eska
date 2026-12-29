//! Explicit reference syntax is interpreted only in schema-defined property contexts.

use super::{MD, Presenter, READABLE, key_is, reference_context, text};
pub(super) use eska_project_core::project::metadata_edit::reference_parts;
use eska_project_core::project::{
    metadata_model::{MetadataKind, MetadataProperty, MetadataValue, ObjectId, PropertyKey},
    metadata_workspace::{FormSelectors, ObjectSummary},
};
use serde_json::{Value, json};

impl Presenter<'_> {
    /// Resolve explicit annotations or audited selectors, including their nested fields.
    pub(super) fn reference(
        &mut self,
        field: &MetadataProperty,
        path: &[&PropertyKey],
    ) -> Option<Value> {
        if path.is_empty()
            && field.key.namespace.as_deref() == Some(MD)
            && matches!(
                (self.owner, field.key.name.as_str()),
                (MetadataKind::EventSubscription, "Handler")
                    | (MetadataKind::ScheduledJob, "MethodName")
            )
        {
            return self.procedure_reference(text(&field.value)?.trim());
        }
        if let MetadataValue::TypedText { key, .. } = &field.value
            && key_is(key, READABLE, "DesignTimeRef")
        {
            return self.design_reference(text(&field.value)?.trim());
        }
        let explicit = matches!(&field.value, MetadataValue::TypedText { key, .. }
            if key_is(key, READABLE, "MDObjectRef"));
        if !explicit && !reference_context::is_reference(self.owner, &field.key, path) {
            return None;
        }
        let raw = text(&field.value)?.trim();
        if raw.is_empty() {
            return Some(
                json!({"kind":"empty", "caption": self.caption("platform-presentation-unset")}),
            );
        }
        if let Some((owner, name)) = raw.rsplit_once(".StandardAttribute.") {
            return self.standard_attribute(owner, name);
        }
        let parts = reference_parts(raw)?;
        self.resolved_reference(raw, &parts)
    }

    /// Use the same projection in a one-shot inspection and in an IDE session.
    pub(in crate::ide) fn annotate_forms(
        &mut self,
        id: &ObjectId,
        forms: &FormSelectors<'_>,
        values: &mut [Value],
    ) {
        let forms = forms.resolve(self.project, id);
        if forms.is_empty() {
            return;
        }
        let Ok(owner) = self.project.object(id) else {
            return;
        };
        let detail = self.localized(|locale| reference_name(owner, locale.locale().as_str()));
        for form in forms {
            let mut result = self.reference_label(MetadataKind::Form, form.name);
            self.reference_result(&mut result, form.target);
            result["detail"] = detail.clone();
            if let Some((&first, others)) = form.indices.split_first() {
                for &index in others {
                    values[index]["presentation"] = result.clone();
                }
                values[first]["presentation"] = result;
            }
        }
    }

    fn reference_label(&self, kind: MetadataKind, name: &str) -> Value {
        json!({"kind":"reference", "metadataKind":kind.as_str(),
            "caption":{"ru-RU":name,"en-US":name},
            "category":self.caption(&format!("platform-kind-{}",kind.as_str()))})
    }

    /// Deduplicate repeated targets within one property response, including failed reads.
    pub(super) fn resolved_reference(
        &mut self,
        raw: &str,
        parts: &[(MetadataKind, &str)],
    ) -> Option<Value> {
        if let Some(reference) = self.references.get(raw) {
            return Some(reference.clone());
        }
        let &(kind, name) = parts.last()?;
        let mut result = self.reference_label(kind, name);
        let resolved = self.project.property_reference(parts);
        self.reference_result(&mut result, resolved);
        if parts.len() > 1 {
            let parents: Vec<_> = (1..parts.len())
                .filter_map(|length| self.project.property_reference(&parts[..length]).ok())
                .collect();
            if !parents.is_empty() {
                result["detail"] = self.localized(|locale| {
                    parents
                        .iter()
                        .map(|object| reference_name(object, locale.locale().as_str()))
                        .collect::<Vec<_>>()
                        .join(" › ")
                });
            }
        }
        self.references.insert(raw.to_owned(), result.clone());
        Some(result)
    }
}

/// Follow the selected language, then another nonempty synonym, then the exact object name.
pub(in crate::ide) fn reference_name(object: &ObjectSummary, language: &str) -> String {
    let base = language.split('-').next().unwrap_or(language);
    object
        .synonyms
        .iter()
        .find(|s| s.language.eq_ignore_ascii_case(language) && !s.content.trim().is_empty())
        .or_else(|| {
            object
                .synonyms
                .iter()
                .find(|s| s.language.eq_ignore_ascii_case(base) && !s.content.trim().is_empty())
        })
        .or_else(|| {
            object
                .synonyms
                .iter()
                .find(|s| !s.content.trim().is_empty())
        })
        .map_or_else(|| object.name.clone(), |s| s.content.trim().to_owned())
}
