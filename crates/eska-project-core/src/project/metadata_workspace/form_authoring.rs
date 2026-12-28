//! CLI and IDE authoring share the same ownership, source protections and checked publication.

use std::{
    collections::BTreeMap,
    fmt::Write,
    path::{Path, PathBuf},
};

use super::{
    ProjectSession, RefreshReport, WorkspaceError,
    editing_history::{EditedSource, HistoryStep},
};
use crate::project::{
    ProjectType,
    designer_source::SourceRole,
    forms,
    metadata_edit::{EditError, EditPlan, SavedEdit, snapshot},
    metadata_form_edit::{
        self, FormChanges, FormClipboardFragment, FormEditError, FormEditHistory, FormEditPlan,
        FormEditRequest, FormEditResult, FormEditSchema, FormOperation, FormTarget, FormTypeOption,
        FormTypeOptionView, PreparedFormEdit, RemovedFormTarget,
    },
    metadata_model::{MetadataKind, ModuleRole, ObjectId},
    metadata_rename::{
        inventory::{MAX_TEXT_BYTES, read_text},
        transaction::Guard,
    },
    query::bsl,
    source_lock::SourceLease,
};

#[cfg(test)]
mod tests;

impl ProjectSession {
    /// Inspect owned managed-form settings and structural choices without writing any source.
    ///
    /// # Errors
    /// Returns ownership, format, containment or malformed form errors.
    pub fn form_edit_schema(&mut self, form: &ObjectId) -> Result<FormEditSchema, FormEditError> {
        self.form_edit_schema_with_use_always(form, false)
    }

    /// Opt in to verified document and catalog paths for the "Use always" control.
    ///
    /// # Errors
    /// Returns the usual form authoring inspection errors.
    pub fn form_edit_schema_with_use_always(
        &mut self,
        form: &ObjectId,
        include: bool,
    ) -> Result<FormEditSchema, FormEditError> {
        self.form_edit_schema_with_controls(form, include, false, false)
    }

    /// Discover only validated choices for the requested form controls.
    /// # Errors
    /// Returns the usual form authoring inspection errors.
    pub fn form_edit_schema_with_controls(
        &mut self,
        form: &ObjectId,
        use_always: bool,
        choice_links: bool,
        choice_link_adds: bool,
    ) -> Result<FormEditSchema, FormEditError> {
        self.form_edit_schema_with_context(form, use_always, choice_links, choice_link_adds)
            .map(|(schema, _)| schema)
    }

    /// Include observations from the verified form payload and its current project.
    ///
    /// # Errors
    /// Returns the usual form authoring inspection errors.
    pub fn form_edit_schema_with_context(
        &mut self,
        form: &ObjectId,
        use_always: bool,
        choice_links: bool,
        choice_link_adds: bool,
    ) -> Result<(FormEditSchema, super::XmlContext), FormEditError> {
        let mut current = self.form_authoring_current()?;
        let (path, input) = current.form_authoring_source(form)?;
        // The isolated reader must resolve current ownership, paths and policy. Its
        // descriptor and supplier parses can survive it: both verify live file bytes.
        current.swap_support_parses(self);
        let writable = current.form_authoring_writable(form, &path);
        current.swap_support_parses(self);
        let (mut schema, version) =
            metadata_form_edit::inspect_with_version(form, path, &input, writable?)?;
        let context = current.form_xml_context(form, version);
        if use_always
            && schema.writable
            && let Some(owner) = current.form_use_always_paths(form, &input)
        {
            if owner.list {
                schema.list_use_always_paths = owner.fields;
            } else {
                schema.use_always_paths = owner.fields;
            }
        }
        if choice_links
            && schema.writable
            && let Some((_, links)) = current.form_choice_link_fields(form, &input)
        {
            schema.choice_links = links;
        }
        if choice_link_adds && schema.writable {
            schema.choice_link_adds = current
                .form_choice_link_adds(form, &input, None)
                .map_or_default(|(choices, _)| choices);
        }
        Ok((schema, context))
    }

    /// Inspect one target or kind in this freshly opened request session.
    ///
    /// Callers must open a new session for each request so ownership, policy and
    /// declarations are current without reopening and rereading the project root.
    ///
    /// # Errors
    /// Returns the same source and structural errors as full form inspection.
    pub(super) fn form_properties_with_context(
        &mut self,
        form: &ObjectId,
        selector: &metadata_form_edit::FormPropertiesSelector,
    ) -> Result<(metadata_form_edit::FormPropertiesSchema, super::XmlContext), FormEditError> {
        let (path, input) = self.form_authoring_source(form)?;
        self.share_form_descriptors();
        let writable = self.form_authoring_writable(form, &path)?;
        let (schema, version) = metadata_form_edit::inspect_properties_with_version(
            form, path, &input, writable, selector,
        )?;
        let context = self.form_xml_context(form, version);
        Ok((schema, context))
    }

    /// Inspect one declared catalog or document's types in a freshly opened request session.
    ///
    /// # Errors
    /// Preserves the ownership, payload and policy checks of scoped form inspection.
    pub(super) fn form_types_with_context(
        &mut self,
        form: &ObjectId,
        type_owner_id: &ObjectId,
    ) -> Result<(metadata_form_edit::FormTypesSchema, super::XmlContext), FormEditError> {
        let (path, input) = self.form_authoring_source(form)?;
        self.share_form_descriptors();
        let writable = self.form_authoring_writable(form, &path)?;
        let version = metadata_form_edit::inspect_type_context(&input)?;
        if type_owner_id.parent().is_some() {
            return Err(FormEditError::Invalid {
                field: "typeOwnerId",
                reason: "unsupported_object",
            });
        }
        let owner = self.object(type_owner_id)?;
        if owner.parent.is_some()
            || !matches!(owner.kind, MetadataKind::Catalog | MetadataKind::Document)
        {
            return Err(FormEditError::Invalid {
                field: "typeOwnerId",
                reason: "unsupported_object",
            });
        }
        let choices = metadata_form_edit::object_type_options(owner);
        let context = self.form_xml_context(form, version);
        Ok((
            metadata_form_edit::FormTypesSchema {
                form: form.clone(),
                path,
                snapshot: snapshot(&input),
                writable,
                type_owner_id: type_owner_id.clone(),
                choices,
            },
            context,
        ))
    }

