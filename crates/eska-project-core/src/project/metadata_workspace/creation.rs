//! Child creation resolves fresh declarations, permissions and references through the shared session.

mod defined_type;
use std::path::{Path, PathBuf};

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_create::{
        self, CreateRequest, CreateType, CreationCapabilities, CreationError, CreationIdentity,
        CreationKind, CreationLanguage, CreationPlan, CreationReference, CreationResult,
        CreationSchema, PreparedCreate,
    },
    metadata_edit::{EditError, snapshot, types},
    metadata_model::{MetadataKind, MetadataValue, ObjectId, PropertyKey},
    metadata_parser::{self, LoadError, PropertiesMode},
    metadata_rename::transaction::Guard,
    source_lock::SourceLease,
};

impl ProjectSession {
    /// Return discovery facts from the same fresh session as the owner snapshot.
    ///
    /// # Errors
    /// Rejects the same owners and descriptors as ordinary creation discovery.
    pub fn creation_schema_with_context(
        &self,
        owner: &ObjectId,
        kind: Option<CreationKind>,
    ) -> Result<(CreationSchema, super::XmlContext), CreationError> {
        let mut current = self.creation_current()?;
        let schema = current.creation_schema_current(owner, true, kind)?;
        let context = current.creation_xml_context(owner, &schema.snapshot);
        Ok((schema, context))
    }

    /// Inspect creation choices without allocating IDs, writing caches or trusting stale watcher state.
    ///
    /// # Errors
    /// Rejects unavailable owners, unsupported project contexts and invalid source descriptors.
    pub fn creation_schema(&mut self, owner: &ObjectId) -> Result<CreationSchema, CreationError> {
        self.creation_current()?
            .creation_schema_current(owner, true, None)
    }

    /// Discover only the requested creation kind, including opt-in dimension support.
    ///
    /// # Errors
    /// Rejects unavailable or unsupported owners and invalid descriptors.
    pub fn creation_schema_for_kind(
        &mut self,
        owner: &ObjectId,
        kind: CreationKind,
    ) -> Result<CreationSchema, CreationError> {
        self.creation_current()?
            .creation_schema_current(owner, true, Some(kind))
    }

    /// Obtain defaults and the owner snapshot for an explicitly typed request.
    /// Unlike the interactive schema, this does not enumerate named types:
    /// preview validates the requested reference and every target descriptor.
    ///
    /// # Errors
    /// Rejects unavailable owners, unsupported project contexts and invalid source descriptors.
    pub fn creation_request_schema(
        &mut self,
        owner: &ObjectId,
    ) -> Result<CreationSchema, CreationError> {
        self.creation_current()?
            .creation_schema_current(owner, false, None)
    }

    /// Discover explicit kind defaults without enumerating named types.
    ///
    /// # Errors
    /// Rejects unavailable or unsupported owners and invalid descriptors.
    pub fn creation_request_schema_for_kind(
        &mut self,
        owner: &ObjectId,
        kind: CreationKind,
    ) -> Result<CreationSchema, CreationError> {
        self.creation_current()?
            .creation_schema_current(owner, false, Some(kind))
    }

    /// Allocate native identities and compute a complete source plan from semantic input.
    ///
    /// # Errors
    /// Rejects stale snapshots, duplicate or reserved names, invalid types and restricted owners.
    pub fn preview_create(
        &mut self,
        request: &CreateRequest,
    ) -> Result<CreationPlan, CreationError> {
        self.plan_creation(request, CreationIdentity::generate(request.kind)?)
    }

    /// Reconstruct a saved preview without replacing its native identities or accepting patch bytes.
    ///
    /// # Errors
    /// Rejects changed source or any prepared input inconsistent with its reviewed output hash.
    pub fn preview_prepared_create(
        &mut self,
        prepared: &PreparedCreate,
    ) -> Result<CreationPlan, CreationError> {
        let plan = self.plan_creation(&prepared.request, prepared.identity.clone())?;
        if &plan.prepared != prepared {
            return Err(EditError::Conflict.into());
        }
        Ok(plan)
    }

