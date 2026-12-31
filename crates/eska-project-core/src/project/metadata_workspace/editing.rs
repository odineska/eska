//! Property mutations share the checked source resolver, support rules and invalidation boundary.

use crate::project::metadata_edit::EditingProfile;
use std::path::PathBuf;

use super::{
    ProjectSession, PropertyEditPlan, PropertyReplay, RefreshReport, WorkspaceError,
    editing_history::HistoryStep,
};
use crate::project::{
    designer_source::SourceLocation,
    metadata_edit::{
        DocumentFailure, EditError, EditPlan, EditingDocument, FieldStep, PropertyChange,
        PropertyDiagnostic, PropertyEditing, PropertyFileEdit, numbering,
    },
    metadata_model::{MetadataKind, ObjectId},
    metadata_rename::transaction::Guard,
    metadata_write::FileChange,
    support::State,
};

/// Source mapping accompanies a fresh editable snapshot, never client-provided paths.
#[derive(Debug)]
pub struct EditingSnapshot {
    pub properties: PropertyEditing,
    pub path: PathBuf,
    pub writable: bool,
    pub undo: Option<super::HistoryOperation>,
    pub redo: Option<super::HistoryOperation>,
    pub context_snapshot: Option<String>,
    pub linked_objects: usize,
}

/// Reuse the planner's path predicates. A token on the owner does not bind every field.
#[must_use]
pub fn property_requires_context(owner: MetadataKind, path: &[FieldStep]) -> bool {
    numbering::linked_field(owner, path)
        || super::editing_characteristic::path_is_characteristic_type(path)
        || super::editing_dimensions::path_is_dimensions(path)
        || super::editing_calculation_links::calculation_list(path).is_some()
}

/// A type choice carries semantic identity and optional metadata context for presentation.
#[derive(Debug)]
pub struct PropertyTypeChoice {
    pub key: crate::project::metadata_model::PropertyKey,
    pub object: Option<super::ObjectSummary>,
}

/// Source failures and editing failures retain their own stable machine categories.
#[derive(Debug)]
pub enum PropertyEditError {
    Workspace(Box<WorkspaceError>),
    /// The bytes were published, but refreshing the session failed; do not repeat the write.
    Committed(Box<WorkspaceError>),
    Edit(EditError),
    /// Preserve the declared owner of a failed dependent field for both human and AI clients.
    Related {
        object_id: ObjectId,
        name: String,
        error: EditError,
    },
}

impl From<WorkspaceError> for PropertyEditError {
    /// Preserve original source and generation diagnostics at the editing boundary.
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(Box::new(value))
    }
}

impl From<EditError> for PropertyEditError {
    /// Keep mutation diagnostics independent of localization and transport.
    fn from(value: EditError) -> Self {
        Self::Edit(value)
    }
}

/// Only the primary document planner can attach evidence to a property rejection.
#[derive(Debug)]
#[non_exhaustive]
pub enum PropertyFailure {
    Other(PropertyEditError),
    Diagnosed(PropertyDiagnostic),
}

impl From<PropertyFailure> for PropertyEditError {
    fn from(failure: PropertyFailure) -> Self {
        match failure {
            PropertyFailure::Other(error) => error,
            PropertyFailure::Diagnosed(reason) => Self::Edit(reason.into()),
        }
    }
}

impl From<DocumentFailure> for PropertyFailure {
    fn from(failure: DocumentFailure) -> Self {
        match failure {
            DocumentFailure::Other(error) => error.into(),
            DocumentFailure::Diagnosed(reason) => Self::Diagnosed(reason),
        }
    }
}

impl From<WorkspaceError> for PropertyFailure {
    fn from(error: WorkspaceError) -> Self {
        Self::Other(error.into())
    }
}

impl From<EditError> for PropertyFailure {
    fn from(error: EditError) -> Self {
        Self::Other(error.into())
    }
}

impl From<PropertyEditError> for PropertyFailure {
    fn from(error: PropertyEditError) -> Self {
        Self::Other(error)
    }
}