    /// Export selected elements and the bindings to review before a cross-form paste.
    /// # Errors
    /// Rejects stale sources, malformed forms and selections with no safe layout identity.
    pub fn form_clipboard_fragment(
        &mut self,
        form: &ObjectId,
        expected: &str,
        targets: &[FormTarget],
    ) -> Result<FormClipboardFragment, FormEditError> {
        let mut current = self.form_authoring_current()?;
        let (_, input) = current.form_authoring_source(form)?;
        metadata_form_edit::export_elements(&input, expected, targets)
    }

    /// Use the current project declarations without opening unrelated source files.
    #[must_use]
    pub fn form_type_options(&self) -> Vec<FormTypeOption> {
        metadata_form_edit::type_options(&self.objects)
    }

    /// Borrow the metadata owners while preparing a type catalog for presentation.
    #[must_use]
    pub fn form_type_option_views(&self) -> Vec<FormTypeOptionView<'_>> {
        metadata_form_edit::type_option_views(&self.objects)
    }

    /// Compute a semantic preview with deterministic local identity allocation.
    ///
    /// # Errors
    /// Rejects stale snapshots, unsafe operations or unavailable source write permissions.
    pub fn preview_form_edit(
        &self,
        request: &FormEditRequest,
    ) -> Result<FormEditPlan, FormEditError> {
        self.preview_form_steps(request, &[], None)
            .map(|(plan, _)| plan)
    }

    fn preview_form_steps(
        &self,
        request: &FormEditRequest,
        boundaries: &[usize],
        reviewed: Option<&PreparedFormEdit>,
    ) -> Result<(FormEditPlan, Vec<SavedEdit>), FormEditError> {
        let mut current = self.form_authoring_current()?;
        let (path, input) = current.form_authoring_source(&request.form)?;
        if !current.form_authoring_writable(&request.form, &path)? {
            return Err(EditError::ReadOnly.into());
        }
        let FormChanges {
            edit,
            assigned_ids,
            removed,
            steps,
        } = metadata_form_edit::plan_with_steps(&input, request, boundaries)?;
        current.form_new_type_references(&input, edit.output())?;
        let mut inputs = BTreeMap::from([(path.clone(), snapshot(&input))]);
        current.check_form_use_always(request, &input, edit.output(), &mut inputs)?;
        current.check_form_choice_links(request, &input, edit.output(), &mut inputs)?;
        current.check_form_choice_link_addition(request, &input, edit.output(), &mut inputs)?;
        current.form_removed_references(&request.form, &removed, &mut inputs)?;
        let module =
            current.form_handler_module(request, &path, &mut inputs, reviewed.is_some())?;
        let source_snapshot = inputs_snapshot(&inputs);
        let expected_output_snapshot = snapshot(edit.output());
        // Compare the reviewed bytes before resolving names. A rename or deletion is a
        // stale plan just like a comment-only edit, even if lookup would now fail.
        if let Some(reviewed) = reviewed
            && (source_snapshot != reviewed.source_snapshot
                || expected_output_snapshot != reviewed.expected_output_snapshot)
        {
            return Err(EditError::Conflict.into());
        }
        if let Some(module) = module {
            check_form_handlers(request, &module)?;
        }
        let plan = FormEditPlan {
            path,
            inputs: inputs.keys().cloned().collect(),
            prepared: PreparedFormEdit {
                request: request.clone(),
                source_snapshot,
                expected_output_snapshot,
            },
            assigned_ids,
            edit,
            input_snapshots: inputs,
        };
        Ok((plan, steps))
    }

    /// Reconstruct an approved preview; client-supplied XML is never accepted as a write capability.
    ///
    /// # Errors
    /// Rejects source changes or a result hash that differs from the reviewed semantic request.
    pub fn preview_prepared_form_edit(
        &self,
        prepared: &PreparedFormEdit,
    ) -> Result<FormEditPlan, FormEditError> {
        self.preview_form_steps(&prepared.request, &[], Some(prepared))
            .map(|(plan, _)| plan)
    }

    /// Publish exactly one reviewed managed-form payload under the shared metadata write guard.
    ///
    /// # Errors
    /// Returns conflicts, protections and IO errors. `Committed` means the source was written but
    /// refreshing the workspace failed; callers must inspect instead of replaying that request.
    pub fn apply_form_edit(
        &mut self,
        prepared: &PreparedFormEdit,
    ) -> Result<FormEditResult, FormEditError> {
        self.apply_form_edit_steps(prepared, &[])
    }

    /// Publish the final draft atomically and retain the individual user actions for replay.
    ///
    /// # Errors
    /// In addition to publication errors, rejects inconsistent operation boundaries.
    pub fn apply_form_edit_steps(
        &mut self,
        prepared: &PreparedFormEdit,
        boundaries: &[usize],
    ) -> Result<FormEditResult, FormEditError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let (plan, mut steps) =
            self.preview_form_steps(&prepared.request, boundaries, Some(prepared))?;
        if plan.is_empty() {
            return Ok(FormEditResult {
                form: prepared.request.form.clone(),
                snapshot: snapshot(plan.output()),
                assigned_ids: plan.assigned_ids,
                refresh: None,
            });
        }
        let after = snapshot(plan.output());
        if boundaries.is_empty() {
            steps.push(plan.edit.history());
        }
        let refresh = self.publish_form_plan(
            &plan.path,
            &plan.input_snapshots,
            &plan.edit,
            prepared.request.requires_existing_handler(),
        );
        if refresh.is_ok() || matches!(&refresh, Err(FormEditError::Committed(_))) {
            for step in steps {
                self.record_edit(
                    EditedSource::Form(prepared.request.form.clone()),
                    HistoryStep::Scalar(step),
                );
            }
        }
        Ok(FormEditResult {
            form: prepared.request.form.clone(),
            snapshot: after,
            assigned_ids: plan.assigned_ids,
            refresh: Some(refresh?),
        })
    }

    /// A webview may inspect session history without receiving its replacement bytes.
    #[must_use]
    pub fn form_edit_history(&self, form: &ObjectId, expected: &str) -> FormEditHistory {
        let Some(history) = self.edit_history.get(&EditedSource::Form(form.clone())) else {
            return FormEditHistory::default();
        };
        let ready = |step: Option<&HistoryStep>, undo| matches!(step, Some(HistoryStep::Scalar(edit)) if edit.matches_snapshot(expected, undo));
        FormEditHistory {
            undo: ready(history.undo.last(), true),
            redo: ready(history.redo.last(), false),
        }
    }

    /// Replay a backend-owned form edit under the same guard and dependency checks as a new edit.
    ///
    /// # Errors
    /// Rejects stale snapshots, changed permissions, external references and missing history.
    pub fn replay_form_edit(
        &mut self,
        form: &ObjectId,
        expected: &str,
        undo: bool,
    ) -> Result<FormEditResult, FormEditError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let source = EditedSource::Form(form.clone());
        let history = self
            .edit_history
            .get(&source)
            .ok_or(EditError::HistoryUnavailable)?;
        let step = if undo {
            history.undo.last()
        } else {
            history.redo.last()
        };
        let Some(HistoryStep::Scalar(saved)) = step else {
            return Err(EditError::HistoryUnavailable.into());
        };
        let mut current = self.form_authoring_current()?;
        let (path, input) = current.form_authoring_source(form)?;
        if !current.form_authoring_writable(form, &path)? {
            return Err(EditError::ReadOnly.into());
        }
        if snapshot(&input) != expected {
            return Err(EditError::Conflict.into());
        }
        let edit = saved.replay(&input, undo)?;
        let step = HistoryStep::Scalar(saved.clone());
        current.form_new_type_references(&input, edit.output())?;
        let removals = metadata_form_edit::removed_targets(&input, edit.output())?;
        let mut inputs = BTreeMap::from([(path.clone(), expected.to_owned())]);
        current.form_removed_references(form, &removals, &mut inputs)?;
        let after = snapshot(edit.output());
        let refresh = self.publish_form_plan(&path, &inputs, &edit, false);
        if refresh.is_ok() || matches!(&refresh, Err(FormEditError::Committed(_))) {
            self.advance_edit(&source, step, undo);
        }
        Ok(FormEditResult {
            form: form.clone(),
            snapshot: after,
            assigned_ids: Vec::new(),
            refresh: Some(refresh?),
        })
    }

    fn publish_form_plan(
        &mut self,
        path: &PathBuf,
        inputs: &BTreeMap<PathBuf, String>,
        edit: &EditPlan,
        strict: bool,
    ) -> Result<RefreshReport, FormEditError> {
        let lease = SourceLease::acquire(
            self.project().root(),
            &inputs
                .keys()
                .map(|path| self.project().source().join(path))
                .collect::<Vec<_>>(),
        )
        .map_err(lock_error)?;
        // A dependency may change between preflight and lease acquisition; protect the reviewed set.
        for (path, expected) in inputs {
            let absolute = self
                .source
                .checked_file(path)
                .map_err(WorkspaceError::Source)?
                .ok_or(EditError::Conflict)?;
            if strict
                && (absolute != self.project().source().join(path)
                    || !lease
                        .owns(self.project().root(), &absolute)
                        .map_err(lock_error)?)
            {
                return Err(EditError::Conflict.into());
            }
            let input = read_text(&absolute, MAX_TEXT_BYTES).map_err(EditError::Io)?;
            if snapshot(&input) != *expected {
                return Err(EditError::Conflict.into());
            }
        }
        self.generation
            .checked_add(1)
            .ok_or(WorkspaceError::GenerationExhausted)?;
        edit.publish(self.project().source(), path)?;
        self.changed_paths(std::slice::from_ref(path))
            .map_err(|error| FormEditError::Committed(Box::new(error)))
    }

    const fn swap_support_parses(&mut self, other: &mut Self) {
        std::mem::swap(
            &mut self.support_descriptors,
            &mut other.support_descriptors,
        );
        self.support_rules.swap_parsed(&mut other.support_rules);
    }

    fn form_authoring_current(&self) -> Result<Self, FormEditError> {
        let source = self.source.reopen().map_err(WorkspaceError::Source)?;
        let mut current = Self::open(source)?;
        current.source_protections = self.source_protections.clone();
        Ok(current)
    }

    fn form_new_type_references(&mut self, input: &str, output: &str) -> Result<(), FormEditError> {
        let targets = |text: &str| -> Result<Vec<ObjectId>, FormEditError> {
            Ok(crate::project::forms::parse("authoring", text.to_owned())?
                .references
                .into_iter()
                .filter(|reference| {
                    reference.property.namespace.as_deref() == Some("http://v8.1c.ru/8.1/data/core")
                        && matches!(reference.property.name.as_str(), "Type" | "TypeSet")
                })
                .filter_map(|reference| metadata_form_edit::type_reference(&reference.target))
                .collect())
        };
        let before = targets(input)?;
        for target in targets(output)? {
            if !before.contains(&target) {
                self.reveal_declared_object(&target)?;
            }
        }
        Ok(())
    }

    fn check_form_use_always(
        &mut self,
        request: &FormEditRequest,
        before: &str,
        after: &str,
        inputs: &mut BTreeMap<PathBuf, String>,
    ) -> Result<(), FormEditError> {
        let paths: BTreeMap<_, _> = request
            .operations
            .iter()
            .filter_map(|op| match op {
                FormOperation::SetUseAlways { path, enabled } => Some((path, enabled)),
                _ => None,
            })
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        let unsupported = || FormEditError::Invalid {
            field: "useAlways",
            reason: "unsupported_path",
        };
        let first = self
            .form_use_always_paths(&request.form, before)
            .ok_or_else(unsupported)?;
        let last = self
            .form_use_always_paths(&request.form, after)
            .ok_or_else(unsupported)?;
        if first.signature != last.signature
            || first.list != last.list
            || !paths.into_iter().all(|(path, enabled)| {
                first.fields.contains_key(path) && last.fields.get(path) == Some(enabled)
            })
        {
            return Err(unsupported());
        }
        inputs.insert(first.descriptor, first.signature);
        Ok(())
    }

    fn check_form_choice_links(
        &mut self,
        request: &FormEditRequest,
        before: &str,
        after: &str,
        inputs: &mut BTreeMap<PathBuf, String>,
    ) -> Result<(), FormEditError> {
        let changes: Vec<_> = request
            .operations
            .iter()
            .filter_map(|op| match op {
                FormOperation::SetChoiceLinkSource {
                    target,
                    parameter,
                    source,
                } => Some((target, parameter, Some(source))),
                FormOperation::RemoveChoiceLink { target, parameter } => {
                    Some((target, parameter, None))
                }
                _ => None,
            })
            .collect();
        if changes.is_empty() {
            return Ok(());
        }
        let unsupported = || FormEditError::Invalid {
            field: "choiceLink",
            reason: "unsupported_source",
        };
        let (first_deps, first) = self
            .form_choice_link_fields(&request.form, before)
            .ok_or_else(unsupported)?;
        if let [(target, parameter, None)] = changes.as_slice() {
            // Removal is an exclusive operation. The XML editor has already verified
            // the singleton and removed exactly the container; the descriptor anchors its scope.
            if request.operations.len() != 1
                || !first.iter().any(|link| {
                    &link.site.target == *target
                        && &link.site.parameter == *parameter
                        && link.site.removable
                })
            {
                return Err(unsupported());
            }
            inputs.extend(first_deps);
            return Ok(());
        }
        let (last_deps, last) = self
            .form_choice_link_fields(&request.form, after)
            .ok_or_else(unsupported)?;
        if first_deps != last_deps
            || !changes.into_iter().all(|(target, parameter, source)| {
                let Some(source) = source else { return false };
                first.iter().any(|link| {
                    &link.site.target == target
                        && &link.site.parameter == parameter
                        && link.sources.contains(source)
                }) && last.iter().any(|link| {
                    &link.site.target == target
                        && &link.site.parameter == parameter
                        && &link.site.source == source
                })
            })
        {
            return Err(unsupported());
        }
        inputs.extend(first_deps);
        Ok(())
    }

    fn check_form_choice_link_addition(
        &mut self,
        request: &FormEditRequest,
        before: &str,
        after: &str,
        inputs: &mut BTreeMap<PathBuf, String>,
    ) -> Result<(), FormEditError> {
        if !request
            .operations
            .iter()
            .any(|op| matches!(op, FormOperation::AddChoiceLink { .. }))
        {
            return Ok(());
        }
        let unsupported = || FormEditError::Invalid {
            field: "choiceLink",
            reason: "unsupported_addition",
        };
        let [
            FormOperation::AddChoiceLink {
                target,
                parameter,
                source,
            },
        ] = request.operations.as_slice()
        else {
            return Err(unsupported());
        };
        let (choices, deps) = self
            .form_choice_link_adds(&request.form, before, Some(target))
            .ok_or_else(unsupported)?;
        if !choices.iter().any(|choice| {
            &choice.target == target
                && &choice.parameter == parameter
                && choice.sources.contains(source)
        }) || !self
            .form_choice_link_fields(&request.form, after)
            .is_some_and(|(_, links)| {
                links.iter().any(|link| {
                    &link.site.target == target
                        && &link.site.parameter == parameter
                        && &link.site.source == source
                })
            })
        {
            return Err(unsupported());
        }
        inputs.extend(deps);
        Ok(())
    }

    fn form_choice_link_adds(
        &mut self,
        form: &ObjectId,
        input: &str,
        only: Option<&FormTarget>,
    ) -> Option<ChoiceLinkAdds> {
        use crate::project::metadata_form_edit::choice_link::{
            ChoiceLinkAdd, ChoicePolicy, OWNER_FILTER, empty_fields,
        };
        if self.project().configuration().project_type()
            != crate::project::ProjectType::Configuration
        {
            return None;
        }
        let owner = form.parent()?;
        let object = self.reveal_declared_object(&owner).ok()?;
        let (kind, reference) = form_object_kind(object.kind)?;
        let sites = empty_fields(input, &format!("{reference}.{}", object.name))?;
        let catalog_form = object.kind == MetadataKind::Catalog;
        if catalog_form && sites.xml_version != "2.20" {
            return None;
        }
        if sites.fields.is_empty() {
            return None;
        }
        let owner_path = self.source.object_descriptor(&owner).ok()??.path;
        let owner_xml = self.source.read_xml(&owner_path).ok()??;
        let doc = crate::project::metadata_objects::xml::document(&owner_xml).ok()?;
        let attrs = typed_choice_attributes(choice_descriptor_children(
            doc.root_element(),
            kind,
            sites.xml_version,
        )?)?;
        let qualified_owner = format!("{kind}.{}", object.name);
        let mut deps = BTreeMap::from([(owner_path, snapshot(&owner_xml))]);
        let mut catalogs = BTreeMap::new();
        let mut choices = Vec::new();
        for site in sites
            .fields
            .into_iter()
            .filter(|site| only.is_none_or(|only| only == &site.target))
        {
            if catalog_form && site.policy != ChoicePolicy::DontChange {
                continue;
            }
            let Some((parameter, sources)) = self.verified_choice_sources(
                &attrs,
                &qualified_owner,
                &site.object,
                &site.binding,
                site.policy,
                &sites.unavailable,
                sites.xml_version,
                &mut catalogs,
                &mut deps,
            ) else {
                continue;
            };
            if site.owner_filter_only && parameter != OWNER_FILTER {
                continue;
            }
            choices.push(ChoiceLinkAdd {
                target: site.target,
                policy: site.policy,
                parameter: parameter.into(),
                sources,
            });
        }
        Some((choices, deps))
    }

    #[allow(clippy::too_many_arguments)]
    fn verified_choice_sources<'a>(
        &mut self,
        attrs: &ChoiceAttributes<'a, '_>,
        owner: &str,
        object: &str,
        binding_path: &str,
        policy: crate::project::metadata_form_edit::choice_link::ChoicePolicy,
        unavailable: &std::collections::BTreeSet<String>,
        xml_version: &str,
        catalogs: &mut BTreeMap<&'a str, Option<ChoiceCatalog>>,
        deps: &mut BTreeMap<PathBuf, String>,
    ) -> Option<(&'a str, Vec<String>)> {
        use crate::project::metadata_form_edit::choice_link::{ChoicePolicy, direct_field};
        let binding = direct_field(binding_path, object)?;
        let (attr, ChoiceAttributeType::CatalogRef(catalog)) = attrs.get(binding)? else {
            return None;
        };
        let (parameter, fallback, fallback_policy) = choice_attribute_fallback(*attr, owner)?;
        if unavailable.contains(&binding_path.to_lowercase())
            || unavailable.contains(&format!("{object}.{fallback}").to_lowercase())
            || fallback_policy != policy
            || fallback == binding
        {
            return None;
        }
        let source_type = attrs.get(fallback)?.1;
        if !matches!(
            (policy, source_type),
            (ChoicePolicy::DontChange, ChoiceAttributeType::String)
                | (ChoicePolicy::Clear, ChoiceAttributeType::CatalogRef(_))
        ) || !catalogs.contains_key(catalog) && catalogs.len() >= 8
        {
            return None;
        }

        let proof = catalogs
            .entry(catalog)
            .or_insert_with(|| self.choice_catalog_fields(catalog, xml_version))
            .as_mut()?;
        let field = parameter.strip_prefix("Отбор.")?;
        let mut owner_dep = None;
        if field.to_lowercase() == "владелец" {
            let ChoiceAttributeType::CatalogRef(owner_name) = source_type else {
                return None;
            };
            if field != "Владелец"
                || policy != ChoicePolicy::Clear
                || proof.owner.as_deref() != Some(owner_name)
                || owner_name == *catalog
                || proof
                    .fields
                    .keys()
                    .any(|key| key.to_lowercase() == "владелец")
            {
                return None;
            }
            owner_dep = Some(
                proof
                    .owner_descriptor
                    .get_or_init(|| self.choice_owner_descriptor(owner_name))
                    .as_ref()?,
            );
        } else if proof.fields.get(field)?.borrowed() != source_type {
            return None;
        }
        let sources: Vec<_> = attrs
            .iter()
            .filter(|(name, (_, ty))| **name != binding && *ty == source_type)
            .map(|(field, _)| format!("{object}.{field}"))
            .filter(|path| !unavailable.contains(&path.to_lowercase()))
            .take(129)
            .collect();
        if sources.is_empty() || sources.len() > 128 {
            return None;
        }
        deps.insert(proof.path.clone(), proof.signature.clone());
        if let Some((path, signature)) = owner_dep {
            deps.insert(path.clone(), signature.clone());
        }
        Some((parameter, sources))
    }

    fn choice_catalog_fields(&mut self, name: &str, version: &str) -> Option<ChoiceCatalog> {
        let (path, source) = self.choice_catalog_source(name)?;
        let doc = crate::project::metadata_objects::xml::document(&source).ok()?;
        let node = choice_catalog_node(doc.root_element(), name, version)?;
        let fields = typed_choice_attributes(unique_md_child(node, "ChildObjects")?)?
            .into_iter()
            .map(|(name, (_, ty))| (name.to_owned(), OwnedChoiceAttributeType::from(ty)))
            .collect();
        Some(ChoiceCatalog {
            path,
            signature: snapshot(&source),
            fields,
            owner: native_choice_owner(node).map(str::to_owned),
            owner_descriptor: std::cell::OnceCell::new(),
        })
    }

    fn choice_catalog_source(&mut self, name: &str) -> Option<(PathBuf, String)> {
        crate::project::metadata_rename::validate_name(name).ok()?;
        let id = ObjectId::from_parts(None, "catalog", name);
        let object = self.reveal_declared_object(&id).ok()?;
        if object.kind != MetadataKind::Catalog || object.name != name {
            return None;
        }
        let path = self.source.object_descriptor(&id).ok()??.path;
        let source = self.source.read_xml(&path).ok()??;
        Some((path, source))
    }

    fn choice_owner_descriptor(&mut self, name: &str) -> Option<(PathBuf, String)> {
        let (path, source) = self.choice_catalog_source(name)?;
        let doc = crate::project::metadata_objects::xml::document(&source).ok()?;
        let node = choice_catalog_node(doc.root_element(), name, "2.20")?;
        let properties = unique_md_child(node, "Properties")?;
        let md = crate::project::metadata_objects::xml::MD;
        if crate::project::metadata_objects::xml::profile_scalar(
            unique_md_child(properties, "Hierarchical")?,
            (md, "Hierarchical"),
        ) != Some("false")
        {
            return None;
        }
        let owners = unique_md_child(properties, "Owners")?;
        if owners.attributes().len() != 0
            || owners.children().any(|child| {
                !child.is_text() || !child.text().is_some_and(|text| text.trim().is_empty())
            })
        {
            return None;
        }
        Some((path, snapshot(&source)))
    }

    fn form_choice_link_fields(
        &mut self,
        form: &ObjectId,
        input: &str,
    ) -> Option<(
        BTreeMap<PathBuf, String>,
        Vec<metadata_form_edit::EditableFormChoiceLink>,
    )> {
        use crate::project::{
            metadata_form_edit::choice_link::ChoicePolicy, metadata_objects::xml,
        };
        if self.project().configuration().project_type()
            != crate::project::ProjectType::Configuration
        {
            return None;
        }
        let owner = form.parent()?;
        let object = self.reveal_declared_object(&owner).ok()?;
        let (kind, reference) = form_object_kind(object.kind)?;
        let sites =
            metadata_form_edit::choice_link::sites(input, &format!("{reference}.{}", object.name))?;
        if sites.links.is_empty() {
            return None;
        }
        let descriptor = self.source.object_descriptor(&owner).ok()??.path;
        let source = self.source.read_xml(&descriptor).ok()??;
        let doc = xml::document(&source).ok()?;
        let children = choice_descriptor_children(doc.root_element(), kind, sites.xml_version)?;
        let attrs = typed_choice_attributes(children)?;
        let mut deps = BTreeMap::from([(descriptor, snapshot(&source))]);
        let mut catalogs = BTreeMap::new();
        let qualified_owner = format!("{kind}.{}", object.name);
        let mut links = Vec::new();
        for site in sites.links {
            let sources = match site.policy {
                ChoicePolicy::DontChange if sites.xml_version == "2.20" => {
                    legacy_choice_sources(&attrs, &sites.unavailable, &site)
                }
                ChoicePolicy::DontChange | ChoicePolicy::Clear
                    if object.kind == MetadataKind::Document =>
                {
                    self.verified_choice_sources(
                        &attrs,
                        &qualified_owner,
                        &site.object,
                        &site.binding,
                        site.policy,
                        &sites.unavailable,
                        sites.xml_version,
                        &mut catalogs,
                        &mut deps,
                    )
                    .filter(|(parameter, sources)| {
                        *parameter == site.parameter && sources.contains(&site.source)
                    })
                    .map(|(_, sources)| sources)
                }
                _ => None,
            };
            if let Some(sources) = sources {
                links.push(metadata_form_edit::EditableFormChoiceLink { site, sources });
            }
        }
        Some((deps, links))
    }

    // Inspect one declared owner descriptor; don't infer availability from a DataPath or scan the project.
    fn form_use_always_paths(&mut self, form: &ObjectId, input: &str) -> Option<UseAlwaysOwner> {
        use crate::project::metadata_objects::xml::{self, MD};
        if self.project().configuration().project_type()
            != crate::project::ProjectType::Configuration
        {
            return None;
        }
        let owner = form.parent()?;
        let object = self.reveal_declared_object(&owner).ok()?;
        let (kind, reference) = form_object_kind(object.kind)?;
        let table = format!("{kind}.{}", object.name);
        let scope = metadata_form_edit::use_always::inspect(
            input,
            &format!("{reference}.{}", object.name),
            &table,
        )?;
        if scope.xml_version == "2.22"
            && self
                .project()
                .configuration()
                .build_settings()
                .platform_version()?
                .as_str()
                != "8.5.4.2072"
        {
            return None;
        }
        let descriptor = self.source.object_descriptor(&owner).ok()??.path;
        let source = self.source.read_xml(&descriptor).ok()??;
        let doc = xml::document(&source).ok()?;
        let root = doc.root_element();
        if !root.has_tag_name((MD, "MetaDataObject"))
            || root.attribute("version") != Some(scope.xml_version)
        {
            return None;
        }
        let owner = unique_md_child(root, kind)?;
        let children = unique_md_child(owner, "ChildObjects")?;
        let list = scope.list;
        let fields = use_always_md_fields(scope, children)?;
        Some(UseAlwaysOwner {
            descriptor,
            signature: snapshot(&source),
            fields,
            list,
        })
    }

    fn form_authoring_source(
        &mut self,
        form: &ObjectId,
    ) -> Result<(PathBuf, String), FormEditError> {
        let object = self.reveal_declared_object(form)?;
        if !matches!(object.kind, MetadataKind::Form | MetadataKind::CommonForm) {
            return Err(FormEditError::Invalid {
                field: "form",
                reason: "not_form",
            });
        }
        let path = self
            .source
            .managed_form_payload(form)
            .map_err(WorkspaceError::Source)?
            .ok_or(FormEditError::Invalid {
                field: "form",
                reason: "not_managed_form",
            })?;
        let input = self
            .source
            .read_xml(&path)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?;
        Ok((path, input))
    }

    fn form_authoring_writable(
        &mut self,
        form: &ObjectId,
        path: &std::path::Path,
    ) -> Result<bool, FormEditError> {
        let absolute = self.project().source().join(path);
        let available = match SourceLease::check(self.project().root(), &absolute) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(error) => return Err(EditError::Io(error).into()),
        };
        Ok(available
            && self.can_edit(form, path)?
            && !std::fs::metadata(absolute)
                .map_err(EditError::Io)?
                .permissions()
                .readonly())
    }

    fn form_handler_module(
        &self,
        request: &FormEditRequest,
        form_path: &Path,
        inputs: &mut BTreeMap<PathBuf, String>,
        reviewed: bool,
    ) -> Result<Option<String>, FormEditError> {
        let strict = request.requires_existing_handler();
        if !strict && !request.operations.iter().any(|operation| {
            matches!(operation, FormOperation::PasteElements { bindings, .. } if !bindings.handlers.is_empty())
        }) {
            return Ok(None);
        }
        if strict && self.project().configuration().project_type() == ProjectType::Extension {
            return Err(FormEditError::Invalid {
                field: "form",
                reason: "extension_handler_unsupported",
            });
        }
        let path = if strict {
            let Some(module) = self
                .source
                .module(&request.form, ModuleRole::Module)
                .map_err(WorkspaceError::Source)?
            else {
                return Err(if reviewed {
                    EditError::Conflict.into()
                } else {
                    FormEditError::Invalid {
                        field: "module",
                        reason: "missing_module",
                    }
                });
            };
            if module.path != form_path.with_extension("").join("Module.bsl") {
                return Err(EditError::UnsafePath.into());
            }
            if self.source_protections.blocks(&module.path, None) {
                return Err(EditError::ReadOnly.into());
            }
            module.path
        } else {
            self.source
                .sources(&request.form)
                .map_err(WorkspaceError::Source)?
                .into_iter()
                .find(|source| matches!(source.role, SourceRole::Module(_)))
                .ok_or(FormEditError::Invalid {
                    field: "bindings",
                    reason: "unknown_handler",
                })?
                .path
        };
        let absolute = self
            .source
            .checked_file(&path)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::Conflict)?;
        if strict && absolute != self.project().source().join(&path) {
            return Err(EditError::UnsafePath.into());
        }
        SourceLease::check(self.project().root(), &absolute).map_err(lock_error)?;
        let module = read_text(&absolute, MAX_TEXT_BYTES).map_err(EditError::Io)?;
        let hash = snapshot(&module);
        if inputs.get(&path).is_some_and(|previous| *previous != hash) {
            return Err(EditError::Conflict.into());
        }
        inputs.insert(path, hash);
        Ok(Some(module))
    }

    /// Identifier and string references are review candidates; dynamic BSL cannot be proven unused.
    fn form_removed_references(
        &self,
        form: &ObjectId,
        removals: &[RemovedFormTarget],
        inputs: &mut BTreeMap<PathBuf, String>,
    ) -> Result<(), FormEditError> {
        if removals.is_empty() {
            return Ok(());
        }
        for source in self.source.sources(form).map_err(WorkspaceError::Source)? {
            if !matches!(source.role, SourceRole::Module(_)) {
                continue;
            }
            if self.source_protections.blocks(&source.path, None) {
                return Err(EditError::ReadOnly.into());
            }
            let absolute = self
                .source
                .checked_file(&source.path)
                .map_err(WorkspaceError::Source)?
                .ok_or(EditError::Conflict)?;
            SourceLease::check(self.project().root(), &absolute).map_err(lock_error)?;
            let module = read_text(&absolute, MAX_TEXT_BYTES).map_err(EditError::Io)?;
            inputs.insert(source.path.clone(), snapshot(&module));
            if removals.iter().all(|removal| removal.force) {
                continue;
            }
            let tokens = bsl::tokens(&module).map_err(|_| FormEditError::Invalid {
                field: "module",
                reason: "unavailable_reference_analysis",
            })?;
            for removal in removals.iter().filter(|removal| !removal.force) {
                let paths: Vec<_> = tokens
                    .iter()
                    .filter(|token| matches!(token.kind, bsl::Kind::Word | bsl::Kind::String))
                    .filter(|token| {
                        let value = module[token.range.clone()].trim_matches('"').to_lowercase();
                        removal.names.contains(&value)
                            || removal.scan_qualified_strings
                                && metadata_form_edit::identifier_parts(&value)
                                    .any(|part| removal.names.iter().any(|name| name == part))
                    })
                    .take(if removal.scan_qualified_strings {
                        32
                    } else {
                        usize::MAX
                    })
                    .map(|token| format!("{}:{}", source.path.display(), token.range.start))
                    .collect();
                if !paths.is_empty() {
                    return Err(FormEditError::References {
                        target: removal.target.clone(),
                        paths,
                    });
                }
            }
        }
        Ok(())
    }
}