    /// Publish the exact reviewed plan under the shared metadata write guard.
    ///
    /// # Errors
    /// Returns validation or publication failures without replacing unrelated bytes. `Committed`
    /// means creation succeeded but presentation refresh failed: inspect before any further action.
    pub fn apply_create(
        &mut self,
        prepared: &PreparedCreate,
    ) -> Result<CreationResult, CreationError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let plan = self.preview_prepared_create(prepared)?;
        let paths: Vec<_> = std::iter::once(&plan.path)
            .chain(plan.reference_sources.iter().map(|(path, _)| path))
            .map(|path| self.project().source().join(path))
            .collect();
        let _lease =
            SourceLease::acquire(self.project().root(), &paths).map_err(creation_lock_error)?;
        for (path, expected) in &plan.reference_sources {
            let current = self.source.read_xml(path).map_err(WorkspaceError::Source)?;
            if current.as_deref().map(snapshot).as_ref() != Some(expected) {
                return Err(EditError::Conflict.into());
            }
        }
        self.generation
            .checked_add(1)
            .ok_or(WorkspaceError::GenerationExhausted)?;
        plan.edit.publish(self.project().source(), &plan.path)?;
        // Replaying an older scalar snapshot after a structural insertion would erase the new child.
        // Creation itself has no scalar undo: deleting an object needs separate dependency checks.
        self.forget_descriptor_history(&plan.path);
        let refresh = self
            .changed_paths(std::slice::from_ref(&plan.path))
            .map_err(|error| CreationError::Committed(Box::new(error)))?;
        self.reveal_declared_object(&plan.object_id)
            .map_err(|error| CreationError::Committed(Box::new(error)))?;
        Ok(CreationResult {
            object_id: plan.object_id,
            uuid: plan.prepared.identity.uuid,
            snapshot: plan.prepared.expected_output_snapshot,
            refresh,
        })
    }

    /// One fresh root and the explicitly requested descriptors avoid both stale sessions and full scans.
    fn creation_current(&self) -> Result<Self, CreationError> {
        let source = self.source.reopen().map_err(WorkspaceError::Source)?;
        let mut current = Self::open(source)?;
        current.source_protections = self.source_protections.clone();
        Ok(current)
    }

    fn creation_schema_current(
        &mut self,
        owner: &ObjectId,
        include_defined_types: bool,
        requested_kind: Option<CreationKind>,
    ) -> Result<CreationSchema, CreationError> {
        let object = self.reveal_declared_object(owner)?;
        let kinds: Vec<_> = metadata_create::kinds_for_owner(object.kind)
            .iter()
            .copied()
            .filter(|kind| {
                requested_kind.map_or(
                    *kind != CreationKind::Dimension
                        && !(object.kind == MetadataKind::InformationRegister
                            && *kind == CreationKind::Attribute),
                    |requested| *kind == requested,
                )
            })
            .collect();
        if kinds.is_empty()
            || self.project().configuration().project_type() == ProjectType::Extension
        {
            return Err(CreationError::UnsupportedOwner(object.kind));
        }
        if object.kind == MetadataKind::TabularSection {
            let parent = object.parent.as_ref().ok_or(EditError::UnsupportedValue)?;
            let parent = self.reveal_declared_object(parent)?;
            if !metadata_create::kinds_for_owner(parent.kind)
                .contains(&metadata_create::CreationKind::TablePart)
            {
                return Err(CreationError::UnsupportedOwner(object.kind));
            }
        }
        let (location, input) = self.editing_source(owner)?;
        let source_path = self.project().source().join(&location.path);
        let lease_available = match SourceLease::check(self.project().root(), &source_path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(error) => return Err(EditError::Io(error).into()),
        };
        let register_field = object.kind == MetadataKind::InformationRegister;
        let defined_profile = (register_field
            || include_defined_types
            || requested_kind == Some(CreationKind::Attribute))
        .then(|| {
            self.defined_type_profile(
                owner,
                &input,
                requested_kind.unwrap_or(if register_field {
                    CreationKind::Resource
                } else {
                    CreationKind::Attribute
                }),
            )
        })
        .flatten();
        let mut writable = (!register_field || defined_profile.is_some())
            && lease_available
            && self.can_edit(owner, &location.path)?
            && !std::fs::metadata(self.project().source().join(&location.path))
                .map_err(EditError::Io)?
                .permissions()
                .readonly();
        let mut references =
            self.creation_direct_references(register_field, writable, defined_profile);
        if writable
            && include_defined_types
            && let Some(profile) = defined_profile
        {
            references.extend(self.defined_choices(profile));
        }
        let mut capabilities = metadata_create::capabilities();
        if requested_kind == Some(CreationKind::Dimension)
            || (register_field && requested_kind == Some(CreationKind::Attribute))
        {
            capabilities.kinds.clone_from(&kinds);
        }
        if register_field
            && !self.configure_register_creation_types(&mut capabilities, defined_profile)
        {
            writable &= !include_defined_types || !references.is_empty();
        }
        if !register_field
            && kinds.contains(&CreationKind::Attribute)
            && defined_profile == Some(defined_type::DefinedTypeProfile::Attribute220)
            && self.root_version_is("2.20")
        {
            defined_type::DefinedTypeProfile::Attribute220
                .configure_special_primitives(&mut capabilities);
        }
        let languages = self.creation_languages()?;
        Ok(CreationSchema {
            owner: owner.clone(),
            snapshot: snapshot(&input),
            writable,
            capabilities,
            kinds,
            references,
            languages,
        })
    }

    /// Returns whether the exact register profile has direct type choices.
    fn configure_register_creation_types(
        &self,
        capabilities: &mut CreationCapabilities,
        profile: Option<defined_type::DefinedTypeProfile>,
    ) -> bool {
        if let Some(profile) = profile.filter(|profile| profile.supports_direct_primitives()) {
            profile.configure_direct_primitives(capabilities);
        } else if profile
            .is_some_and(defined_type::DefinedTypeProfile::supports_direct_recorder_primitives)
            && self.root_version_is("2.20")
        {
            capabilities.primitive_types.retain(|choice| {
                matches!(
                    choice.default,
                    CreateType::Boolean {} | CreateType::Number { .. } | CreateType::Date { .. }
                )
            });
            capabilities.limits.number_digits_min = 1;
        } else if profile
            .is_some_and(defined_type::DefinedTypeProfile::supports_direct_periodic_primitives)
            && self.root_version_is("2.20")
        {
            capabilities.primitive_types.retain(|choice| {
                matches!(
                    choice.default,
                    CreateType::Boolean {}
                        | CreateType::Number { .. }
                        | CreateType::String { fixed: false, .. }
                )
            });
            capabilities.limits.number_digits_min = 1;
            capabilities.string_fixed_supported = false;
        } else {
            capabilities.primitive_types.clear();
            return false;
        }
        true
    }

    fn creation_direct_references(
        &self,
        register_field: bool,
        writable: bool,
        profile: Option<defined_type::DefinedTypeProfile>,
    ) -> Vec<CreationReference> {
        if !register_field {
            return self.creation_references();
        }
        let kinds = profile.map_or(
            &[][..],
            defined_type::DefinedTypeProfile::direct_reference_kinds,
        );
        if !writable || kinds.is_empty() {
            return Vec::new();
        }
        // Use the root index; validate only the selected target on the exact plan bytes.
        self.creation_references()
            .into_iter()
            .filter(|reference| kinds.contains(&reference.kind))
            .collect()
    }

    fn creation_references(&self) -> Vec<CreationReference> {
        self.objects
            .values()
            .filter(|object| object.parent.is_none())
            .filter_map(|object| {
                let (family, _) = types::REFERENCE_TYPES
                    .iter()
                    .find(|(_, tag)| *tag == object.kind.designer_tag())?;
                Some(CreationReference {
                    object: object.id.clone(),
                    kind: object.kind,
                    name: object.name.clone(),
                    key: PropertyKey {
                        namespace: Some(types::CFG.to_owned()),
                        name: format!("{family}.{}", object.name),
                    },
                })
            })
            .collect()
    }

    fn creation_languages(&self) -> Result<Vec<CreationLanguage>, CreationError> {
        self.objects
            .values()
            .filter(|object| object.kind == MetadataKind::Language && object.parent.is_none())
            .map(|object| {
                let parsed = metadata_parser::load(&self.source, &object.id, PropertiesMode::All)
                    .map_err(WorkspaceError::Load)?;
                let code = parsed
                    .objects
                    .iter()
                    .find(|item| item.metadata.id() == &object.id)
                    .and_then(|item| item.properties.as_ref())
                    .and_then(|properties| {
                        properties.iter().find(|property| {
                            property.property.key.namespace.as_deref() == Some(metadata_create::MD)
                                && property.property.key.name == "LanguageCode"
                        })
                    })
                    .and_then(|property| match &property.property.value {
                        MetadataValue::Text(value) => Some(value),
                        _ => None,
                    })
                    .filter(|value| !value.is_empty())
                    .ok_or(EditError::UnsupportedValue)?;
                Ok(CreationLanguage {
                    object: object.id.clone(),
                    code: code.to_owned(),
                    name: object.name.clone(),
                })
            })
            .collect()
    }

    fn plan_creation(
        &self,
        request: &CreateRequest,
        identity: CreationIdentity,
    ) -> Result<CreationPlan, CreationError> {
        let mut current = self.creation_current()?;
        let mut schema =
            current.creation_schema_current(&request.owner, false, Some(request.kind))?;
        if !schema.writable {
            return Err(EditError::ReadOnly.into());
        }
        if schema.snapshot != request.snapshot {
            return Err(EditError::Conflict.into());
        }
        let (location, input) = current.editing_source(&request.owner)?;
        let definition = current.selected_definition(request, &input)?;
        if let Some(choice) = &definition {
            schema.references.push(choice.reference.clone());
        }
        if !schema.languages.is_empty()
            && request.synonyms.iter().any(|synonym| {
                !schema
                    .languages
                    .iter()
                    .any(|language| language.code == synonym.language)
            })
        {
            return Err(CreationError::Invalid {
                field: "synonyms",
                reason: "unknown_language",
            });
        }
        let context = current.editing_document(&request.owner, &location, &input)?;
        let own_configuration =
            current.project().configuration().project_type() == ProjectType::Configuration;
        let mut prepared = PreparedCreate {
            request: request.clone(),
            identity,
            expected_output_snapshot: String::new(),
            defined_type_snapshot: definition.as_ref().map(|choice| choice.snapshot.clone()),
            defined_type_target_snapshot: definition
                .as_ref()
                .and_then(defined_type::DefinedChoice::single_target_snapshot),
            reference_snapshots: definition
                .as_ref()
                .map_or_default(defined_type::DefinedChoice::composite_target_snapshots),
        };
        let (object_id, edit) = metadata_create::plan(
            &input,
            context.parent,
            &prepared,
            &schema.references,
            own_configuration,
        )?;
        prepared.expected_output_snapshot = snapshot(edit.output());
        let reference_sources = if let Some(choice) = definition {
            let mut sources = vec![(choice.path, choice.snapshot)];
            sources.extend(choice.targets.into_values());
            sources
        } else {
            current.direct_creation_sources(&input, &schema.references, &mut prepared)?
        };
        Ok(CreationPlan {
            prepared,
            object_id,
            path: location.path,
            edit,
            reference_sources,
        })
    }

    fn is_register_field_creation(&self, request: &CreateRequest) -> bool {
        matches!(
            request.kind,
            CreationKind::Resource | CreationKind::Dimension
        ) || (request.kind == CreationKind::Attribute
            && self
                .objects
                .get(&request.owner)
                .is_some_and(|owner| owner.kind == MetadataKind::InformationRegister))
    }

    fn direct_creation_sources(
        &self,
        owner_input: &str,
        references: &[CreationReference],
        prepared: &mut PreparedCreate,
    ) -> Result<Vec<(PathBuf, String)>, CreationError> {
        let request = &prepared.request;
        let register_field = self.is_register_field_creation(request);
        let mut sources = Vec::new();
        // Only references accepted by the typed plan builder may reach the write guard.
        for value in &request.types {
            let CreateType::Reference { object } = value else {
                continue;
            };
            let (location, input) = metadata_parser::descriptor_source(&self.source, object)
                .map_err(WorkspaceError::Load)?;
            let document = reference_descriptor(&input, &location.path, object)?;
            if register_field {
                let profile = self.defined_type_profile(&request.owner, owner_input, request.kind);
                if !references
                    .iter()
                    .find(|reference| &reference.object == object)
                    .is_some_and(|reference| {
                        defined_type::direct_field_target_valid(
                            document.root_element(),
                            reference,
                            profile,
                        )
                    })
                {
                    return Err(CreationError::Invalid {
                        field: "types",
                        reason: "unknown_reference",
                    });
                }
            }
            let hash = snapshot(&input);
            prepared
                .reference_snapshots
                .insert(object.clone(), hash.clone());
            sources.push((location.path, hash));
        }
        Ok(sources)
    }

    fn forget_descriptor_history(&mut self, path: &std::path::Path) {
        let ids: Vec<_> = self
            .edit_history
            .keys()
            .filter(|id| {
                self.source
                    .object_descriptor(id.object())
                    .ok()
                    .flatten()
                    .is_some_and(|location| location.path == path)
            })
            .cloned()
            .collect();
        for id in ids {
            self.edit_history.remove(&id);
        }
    }
}

/// Creation references always address standalone, top-level objects. Check the same bytes
/// that supply the profile-specific XML and the snapshot retained for publication.
fn reference_descriptor<'a>(
    input: &'a str,
    path: &Path,
    expected: &ObjectId,
) -> Result<roxmltree::Document<'a>, WorkspaceError> {
    let invalid = |source| {
        WorkspaceError::Load(LoadError::Parse {
            path: path.to_owned(),
            source,
        })
    };
    let document = metadata_parser::parse_xml(input, metadata_parser::MAX_DESCRIPTOR_NODES)
        .map_err(invalid)?;
    let identity = metadata_parser::descriptor_identity(&document).map_err(invalid)?;
    if &identity != expected {
        return Err(WorkspaceError::Load(LoadError::ObjectNotFound(
            expected.clone(),
        )));
    }
    Ok(document)
}

fn creation_lock_error(error: std::io::Error) -> CreationError {
    if error.kind() == std::io::ErrorKind::WouldBlock {
        EditError::Busy.into()
    } else {
        EditError::Io(error).into()
    }
}