impl ProjectSession {
    /// Read allowed existing data types without indexing or reading unrelated descriptors.
    ///
    /// # Errors
    /// Rejects stale object addresses and fields which do not support type selection.
    pub fn property_type_choices(
        &mut self,
        id: &ObjectId,
        path: &[FieldStep],
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        use crate::project::metadata_edit::{ScalarSchema, ValueDomain, types};
        use crate::project::metadata_model::PropertyKey;
        let snapshot = self.property_fields(id)?;
        let field = snapshot
            .properties
            .fields
            .iter()
            .find(|field| field.path == path)
            .ok_or(EditError::UnsupportedValue)?;
        if let ScalarSchema::Types { domain, .. } = field.schema {
            if domain == crate::project::metadata_edit::TypeDomain::PredefinedCharacteristic {
                return self.characteristic_type_choices(id, path);
            }
            return self.type_set_choices(domain, id);
        }
        let (reference_only, parameter) = match field.schema {
            ScalarSchema::DataType { reference_only, .. } => (reference_only, false),
            ScalarSchema::Value {
                domain: Some(ValueDomain::ChoiceParameter),
                ..
            } => (false, true),
            _ => return Err(EditError::UnsupportedValue.into()),
        };
        let mut choices: Vec<_> = types::PRIMITIVES
            .iter()
            .filter(|(namespace, _)| {
                !reference_only && (!parameter || *namespace == "http://www.w3.org/2001/XMLSchema")
            })
            .map(|(namespace, name)| PropertyTypeChoice {
                key: PropertyKey {
                    namespace: Some((*namespace).to_owned()),
                    name: (*name).to_owned(),
                },
                object: None,
            })
            .collect();
        let sibling_types: Vec<_> = snapshot
            .properties
            .fields
            .iter()
            .filter_map(|other| {
                if parameter
                    || other.path == path
                    || other.path.len() != path.len()
                    || other.path[..other.path.len() - 1] != path[..path.len() - 1]
                {
                    return None;
                }
                if let ScalarSchema::DataType { key, .. } = &other.schema {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        let root = self.source.root().id();
        for (prefix, tag) in types::REFERENCE_TYPES {
            let kind = MetadataKind::from_xml_tag(tag).map_err(|_| EditError::UnsupportedValue)?;
            for object in self.objects.values().filter(|object| {
                object.kind == kind && object.parent.is_none() && &object.id != root
            }) {
                choices.push(PropertyTypeChoice {
                    key: PropertyKey {
                        namespace: Some(types::CFG.to_owned()),
                        name: format!("{prefix}.{}", object.name),
                    },
                    object: Some(object.clone()),
                });
            }
        }
        choices.retain(|choice| !sibling_types.contains(&&choice.key));
        Ok(choices)
    }

    pub(super) fn type_set_choices(
        &mut self,
        domain: crate::project::metadata_edit::TypeDomain,
        owner: &ObjectId,
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        use crate::project::metadata_edit::{TypeDomain, type_sets, types};
        use crate::project::metadata_model::PropertyKey;
        if domain == TypeDomain::CubeDimension {
            return self.cube_dimension_choices(owner);
        }
        if domain == TypeDomain::EventSource {
            let owners: Vec<_> = self
                .objects
                .values()
                .filter(|object| {
                    object.kind == MetadataKind::CalculationRegister && object.parent.is_none()
                })
                .map(|object| object.id.clone())
                .collect();
            for owner in owners {
                self.children(
                    &super::NodeId::Object(owner),
                    crate::project::configurator::TreeOptions::default(),
                )?;
            }
        }
        let mut choices: Vec<_> = types::PRIMITIVES
            .iter()
            .chain(std::iter::once(&(
                "http://www.w3.org/2001/XMLSchema",
                "base64Binary",
            )))
            .filter(|(namespace, name)| type_sets::primitive(domain, namespace, name))
            .map(|(namespace, name)| PropertyTypeChoice {
                key: PropertyKey {
                    namespace: Some((*namespace).to_owned()),
                    name: (*name).to_owned(),
                },
                object: None,
            })
            .collect();
        if domain == TypeDomain::ExternalTableColumn {
            choices.extend(self.external_table_type_choices(owner)?);
        }
        if domain == TypeDomain::DimensionField {
            let source = owner
                .parent()
                .and_then(|table| table.parent())
                .and_then(|cube| cube.parent())
                .ok_or(EditError::UnsupportedValue)?;
            self.children(
                &super::NodeId::Object(source.clone()),
                crate::project::configurator::TreeOptions::default(),
            )?;
            let cubes: Vec<_> = self
                .objects
                .values()
                .filter(|object| {
                    object.kind == MetadataKind::ExternalDataCube
                        && object.parent.as_ref() == Some(&source)
                })
                .map(|object| object.id.clone())
                .collect();
            let mut references = Vec::new();
            for cube in cubes {
                references.extend(self.dimension_table_choices(&cube)?);
            }
            references.sort_by(|left, right| left.key.name.cmp(&right.key.name));
            choices.extend(references);
        }
        for (family, kind) in type_sets::families(domain) {
            if domain == TypeDomain::EventSource && kind != MetadataKind::DefinedType {
                choices.push(PropertyTypeChoice {
                    key: PropertyKey {
                        namespace: Some(types::CFG.to_owned()),
                        name: family.clone(),
                    },
                    object: None,
                });
            }
            choices.extend(
                self.objects
                    .values()
                    .filter(|object| {
                        object.kind == kind
                            && (object.parent.is_none() || kind == MetadataKind::Recalculation)
                            && &object.id != self.source.root().id()
                    })
                    .map(|object| PropertyTypeChoice {
                        key: PropertyKey {
                            namespace: Some(types::CFG.to_owned()),
                            name: object
                                .parent
                                .as_ref()
                                .and_then(|parent| self.objects.get(parent))
                                .map_or_else(
                                    || format!("{family}.{}", object.name),
                                    |parent| format!("{family}.{}.{}", parent.name, object.name),
                                ),
                        },
                        object: Some(object.clone()),
                    }),
            );
        }
        Ok(choices)
    }

    fn external_table_type_choices(
        &mut self,
        owner: &ObjectId,
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        use crate::project::metadata_edit::type_sets;
        let source = owner
            .parent()
            .and_then(|table| table.parent())
            .ok_or(EditError::UnsupportedValue)?;
        self.children(
            &super::NodeId::Object(source.clone()),
            crate::project::configurator::TreeOptions::default(),
        )?;
        let mut choices = Vec::new();
        for object in self.objects.values().filter(|object| {
            object.kind == MetadataKind::ExternalDataTable
                && object.parent.as_ref() == Some(&source)
        }) {
            let Some(key) = type_sets::external_table_key(&object.id) else {
                continue;
            };
            let (_, input) = self.editing_source(&object.id)?;
            if type_sets::external_object_table(&input, &key.name)? {
                choices.push(PropertyTypeChoice {
                    key,
                    object: Some(object.clone()),
                });
            }
        }
        choices.sort_by(|left, right| left.key.name.cmp(&right.key.name));
        Ok(choices)
    }

    fn cube_dimension_choices(
        &mut self,
        owner: &ObjectId,
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        let cube = owner.parent().ok_or(EditError::UnsupportedValue)?;
        self.dimension_table_choices(&cube)
    }

    fn dimension_table_choices(
        &mut self,
        cube: &ObjectId,
    ) -> Result<Vec<PropertyTypeChoice>, PropertyEditError> {
        self.children(
            &super::NodeId::Object(cube.clone()),
            crate::project::configurator::TreeOptions::default(),
        )?;
        let mut choices: Vec<_> = self
            .objects
            .values()
            .filter(|object| {
                object.parent.as_ref() == Some(cube)
                    && object.kind == MetadataKind::ExternalDimensionTable
            })
            .filter_map(|object| {
                Some(PropertyTypeChoice {
                    key: crate::project::metadata_edit::type_sets::dimension_key(&object.id)?,
                    object: Some(object.clone()),
                })
            })
            .collect();
        choices.sort_by(|left, right| left.key.name.cmp(&right.key.name));
        Ok(choices)
    }

    /// Validate and preview using precisely the same planner as mutation, with no writes.
    ///
    /// # Errors
    /// Returns the same validation, source and policy failures as applying the edit.
    pub fn preview_property(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<PropertyEditPlan, PropertyEditError> {
        self.preview_property_detailed(id, expected, context, path, change)
            .map_err(Into::into)
    }

    /// Preview and publication always reconstruct the same complete dependent-file plan.
    ///
    /// # Errors
    /// Preserves the specific rejection when proven during primary document planning.
    pub fn preview_property_detailed(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<PropertyEditPlan, PropertyFailure> {
        self.plan_property(id, expected, context, path, change)
    }

    fn plan_property(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<PropertyEditPlan, PropertyFailure> {
        self.reveal_declared_object(id)?;
        let (location, input) = self.editing_source(id)?;
        if !self.can_edit(id, &location.path)? {
            return Err(EditError::ReadOnly.into());
        }
        if matches!(
            change,
            PropertyChange::AddChoiceLink { .. } | PropertyChange::RemoveChoiceLink { .. }
        ) {
            if self.project().configuration().project_type()
                != crate::project::ProjectType::Configuration
            {
                return Err(EditError::UnsupportedValue.into());
            }
            let document = self.editing_document(id, &location, &input)?;
            let plan = document.plan_choice_link(expected, path, change)?;
            if let PropertyChange::AddChoiceLink { source, .. } = change
                && !self
                    .property_link_fields(id, path)?
                    .into_iter()
                    .any(|choice| choice.standard_attribute.is_none() && choice.value == *source)
            {
                return Err(EditError::InvalidValue.into());
            }
            return Ok(Self::scalar_property_plan(id, location.path, plan));
        }
        self.plan_existing_property(id, expected, context, path, change, (location, input))
    }

    fn plan_existing_property(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
        source: (SourceLocation, String),
    ) -> Result<PropertyEditPlan, PropertyFailure> {
        let (location, input) = source;
        if let PropertyChange::DataType { key } = change {
            self.validate_property_type(key)?;
        }
        if super::editing_characteristic::path_is_characteristic_type(path)
            && let PropertyChange::Types { keys } = change
        {
            if crate::project::metadata_edit::snapshot(&input) != expected {
                return Err(EditError::Conflict.into());
            }
            let plan = self.plan_characteristic_types(id, &input, keys, context)?;
            return Ok(Self::scalar_property_plan(id, location.path, plan));
        }
        let calculation = super::editing_calculation_links::calculation_list(path);
        if (calculation.is_some() || super::editing_dimensions::path_is_dimensions(path))
            && let PropertyChange::References { values } = change
        {
            if crate::project::metadata_edit::snapshot(&input) != expected {
                return Err(EditError::Conflict.into());
            }
            let plan = if let Some(list) = calculation {
                self.plan_calculation_list(id, &input, list, values, context)?
            } else {
                self.plan_account_dimensions(id, &input, values, context)?
            };
            return Ok(Self::scalar_property_plan(id, location.path, plan));
        }
        self.validate_property_reference(id, path, change)?;
        self.validate_property_value(id, path, change)?;
        let document = self.editing_document(id, &location, &input)?;
        if let PropertyChange::Types { keys } = change {
            let fields = document.inspect()?;
            let field = fields
                .fields
                .iter()
                .find(|field| field.path == path)
                .ok_or(EditError::UnsupportedValue)?;
            let crate::project::metadata_edit::ScalarSchema::Types { domain, .. } = field.schema
            else {
                return Err(EditError::UnsupportedValue.into());
            };
            crate::project::metadata_edit::type_sets::validate(domain, keys)?;
            for key in keys {
                if let Some(parts) = crate::project::metadata_edit::type_sets::target(domain, key) {
                    let target = self.property_reference(&parts)?;
                    crate::project::metadata_edit::type_sets::validate_dimension_scope(
                        domain, id, &target.id,
                    )?;
                    if domain == crate::project::metadata_edit::TypeDomain::ExternalTableColumn {
                        let (_, input) = self.editing_source(&target.id)?;
                        if target.parent != id.parent().and_then(|table| table.parent())
                            || !crate::project::metadata_edit::type_sets::external_object_table(
                                &input, &key.name,
                            )?
                        {
                            return Err(EditError::InvalidValue.into());
                        }
                    }
                }
            }
        }
        let plan = document.update_detailed(expected, path, change)?;
        let plan = if document.predefined && path.len() == 1 && path[0].key.name == "Code" {
            let (kind, owner) = crate::project::metadata_edit::predefined::OwnerKind::from_id(id)
                .ok_or(EditError::UnsupportedValue)?;
            let (_, definition) = self.editing_source(&owner)?;
            let definition =
                roxmltree::Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
            let numeric = predefined_owner_fields(kind, &definition)?.numeric;
            crate::project::metadata_edit::predefined::code_type_plan(plan, id, &owner, numeric)?
        } else {
            plan
        };
        let profile = document.profile;
        self.validate_predefined_constraints(id, &plan)?;
        let kind = self.object(id)?.kind;
        let plan = if numbering::linked_field(kind, path) {
            self.plan_linked_property(
                PropertyFileEdit {
                    object_id: id.clone(),
                    path: location.path,
                    plan,
                },
                kind,
                context,
                &path[0].key.name,
                profile,
            )?
        } else {
            Self::scalar_property_plan(id, location.path, plan)
        };
        self.validate_linked_support(&plan)?;
        Ok(plan)
    }

    /// Read editing domains and the exact source fingerprint without changing XML.
    ///
    /// # Errors
    /// Returns unknown object, invalid source or unsupported descriptor shape.
    pub fn property_editing(
        &mut self,
        id: &ObjectId,
    ) -> Result<EditingSnapshot, PropertyEditError> {
        let mut state = self.property_fields(id)?;
        let kind = self.object(id)?.kind;
        if kind == MetadataKind::XDTOPackage {
            state
                .properties
                .fields
                .retain(|field| !super::editing_values::xdto_namespace(&field.path));
        }
        let calculation =
            |path: &[FieldStep]| super::editing_calculation_links::calculation_list(path);
        if state
            .properties
            .fields
            .iter()
            .any(|field| calculation(&field.path).is_some())
        {
            let scope = self.calculation_scope(id).ok();
            state.properties.fields.retain(|field| {
                calculation(&field.path)
                    .is_none_or(|list| scope.as_ref().is_some_and(|scope| scope.available(list)))
            });
            if let Some(scope) = scope {
                state.context_snapshot = Some(scope.token);
            }
        }
        if state
            .properties
            .fields
            .iter()
            .any(|field| super::editing_dimensions::path_is_dimensions(&field.path))
        {
            if let Ok(scope) = self.account_dimension_scope(id) {
                state.context_snapshot = Some(scope.token().to_owned());
            } else {
                state
                    .properties
                    .fields
                    .retain(|field| !super::editing_dimensions::path_is_dimensions(&field.path));
            }
        }
        if state
            .properties
            .fields
            .iter()
            .any(|field| super::editing_characteristic::path_is_characteristic_type(&field.path))
        {
            if let Ok((_, _, token)) = self.characteristic_chart_source(id) {
                state.context_snapshot = Some(token);
            } else {
                state.properties.fields.retain(|field| {
                    !super::editing_characteristic::path_is_characteristic_type(&field.path)
                });
            }
        }
        match self.property_context(id, kind) {
            Ok(Some((snapshot, count))) => {
                state.context_snapshot = Some(snapshot);
                state.linked_objects = count;
            }
            Ok(None) => (),
            Err(_) => {
                // Keep history in memory but do not advertise a replay without a current dependency token.
                if state.undo == Some(super::HistoryOperation::Linked) {
                    state.undo = None;
                }
                if state.redo == Some(super::HistoryOperation::Linked) {
                    state.redo = None;
                }
                let mut hidden = Vec::new();
                state.properties.fields.retain(|field| {
                    let keep = !numbering::linked_field(kind, &field.path);
                    if !keep {
                        hidden.push(field.path[0].key.clone());
                    }
                    keep
                });
                state
                    .properties
                    .read_only_properties
                    .extend(hidden.into_iter().map(|key| {
                        crate::project::metadata_edit::ReadOnlyProperty {
                            key,
                            reason: "linked_context_unavailable",
                        }
                    }));
            }
        }
        Ok(state)
    }

    /// Internal domain checks need only the owner's fields, without repeatedly scanning its dependencies.
    pub(super) fn property_fields(
        &mut self,
        id: &ObjectId,
    ) -> Result<EditingSnapshot, PropertyEditError> {
        self.reveal_declared_object(id)?;
        let (location, input) = self.editing_source(id)?;
        let mut properties = self.editing_document(id, &location, &input)?.inspect()?;
        let writable = self.can_edit(id, &location.path)?
            && std::fs::metadata(self.project().source().join(&location.path))
                .is_ok_and(|metadata| !metadata.permissions().readonly());
        if !writable
            || self.project().configuration().project_type()
                != crate::project::ProjectType::Configuration
        {
            properties.choice_link_list = None;
        }
        let history = self
            .edit_history
            .get(&super::editing_history::EditedSource::Descriptor(
                id.clone(),
            ));
        Ok(EditingSnapshot {
            properties,
            path: location.path,
            writable,
            context_snapshot: None,
            linked_objects: 0,
            undo: history
                .and_then(|history| history.undo.last())
                .map(HistoryStep::operation),
            redo: history
                .and_then(|history| history.redo.last())
                .map(HistoryStep::operation),
        })
    }

    /// Validate and publish an existing property and its declared dependencies, then invalidate changed descriptors.
    ///
    /// # Errors
    /// Rejects stale snapshots, locked objects, unadvertised fields and invalid values.
    pub fn update_property(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<RefreshReport, PropertyEditError> {
        self.update_property_detailed(id, expected, context, path, change)
            .map_err(Into::into)
    }

    /// Apply under the same write guard, preserving primary planner diagnostics.
    ///
    /// # Errors
    /// Publication, dependency and refresh failures retain their ordinary error category.
    pub fn update_property_detailed(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        path: &[FieldStep],
        change: &PropertyChange,
    ) -> Result<RefreshReport, PropertyFailure> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let plan = self.plan_property(id, expected, context, path, change)?;
        if plan.context_before.is_some() {
            let kind = self.object(id)?.kind;
            return self
                .save_linked_property(&guard, &plan, kind)
                .map_err(Into::into);
        }
        let (location, _) = self.editing_source(id)?;
        let history = plan.primary.plan.history();
        let changed = !plan.is_empty();
        let report = self.publish_property(&guard, id, &location, &plan.primary.plan);
        if changed && (report.is_ok() || matches!(report, Err(PropertyEditError::Committed(_)))) {
            self.record_property(id, HistoryStep::Scalar(history));
        }
        report.map_err(Into::into)
    }

    /// Replay the previous backend-generated replacement without accepting arbitrary XML.
    ///
    /// # Errors
    /// Rejects stale source, changed support policy and unavailable session history.
    pub fn undo_property(
        &mut self,
        id: &ObjectId,
        expected: &str,
        context: Option<&str>,
        undo: bool,
    ) -> Result<PropertyReplay, PropertyEditError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        self.reveal_declared_object(id)?;
        let (location, input) = self.editing_source(id)?;
        if crate::project::metadata_edit::snapshot(&input) != expected {
            return Err(EditError::Conflict.into());
        }
        let history = self
            .edit_history
            .get(&super::editing_history::EditedSource::Descriptor(
                id.clone(),
            ))
            .ok_or(EditError::HistoryUnavailable)?;
        let step = if undo {
            history.undo.last()
        } else {
            history.redo.last()
        }
        .ok_or(EditError::HistoryUnavailable)?
        .clone();
        let scalar = match &step {
            HistoryStep::Scalar(scalar) => scalar,
            HistoryStep::Spreadsheet(_) => return Err(EditError::HistoryUnavailable.into()),
            HistoryStep::Rename(_) => return self.replay_rename(&guard, id, step, undo),
            HistoryStep::Linked(_) => {
                return self.replay_linked_property(&guard, id, context, step, undo);
            }
        };
        let plan = scalar.replay(&input, undo)?;
        let report = self.publish_property(&guard, id, &location, &plan);
        if report.is_ok() || matches!(report, Err(PropertyEditError::Committed(_))) {
            self.advance_history(id, step, undo);
        }
        report.map(|refresh| PropertyReplay {
            object_id: id.clone(),
            refresh,
        })
    }

    /// Resolve the existing descriptor again at every write boundary.
    pub(super) fn editing_source(
        &self,
        id: &ObjectId,
    ) -> Result<(SourceLocation, String), PropertyEditError> {
        let location = self
            .source
            .object_descriptor(id)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        let input = self
            .source
            .read_xml(&location.path)
            .map_err(WorkspaceError::Source)?
            .ok_or(EditError::UnsupportedValue)?;
        Ok((location, input))
    }

    /// Determine the owning descriptor identity through the existing inline mapping.
    pub(super) fn editing_document<'a>(
        &mut self,
        id: &'a ObjectId,
        location: &SourceLocation,
        input: &'a str,
    ) -> Result<EditingDocument<'a>, EditError> {
        let mut owner = id.clone();
        for _ in &location.inline {
            owner = owner.parent().ok_or(EditError::UnsupportedValue)?;
        }
        let predefined = location
            .inline
            .first()
            .is_some_and(|item| item.kind == MetadataKind::PredefinedItem);
        let profile = EditingProfile::for_platform(
            self.project()
                .configuration()
                .build_settings()
                .platform_version(),
        );
        Ok(EditingDocument {
            input,
            id,
            parent: if predefined {
                Some(owner)
            } else {
                owner.parent()
            },
            predefined,
            own_style_scalars: self.style_item_scalar_writes_supported(id),
            profile,
        })
    }

    fn style_item_scalar_writes_supported(&mut self, id: &ObjectId) -> bool {
        id.as_str().starts_with("style-item:")
            && self.project().configuration().project_type()
                == crate::project::ProjectType::Extension
            && self
                .extension_owns_style_color_220(
                    id,
                    &mut crate::project::metadata_objects::inventory::Inputs::default(),
                )
                .unwrap_or(false)
    }

    /// Object-level support permits a narrow edit even when a sibling in the same XML is locked.
    pub(super) fn can_edit(
        &mut self,
        id: &ObjectId,
        path: &std::path::Path,
    ) -> Result<bool, WorkspaceError> {
        self.can_edit_paths(id, &[path.to_path_buf()])
    }

    /// Check a descriptor and its payload against one supplier policy. Every file
    /// must independently belong to the requested object, even in a mixed batch.
    pub(super) fn can_edit_paths(
        &mut self,
        id: &ObjectId,
        paths: &[PathBuf],
    ) -> Result<bool, WorkspaceError> {
        if paths.is_empty()
            || paths
                .iter()
                .any(|path| self.source_protections.blocks(path, None))
        {
            return Ok(false);
        }
        if id.as_str().starts_with("queue:")
            && !self
                .queue_writes_supported(
                    &id.parent().unwrap_or_else(|| id.clone()),
                    &mut crate::project::metadata_objects::inventory::Inputs::default(),
                )
                .unwrap_or(false)
        {
            return Ok(false);
        }
        let policy = self.support_files(paths)?;
        if paths.len() > 1
            && (policy.files.len() != paths.len()
                || policy.files.iter().any(|file| !file.objects.contains(id)))
        {
            return Ok(false);
        }
        let editable = |id: &ObjectId| {
            policy.objects.iter().any(|object| {
                &object.object_id == id
                    && matches!(
                        object.state,
                        State::Unrestricted | State::EditableWithSupport
                    )
            })
        };
        if id
            .as_str()
            .rsplit('/')
            .next()
            .is_some_and(|part| part.starts_with("predefined-item:"))
        {
            if self.project().configuration().project_type()
                != crate::project::ProjectType::Configuration
            {
                return Ok(false);
            }
            let Some((_, owner)) =
                crate::project::metadata_edit::predefined::OwnerKind::from_id(id)
            else {
                return Ok(false);
            };
            let Some(location) = self
                .source
                .object_descriptor(&owner)
                .map_err(WorkspaceError::Source)?
            else {
                return Ok(false);
            };
            if self.source_protections.blocks(&location.path, None) || !editable(&owner) {
                return Ok(false);
            }
        }
        Ok(policy.diagnostics.is_empty() && editable(id))
    }

    /// Generated reference types must name a declared object in this project.
    fn validate_property_type(
        &mut self,
        key: &crate::project::metadata_model::PropertyKey,
    ) -> Result<(), PropertyEditError> {
        use crate::project::metadata_edit::types;
        if key.namespace.as_deref() != Some(types::CFG) {
            return Ok(());
        }
        let (prefix, name) = key.name.split_once('.').ok_or(EditError::InvalidValue)?;
        let tag = types::REFERENCE_TYPES
            .iter()
            .find_map(|(family, tag)| (*family == prefix).then_some(*tag))
            .ok_or(EditError::InvalidValue)?;
        let kind = MetadataKind::from_xml_tag(tag).map_err(|_| EditError::InvalidValue)?;
        self.property_reference(&[(kind, name)])?;
        Ok(())
    }

    /// Publication precedes cache invalidation, and no-op edits leave the generation untouched.
    fn publish_property(
        &mut self,
        guard: &Guard,
        id: &ObjectId,
        location: &SourceLocation,
        plan: &EditPlan,
    ) -> Result<RefreshReport, PropertyEditError> {
        if !self.can_edit(id, &location.path)?
            || (id.as_str().starts_with("style-item:")
                && plan.changes_style_scalar()
                && !self.style_item_scalar_writes_supported(id))
        {
            return Err(EditError::ReadOnly.into());
        }
        self.validate_predefined_constraints(id, plan)?;
        if self.generation == u64::MAX {
            return Err(WorkspaceError::GenerationExhausted.into());
        }
        let mut ancestry = Vec::new();
        let mut cursor = Some(id.clone());
        while let Some(ref current) = cursor {
            let object = self.object(current)?;
            ancestry.push((object.kind, object.name.clone()));
            cursor = object.parent.clone();
        }
        ancestry.reverse();
        let source = self.project().source();
        if plan.is_empty() {
            // Preserve the exact no-op validation boundary without creating a journal.
            plan.publish(source, &location.path)?;
            return Ok(RefreshReport {
                generation: self.generation,
                affected: Vec::new(),
            });
        }
        let change = FileChange {
            path: location.path.clone(),
            before: Some(plan.original().as_bytes().to_vec()),
            after: Some(plan.output().as_bytes().to_vec()),
        };
        guard.publish_files(source, &[change], &[])?;
        let report = self
            .changed_paths(std::slice::from_ref(&location.path))
            .map_err(|error| PropertyEditError::Committed(Box::new(error)))?;
        let parts: Vec<_> = ancestry
            .iter()
            .map(|(kind, name)| (*kind, name.as_str()))
            .collect();
        self.property_reference(&parts)
            .map_err(|error| PropertyEditError::Committed(Box::new(error)))?;
        Ok(report)
    }

    /// Read the current payload rather than a watcher cache before both ordinary writes and undo.
    fn validate_predefined_constraints(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        use crate::project::metadata_edit::ext_dimensions::PredefinedDimensions;
        use crate::project::metadata_edit::lengths::PredefinedLengths;
        if plan.is_empty() {
            return Ok(());
        }
        if id
            .as_str()
            .rsplit('/')
            .next()
            .is_some_and(|part| part.starts_with("predefined-item:"))
        {
            return self.validate_predefined_item_fields(id, plan);
        }
        let lengths = PredefinedLengths::changed(plan.original(), plan.output())?;
        let dimensions = PredefinedDimensions::changed(plan.original(), plan.output())?;
        if lengths.is_none() && dimensions.is_none() {
            return Ok(());
        }
        if let Some(path) = self
            .source
            .predefined_path(id)
            .map_err(WorkspaceError::Source)?
            && let Some(input) = self
                .source
                .read_xml(&path)
                .map_err(WorkspaceError::Source)?
        {
            if let Some(lengths) = lengths {
                lengths.validate(&input)?;
            }
            if let Some(dimensions) = dimensions {
                dimensions.validate(&input)?;
            }
        }
        Ok(())
    }
    /// Recheck current owner constraints on preview, save and exact-byte undo/redo.
    fn validate_predefined_item_fields(
        &self,
        id: &ObjectId,
        plan: &EditPlan,
    ) -> Result<(), PropertyEditError> {
        use crate::project::metadata_edit::predefined::{NS, OwnerKind, SCALARS};
        use crate::project::metadata_parser::{self, PropertiesMode};
        let (kind, owner) = OwnerKind::from_id(id).ok_or(EditError::UnsupportedValue)?;
        let (_, definition) = self.editing_source(&owner)?;
        let descriptor =
            roxmltree::Document::parse(&definition).map_err(|_| EditError::InvalidXml)?;
        let constraints = predefined_owner_fields(kind, &descriptor)?;
        if kind == OwnerKind::Accounts {
            self.validate_account_dimension_replay(id, plan)?;
        } else if kind == OwnerKind::Characteristics {
            self.validate_characteristic_replay(id, plan)?;
        } else if kind == OwnerKind::CalculationTypes {
            self.validate_calculation_replay(id, plan)?;
        }
        let read = |input| {
            let parsed = metadata_parser::parse_predefined(input, &owner, PropertiesMode::Summary)
                .map_err(|_| EditError::InvalidXml)?;
            let target = parsed
                .objects
                .iter()
                .find(|item| item.metadata.id() == id)
                .ok_or(EditError::Conflict)?;
            let document = roxmltree::Document::parse(input).map_err(|_| EditError::InvalidXml)?;
            let item = document
                .descendants()
                .find(|node| node.is_element() && node.range() == target.range)
                .ok_or(EditError::Conflict)?;
            let field = |key| {
                item.children()
                    .find(|node| node.has_tag_name((NS, key)))
                    .and_then(|node| node.text())
                    .unwrap_or_default()
                    .to_owned()
            };
            Ok::<_, EditError>(SCALARS.iter().map(|key| field(*key)).collect::<Vec<_>>())
        };
        let before = read(plan.original())?;
        let after = read(plan.output())?;
        for ((key, before), after) in SCALARS.iter().zip(before).zip(after) {
            if before != after {
                constraints.validate(key, &after)?;
            }
        }
        Ok(())
    }
}

fn predefined_owner_fields(
    kind: crate::project::metadata_edit::predefined::OwnerKind,
    descriptor: &roxmltree::Document<'_>,
) -> Result<crate::project::metadata_edit::predefined::OwnerFields, EditError> {
    use crate::project::metadata_edit::predefined::OwnerFields;
    const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
    let properties = descriptor
        .root_element()
        .children()
        .find(|node| node.has_tag_name((MD, kind.metadata_kind().designer_tag())))
        .and_then(|owner| {
            owner
                .children()
                .find(|node| node.has_tag_name((MD, "Properties")))
        })
        .ok_or(EditError::InvalidXml)?;
    OwnerFields::read(kind, properties)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{
        metadata_edit::{
            predefined_calculation_links::List, predefined_characteristic, predefined_dimensions,
        },
        metadata_model::PropertyKey,
    };

    #[test]
    fn property_discovery_uses_the_exact_dependency_paths() {
        let direct = |key| FieldStep { key, occurrence: 0 };
        let md = |name: &str| {
            direct(PropertyKey {
                namespace: Some("http://v8.1c.ru/8.3/MDClasses".to_owned()),
                name: name.to_owned(),
            })
        };
        assert!(property_requires_context(
            MetadataKind::Document,
            &[md("Numerator")]
        ));
        assert!(property_requires_context(
            MetadataKind::DocumentNumerator,
            &[md("NumberLength")]
        ));
        assert!(!property_requires_context(
            MetadataKind::Document,
            &[md("NumberLength")]
        ));
        assert!(!property_requires_context(
            MetadataKind::Document,
            &[md("Type")]
        ));
        for key in List::ALL.into_iter().map(List::key).chain([
            predefined_characteristic::key(),
            predefined_dimensions::key(),
        ]) {
            let mut path = [direct(key)];
            assert!(property_requires_context(
                MetadataKind::PredefinedItem,
                &path
            ));
            path[0].occurrence = 1;
            assert!(!property_requires_context(
                MetadataKind::PredefinedItem,
                &path
            ));
        }
    }
}