fn check_form_handlers(request: &FormEditRequest, module: &str) -> Result<(), FormEditError> {
    for operation in &request.operations {
        match operation {
            FormOperation::SetEvent {
                event,
                handler,
                require_existing: true,
                ..
            } => {
                let name = handler.as_deref().ok_or(FormEditError::Invalid {
                    field: "handler",
                    reason: "handler_required",
                })?;
                forms::check_existing_form_handler(module, name, event).map_err(|reason| {
                    FormEditError::Invalid {
                        field: "handler",
                        reason,
                    }
                })?;
            }
            FormOperation::PasteElements { bindings, .. } => {
                for name in bindings.handlers.values() {
                    if !matches!(forms::handler_range(module, name), Ok(Some(_))) {
                        return Err(FormEditError::Invalid {
                            field: "bindings",
                            reason: "unknown_handler",
                        });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn inputs_snapshot(inputs: &BTreeMap<PathBuf, String>) -> String {
    let mut fingerprint = String::from("managed-form-inputs-1\n");
    for (path, hash) in inputs {
        let path = path.to_string_lossy();
        let _ = writeln!(fingerprint, "{}:{path}:{hash}", path.len());
    }
    snapshot(&fingerprint)
}

fn lock_error(error: std::io::Error) -> EditError {
    if error.kind() == std::io::ErrorKind::WouldBlock {
        EditError::Busy
    } else {
        EditError::Io(error)
    }
}

const fn form_object_kind(kind: MetadataKind) -> Option<(&'static str, &'static str)> {
    match kind {
        MetadataKind::Document => Some(("Document", "DocumentObject")),
        MetadataKind::Catalog => Some(("Catalog", "CatalogObject")),
        _ => None,
    }
}

type ChoiceLinkAdds = (
    Vec<metadata_form_edit::choice_link::ChoiceLinkAdd>,
    BTreeMap<PathBuf, String>,
);
struct ChoiceCatalog {
    path: PathBuf,
    signature: String,
    fields: BTreeMap<String, OwnedChoiceAttributeType>,
    owner: Option<String>,
    owner_descriptor: std::cell::OnceCell<Option<(PathBuf, String)>>,
}

fn choice_catalog_node<'a, 'i>(
    root: roxmltree::Node<'a, 'i>,
    name: &str,
    version: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    use crate::project::metadata_objects::xml::MD;
    if !root.has_tag_name((MD, "MetaDataObject")) || root.attribute("version") != Some(version) {
        return None;
    }
    let catalog = unique_md_child(root, "Catalog")?;
    (use_always_md_name(catalog)? == name).then_some(catalog)
}

/// Owner is a standard field; its exact type comes from one declared catalog.
fn native_choice_owner<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    use crate::project::metadata_objects::xml::{MD, profile_scalar};
    const XR: &str = "http://v8.1c.ru/8.3/xcf/readable";
    const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    let properties = unique_md_child(node, "Properties")?;
    let property = |key| profile_scalar(unique_md_child(properties, key)?, (MD, key));
    if property("SubordinationUse") != Some("ToItems")
        || !matches!(
            (property("Hierarchical"), property("HierarchyType")),
            (Some("false"), _) | (Some("true"), Some("HierarchyOfItems"))
        )
    {
        return None;
    }
    let owners = unique_md_child(properties, "Owners")?;
    if owners.attributes().len() != 0 {
        return None;
    }
    let mut members = owners.children().filter(|child| {
        !child.is_text() || !child.text().is_some_and(|text| text.trim().is_empty())
    });
    let catalog = members.next()?;
    if members.next().is_some()
        || !catalog.has_tag_name((XR, "Item"))
        || catalog.attributes().len() != 1
        || catalog.children().any(|child| !child.is_text())
    {
        return None;
    }
    let (prefix, kind) = catalog.attribute((XSI, "type"))?.split_once(':')?;
    if kind != "MDObjectRef" || catalog.lookup_namespace_uri(Some(prefix)) != Some(XR) {
        return None;
    }
    let name = catalog.text()?.strip_prefix("Catalog.")?;
    crate::project::metadata_rename::validate_name(name).ok()?;
    Some(name)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ChoiceAttributeType<'a> {
    String,
    CatalogRef(&'a str),
}

enum OwnedChoiceAttributeType {
    String,
    CatalogRef(String),
}

impl OwnedChoiceAttributeType {
    fn from(value: ChoiceAttributeType<'_>) -> Self {
        match value {
            ChoiceAttributeType::String => Self::String,
            ChoiceAttributeType::CatalogRef(name) => Self::CatalogRef(name.to_owned()),
        }
    }

    fn borrowed(&self) -> ChoiceAttributeType<'_> {
        match self {
            Self::String => ChoiceAttributeType::String,
            Self::CatalogRef(name) => ChoiceAttributeType::CatalogRef(name),
        }
    }
}

fn choice_descriptor_children<'a, 'i>(
    root: roxmltree::Node<'a, 'i>,
    kind: &str,
    version: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    use crate::project::metadata_objects::xml::MD;
    if !root.has_tag_name((MD, "MetaDataObject")) || root.attribute("version") != Some(version) {
        return None;
    }
    unique_md_child(unique_md_child(root, kind)?, "ChildObjects")
}

fn choice_attribute_fallback<'a>(
    attr: roxmltree::Node<'a, '_>,
    owner: &str,
) -> Option<(
    &'a str,
    &'a str,
    crate::project::metadata_form_edit::choice_link::ChoicePolicy,
)> {
    let list = unique_md_child(unique_md_child(attr, "Properties")?, "ChoiceParameterLinks")?;
    let (parameter, path, policy) = metadata_form_edit::choice_link::singleton(list)?;
    let full = path.text()?;
    let name = full.strip_prefix(owner)?.strip_prefix(".Attribute.")?;
    crate::project::metadata_rename::validate_name(name).ok()?;
    Some((parameter, name, policy))
}

type ChoiceAttributes<'a, 'i> =
    BTreeMap<&'a str, (roxmltree::Node<'a, 'i>, ChoiceAttributeType<'a>)>;

fn typed_choice_attributes<'a, 'i>(
    children: roxmltree::Node<'a, 'i>,
) -> Option<ChoiceAttributes<'a, 'i>> {
    use crate::project::{
        metadata_edit::types::CFG,
        metadata_objects::xml::{MD, profile_scalar},
    };
    const V8: &str = "http://v8.1c.ru/8.1/data/core";
    const XS: &str = "http://www.w3.org/2001/XMLSchema";
    let mut fields = BTreeMap::new();
    let mut names = std::collections::BTreeSet::new();
    for field in children
        .children()
        .filter(|node| node.has_tag_name((MD, "Attribute")))
    {
        let name = use_always_md_name(field)?;
        if names.len() >= 2048 || !names.insert(name.to_lowercase()) {
            return None;
        }
        let Some(types) =
            unique_md_child(field, "Properties").and_then(|node| unique_md_child(node, "Type"))
        else {
            continue;
        };
        let mut members = types
            .children()
            .filter(|node| node.has_tag_name((V8, "Type")));
        let Some(member) = members.next() else {
            continue;
        };
        if members.next().is_some() {
            continue;
        }
        let Some((prefix, kind)) =
            profile_scalar(member, (V8, "Type")).and_then(|text| text.split_once(':'))
        else {
            continue;
        };
        let ty = match (member.lookup_namespace_uri(Some(prefix)), kind) {
            (Some(XS), "string")
                if types
                    .children()
                    .filter(roxmltree::Node::is_element)
                    .all(|node| node == member || node.has_tag_name((V8, "StringQualifiers"))) =>
            {
                ChoiceAttributeType::String
            }
            (Some(CFG), kind)
                if types.children().filter(roxmltree::Node::is_element).count() == 1 =>
            {
                let Some(catalog) = kind.strip_prefix("CatalogRef.") else {
                    continue;
                };
                ChoiceAttributeType::CatalogRef(catalog)
            }
            _ => continue,
        };
        fields.insert(name, (field, ty));
    }
    Some(fields)
}

fn legacy_choice_sources(
    fields: &ChoiceAttributes<'_, '_>,
    unavailable: &std::collections::BTreeSet<String>,
    site: &metadata_form_edit::choice_link::LinkSite,
) -> Option<Vec<String>> {
    use crate::project::metadata_form_edit::choice_link::direct_field;
    let binding = direct_field(&site.binding, &site.object)?;
    let source = direct_field(&site.source, &site.object)?;
    if !matches!(fields.get(binding)?.1, ChoiceAttributeType::CatalogRef(_))
        || fields.get(source)?.1 != ChoiceAttributeType::String
        || unavailable.contains(&site.source.to_lowercase())
        || unavailable.contains(&site.binding.to_lowercase())
    {
        return None;
    }
    let sources: Vec<_> = fields
        .iter()
        .filter(|(_, (_, ty))| *ty == ChoiceAttributeType::String)
        .map(|(name, _)| format!("{}.{name}", site.object))
        .filter(|path| !unavailable.contains(&path.to_lowercase()))
        .take(129)
        .collect();
    (sources.len() <= 128).then_some(sources)
}

fn use_always_md_fields(
    scope: metadata_form_edit::use_always::Scope,
    children: roxmltree::Node<'_, '_>,
) -> Option<BTreeMap<String, bool>> {
    use crate::project::metadata_objects::xml::MD;
    let metadata_form_edit::use_always::Scope {
        name,
        values,
        list,
        projection,
        ..
    } = scope;
    let mut fields = BTreeMap::new();
    let mut spelling_counts = BTreeMap::<_, usize>::new();
    for value in &values {
        *spelling_counts.entry(value.to_lowercase()).or_default() += 1;
    }
    let ambiguous = |path: &str| {
        let lower = path.to_lowercase();
        spelling_counts.contains_key(&format!("~{lower}"))
            || spelling_counts.get(&lower).copied().unwrap_or(0)
                > usize::from(values.contains(path))
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut register = |path: &str| {
        if seen.len() >= 2048 || !seen.insert(path.to_lowercase()) {
            return None;
        }
        if !ambiguous(path) {
            fields.insert(path.to_owned(), values.contains(path) == list);
        }
        Some(())
    };
    let mut owner_names = std::collections::BTreeSet::new();
    for child in children.children().filter(|node| {
        node.has_tag_name((MD, "Attribute")) || node.has_tag_name((MD, "TabularSection"))
    }) {
        let field = use_always_md_name(child)?;
        if owner_names.len() >= 2048 || !owner_names.insert(field.to_lowercase()) {
            return None;
        }
        let path = format!("{name}.{field}");
        if child.has_tag_name((MD, "Attribute")) {
            if let Some(projected) = &projection {
                for (_, alias) in projected.iter().filter(|(column, _)| column == field) {
                    register(&format!("{name}.{alias}"))?;
                }
            } else {
                register(&path)?;
            }
            continue;
        }
        if list {
            continue;
        }
        // Only declared custom columns were verified in the native
        // client. An explicitly configured whole section is a separate case.
        if ambiguous(&path) || values.contains(&path) {
            continue;
        }
        if let Some(columns) = unique_md_child(child, "ChildObjects") {
            for column in columns
                .children()
                .filter(|node| node.has_tag_name((MD, "Attribute")))
            {
                register(&format!("{path}.{}", use_always_md_name(column)?))?;
            }
        }
    }
    Some(fields)
}

struct UseAlwaysOwner {
    list: bool,
    descriptor: PathBuf,
    signature: String,
    fields: BTreeMap<String, bool>,
}

fn use_always_md_name<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
    let name = unique_md_child(unique_md_child(node, "Properties")?, "Name")?.text()?;
    crate::project::metadata_rename::validate_name(name).ok()?;
    Some(name)
}

fn unique_md_child<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    let mut matches = node
        .children()
        .filter(|child| child.has_tag_name((crate::project::metadata_objects::xml::MD, name)));
    let child = matches.next()?;
    matches.next().is_none().then_some(child)
}
