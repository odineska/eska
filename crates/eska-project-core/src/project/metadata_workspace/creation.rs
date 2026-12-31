//! Child creation resolves fresh declarations, permissions and references through the shared session.

mod defined_type;
#[cfg(test)]
mod tests;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use super::{ProjectSession, WorkspaceError};
use crate::project::{
    ProjectType,
    metadata_create::{
        self, CreateRequest, CreateType, CreationCapabilities, CreationError, CreationIdentity,
        CreationKind, CreationLanguage, CreationPlan, CreationReference, CreationResult,
        CreationSchema, PreparedCreate, RegisterCreationSchema, RegisterFieldSchema,
    },
    metadata_edit::{EditError, snapshot, snapshot_digest, types},
    metadata_model::{MetadataKind, MetadataValue, ObjectId, PropertyKey},
    metadata_parser::{self, LoadError, PropertiesMode},
    metadata_rename::transaction::Guard,
    source_lock::SourceLease,
};

type TargetSnapshot = (PathBuf, String);

#[derive(Default)]
struct ProfileSources {
    files: BTreeMap<ObjectId, TargetSnapshot>,
    // Only accumulation attributes require distinct identities across descriptors.
    attribute_ids: BTreeSet<String>,
}

struct CreationDiscovery {
    schema: CreationSchema,
    profile_sources: ProfileSources,
    ordinary_attribute_220: bool,
    qualified_root: Option<TargetSnapshot>,
}

struct IndexingSources {
    target: (ObjectId, TargetSnapshot),
    root: Option<(ObjectId, TargetSnapshot)>,
}

impl IndexingSources {
    fn bind(self, prepared: &mut PreparedCreate) -> Vec<TargetSnapshot> {
        self.root
            .into_iter()
            .chain([self.target])
            .map(|(id, (path, hash))| {
                prepared.reference_snapshots.insert(id, hash.clone());
                (path, hash)
            })
            .collect()
    }
}

// The selected definition/profile has already validated the combination.
// Other requests retain the existing low-level safety bound.
fn type_member_limit(capabilities: &CreationCapabilities, requested: usize) -> usize {
    if requested <= 64 {
        return 64;
    }
    capabilities
        .same_family_reference_combinations
        .iter()
        .map(|group| group.max_members)
        .max()
        .unwrap_or(64)
        .max(64)
}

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
        self.creation_schema_with_profile(owner, kind)
            .map(|(schema, context, _)| (schema, context))
    }

    /// Also report whether this explicit attribute selection supports qualified
    /// primitives, using the same owner and configuration reads as discovery.
    ///
    /// # Errors
    /// Rejects the same owners and descriptors as ordinary creation discovery.
    pub fn creation_schema_with_profile(
        &self,
        owner: &ObjectId,
        kind: Option<CreationKind>,
    ) -> Result<(CreationSchema, super::XmlContext, bool), CreationError> {
        let mut current = self.creation_current()?;
        let discovery = current.creation_discovery(owner, true, kind, None)?;
        let context = current.creation_xml_context(owner, &discovery.schema.snapshot);
        Ok((
            discovery.schema,
            context,
            discovery.qualified_root.is_some(),
        ))
    }

    /// Inspect every register field kind in one fresh session without allocating identities.
    ///
    /// # Errors
    /// Rejects undeclared owners, non-registers, extensions and inconsistent source snapshots.
    pub fn register_creation_schema(
        &self,
        owner: &ObjectId,
    ) -> Result<(RegisterCreationSchema, super::XmlContext), CreationError> {
        let mut current = self.creation_current()?;
        let root = current.source.root().id().clone();
        let object = current.reveal_declared_object(owner)?;
        if !matches!(
            object.kind,
            MetadataKind::InformationRegister | MetadataKind::AccumulationRegister
        ) || object.parent.is_some()
            || current.project().configuration().project_type() != ProjectType::Configuration
        {
            return Err(CreationError::UnsupportedOwner(object.kind));
        }
        if object.kind == MetadataKind::AccumulationRegister {
            let (schema, _) = current.accumulation_schema(
                &object,
                metadata_create::kinds_for_owner(object.kind),
                true,
                None,
            )?;
            let context = current.creation_xml_context(owner, &schema.snapshot);
            return Ok((schema, context));
        }
        let configuration = current.load(&root, PropertiesMode::All)?;
        let (location, input) = current.editing_source(owner)?;
        let snapshot = snapshot(&input);
        if current
            .fingerprints
            .get(&location.path)
            .is_none_or(|digest| snapshot_digest(digest) != snapshot)
        {
            return Err(WorkspaceError::SourceChanged(location.path).into());
        }
        let descriptor = reference_descriptor(&input, &location.path, owner)?;
        let target = descriptor.root_element();
        let profiles = defined_type::register_profiles(
            &configuration,
            target,
            metadata_create::kinds_for_owner(object.kind),
        );
        let writable = current.creation_access(
            owner,
            &location.path,
            profiles.iter().any(|(_, profile)| profile.is_some()),
        )?;
        let fields = current.register_fields(&profiles, writable, true);
        let schema = RegisterCreationSchema {
            owner: owner.clone(),
            snapshot,
            languages: current.creation_languages()?,
            fields,
        };
        current.verify_source(&root)?;
        current.verify_source(owner)?;
        let context = current
            .creation_context_for_version(super::XmlVersion::observed(target.attribute("version")));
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
        self.publish_create(prepared, |_| Ok(()))
    }

    /// Check the same plan that will be published, under the write guard and before leasing sources.
    /// The caller can reject the reviewed presentation but cannot supply replacement bytes.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::apply_create`] or [`CreationError::ReviewMismatch`]
    /// if the caller rejects the reconstructed plan.
    pub fn apply_create_checked(
        &mut self,
        prepared: &PreparedCreate,
        matches_review: impl FnOnce(&CreationPlan) -> bool,
    ) -> Result<CreationResult, CreationError> {
        self.publish_create(prepared, |plan| {
            if !matches_review(plan) {
                return Err(CreationError::ReviewMismatch);
            }
            // Only a checked primitive relies on the current root profile. Keep
            // it stable through publication without changing portable CLI plans.
            if let Some(root) = plan.qualified_root.take() {
                plan.reference_sources.push(root);
            }
            Ok(())
        })
    }

    fn publish_create(
        &mut self,
        prepared: &PreparedCreate,
        review: impl FnOnce(&mut CreationPlan) -> Result<(), CreationError>,
    ) -> Result<CreationResult, CreationError> {
        let guard = Guard::acquire(self.project().root())?;
        guard.check_clear(self.project().source())?;
        let mut plan = self.preview_prepared_create(prepared)?;
        review(&mut plan)?;
        let paths: Vec<_> = std::iter::once(&plan.path)
            .chain(plan.reference_sources.iter().map(|(path, _)| path))
            .map(|path| self.project().source().join(path))
            .collect();
        // Keep the root and all reviewed dependencies stable through publication.
        let _lease = if plan
            .reference_sources
            .iter()
            .any(|(path, _)| path == self.source.descriptor())
        {
            SourceLease::acquire_batch(self.project().root(), &paths)
        } else {
            SourceLease::acquire(self.project().root(), &paths)
        }
        .map_err(creation_lock_error)?;
        for (path, expected) in &plan.reference_sources {
            let current = if plan.prepared.project_snapshot.is_some() {
                self.source.read_exact_xml(path)
            } else {
                self.source.read_xml(path)
            }
            .map_err(WorkspaceError::Source)?;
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
        self.creation_discovery(owner, include_defined_types, requested_kind, None)
            .map(|discovery| discovery.schema)
    }

    fn creation_discovery(
        &mut self,
        owner: &ObjectId,
        include_defined_types: bool,
        requested_kind: Option<CreationKind>,
        proposed: Option<(&CreationIdentity, &str)>,
    ) -> Result<CreationDiscovery, CreationError> {
        let object = self.reveal_declared_object(owner)?;
        let accumulation = object.kind == MetadataKind::AccumulationRegister;
        let register_field = accumulation || object.kind == MetadataKind::InformationRegister;
        let selected = requested_kind
            .or_else(|| register_field.then_some(RegisterCreationSchema::DEFAULT_KIND));
        let kinds: Vec<_> = metadata_create::kinds_for_owner(object.kind)
            .iter()
            .copied()
            .filter(|kind| selected.is_none_or(|requested| *kind == requested))
            .collect();
        if kinds.is_empty()
            || self.project().configuration().project_type() == ProjectType::Extension
        {
            return Err(CreationError::UnsupportedOwner(object.kind));
        }
        if accumulation {
            let (mut schema, profile_sources) =
                self.accumulation_schema(&object, &kinds, include_defined_types, proposed)?;
            let field = schema
                .fields
                .pop()
                .ok_or(CreationError::UnsupportedOwner(object.kind))?;
            return Ok(CreationDiscovery {
                schema: CreationSchema {
                    owner: schema.owner,
                    snapshot: schema.snapshot,
                    writable: field.writable,
                    capabilities: field.capabilities,
                    kinds,
                    references: field.references,
                    languages: schema.languages,
                },
                profile_sources,
                ordinary_attribute_220: false,
                qualified_root: None,
            });
        }
        self.check_section_parent(&object)?;
        let (location, input) = self.editing_source(owner)?;
        let snapshot = snapshot(&input);
        let kind = selected.unwrap_or(CreationKind::Attribute);
        let explicit = requested_kind == Some(CreationKind::Attribute);
        let profiles = if register_field || include_defined_types || explicit {
            self.creation_profiles(owner, &input, kind)
        } else {
            None
        };
        let profile = profiles.map(|(profile, _)| profile);
        let writable =
            self.creation_access(owner, &location.path, !register_field || profile.is_some())?;
        let (capabilities, references, writable, qualified_root) = if register_field {
            // The legacy selector always resolves to a single register field.
            let field = self
                .register_fields(&[(kind, profile)], writable, include_defined_types)
                .pop()
                .ok_or(CreationError::UnsupportedOwner(object.kind))?;
            (field.capabilities, field.references, field.writable, None)
        } else {
            let mut references: Vec<_> = self.creation_references().collect();
            if writable
                && include_defined_types
                && let Some(profile) = profile
            {
                self.extend_defined_choices(vec![(profile, &mut references)]);
            }
            let qualified = explicit
                && writable
                && profiles.is_some_and(|(_, own)| own)
                && self
                    .fingerprints
                    .get(&location.path)
                    .is_some_and(|hash| snapshot_digest(hash) == snapshot);
            let (capabilities, root) = self.ordinary_capabilities(profile, &kinds, qualified);
            (capabilities, references, writable, root)
        };
        let schema = CreationSchema {
            owner: owner.clone(),
            snapshot,
            writable,
            capabilities,
            kinds,
            references,
            languages: self.creation_languages()?,
        };
        Ok(CreationDiscovery {
            schema,
            profile_sources: ProfileSources::default(),
            qualified_root,
            ordinary_attribute_220: kind == CreationKind::Attribute
                && matches!(object.kind, MetadataKind::Catalog | MetadataKind::Document)
                && profile == Some(defined_type::DefinedTypeProfile::Attribute220),
        })
    }

    fn check_section_parent(&mut self, object: &super::ObjectSummary) -> Result<(), CreationError> {
        if object.kind == MetadataKind::TabularSection {
            let parent = object.parent.as_ref().ok_or(EditError::UnsupportedValue)?;
            let parent = self.reveal_declared_object(parent)?;
            if !metadata_create::kinds_for_owner(parent.kind)
                .contains(&metadata_create::CreationKind::TablePart)
            {
                return Err(CreationError::UnsupportedOwner(object.kind));
            }
        }
        Ok(())
    }

    fn ordinary_capabilities(
        &self,
        profile: Option<defined_type::DefinedTypeProfile>,
        kinds: &[CreationKind],
        qualified: bool,
    ) -> (CreationCapabilities, Option<TargetSnapshot>) {
        let mut capabilities = metadata_create::capabilities();
        let root = if profile == Some(defined_type::DefinedTypeProfile::Attribute220)
            && kinds.contains(&CreationKind::Attribute)
        {
            self.configure_attribute_profile(&mut capabilities, qualified)
        } else {
            None
        };
        (capabilities, root)
    }

    fn creation_access(
        &mut self,
        owner: &ObjectId,
        path: &Path,
        supported: bool,
    ) -> Result<bool, CreationError> {
        let source_path = self.project().source().join(path);
        match SourceLease::check(self.project().root(), &source_path) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(EditError::Io(error).into()),
        }
        Ok(supported
            && self.can_edit(owner, path)?
            && !std::fs::metadata(source_path)
                .map_err(EditError::Io)?
                .permissions()
                .readonly())
    }

    fn register_fields(
        &self,
        profiles: &[(CreationKind, Option<defined_type::DefinedTypeProfile>)],
        writable: bool,
        include_defined_types: bool,
    ) -> Vec<RegisterFieldSchema> {
        let mut fields: Vec<_> = profiles
            .iter()
            .map(|&(kind, profile)| {
                let mut capabilities = metadata_create::capabilities();
                if kind != CreationKind::Resource {
                    capabilities.kinds = vec![kind];
                }
                Self::configure_register_creation_types(&mut capabilities, profile);
                RegisterFieldSchema {
                    kind,
                    writable: writable && profile.is_some(),
                    capabilities,
                    references: Vec::new(),
                }
            })
            .collect();
        if writable {
            if profiles
                .iter()
                .any(|(_, profile)| profile.is_some_and(|p| !p.direct_reference_kinds().is_empty()))
            {
                for reference in self.creation_references() {
                    for (field, (_, profile)) in fields.iter_mut().zip(profiles) {
                        if profile
                            .is_some_and(|p| p.supports_direct_field_reference(reference.kind))
                        {
                            field.references.push(reference.clone());
                        }
                    }
                }
            }
            if include_defined_types {
                self.extend_characteristic_choices(
                    profiles
                        .iter()
                        .zip(&mut fields)
                        .filter_map(|(&(_, profile), field)| {
                            Some((profile?, &mut field.references))
                        })
                        .collect(),
                );
                self.extend_defined_choices(
                    profiles
                        .iter()
                        .zip(&mut fields)
                        .filter_map(|(&(_, profile), field)| {
                            Some((profile?, &mut field.references))
                        })
                        .collect(),
                );
                for field in &mut fields {
                    field.writable &= !field.capabilities.primitive_types.is_empty()
                        || !field.references.is_empty();
                }
            }
        }
        fields
    }

    fn configure_register_creation_types(
        capabilities: &mut CreationCapabilities,
        profile: Option<defined_type::DefinedTypeProfile>,
    ) {
        if let Some(profile) = profile.filter(|profile| profile.has_full_primitive_set()) {
            profile.configure_direct_primitives(capabilities);
        } else {
            if let Some(profile) = profile {
                profile.configure_register_qualifiers(capabilities);
            }
            capabilities.primitive_types.retain(|choice| {
                profile.is_some_and(|profile| profile.supports_register_primitive(&choice.default))
            });
            if capabilities.primitive_types.is_empty() {
                return;
            }
            if capabilities.number_qualifiers.is_empty() {
                capabilities.limits.number_digits_min = 1;
            }
            capabilities.string_fixed_supported = profile
                .is_some_and(defined_type::DefinedTypeProfile::supports_fixed_register_string);
        }
    }

    fn creation_references(&self) -> impl Iterator<Item = CreationReference> {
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
        #[cfg(test)]
        tests::PLANS.set(tests::PLANS.get() + 1);
        let mut current = self.creation_current()?;
        let discovery = current.creation_discovery(
            &request.owner,
            false,
            Some(request.kind),
            Some((&identity, &request.snapshot)),
        )?;
        let mut schema = discovery.schema;
        let profile_sources = discovery.profile_sources;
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
        validate_languages(&schema, request)?;
        let context = current.editing_document(&request.owner, &location, &input)?;
        let own_configuration =
            current.project().configuration().project_type() == ProjectType::Configuration;
        let mut prepared = PreparedCreate {
            request: request.clone(),
            identity,
            expected_output_snapshot: String::new(),
            project_snapshot: None,
            defined_type_snapshot: definition
                .as_ref()
                .and_then(defined_type::DefinedChoice::definition_snapshot),
            defined_type_target_snapshot: definition
                .as_ref()
                .and_then(defined_type::DefinedChoice::single_target_snapshot),
            reference_snapshots: definition
                .as_ref()
                .map_or_default(defined_type::DefinedChoice::composite_target_snapshots),
        };
        let mut indexing = None;
        let (object_id, edit) = metadata_create::plan(
            &input,
            context.parent,
            &prepared,
            &schema.references,
            own_configuration,
            type_member_limit(&schema.capabilities, request.types.len()),
            |reference| {
                if discovery.ordinary_attribute_220 {
                    indexing = Some(current.indexing_sources(reference, &prepared.identity)?);
                }
                Ok(indexing
                    .as_ref()
                    .is_some_and(|sources| sources.root.is_some()))
            },
        )?;
        prepared.expected_output_snapshot = snapshot(edit.output());
        let mut reference_sources = if let Some(choice) = definition {
            let mut sources = vec![(choice.path, choice.snapshot)];
            sources.extend(choice.targets.into_values());
            sources
        } else if let Some(sources) = indexing {
            sources.bind(&mut prepared)
        } else {
            current.direct_creation_sources(
                &input,
                &schema.references,
                &mut prepared,
                &profile_sources.attribute_ids,
            )?
        };
        if matches!(
            request.kind,
            CreationKind::Dimension | CreationKind::Attribute
        ) && !profile_sources.files.is_empty()
        {
            let source =
                std::fs::canonicalize(current.project().source()).map_err(EditError::Io)?;
            prepared.project_snapshot = Some(crate::project::metadata_edit::snapshot_bytes(
                source.as_os_str().as_encoded_bytes(),
            ));
            for (id, (_, hash)) in &profile_sources.files {
                prepared
                    .reference_snapshots
                    .insert(id.clone(), hash.clone());
            }
        }
        reference_sources.extend(profile_sources.files.into_values());
        Ok(CreationPlan {
            qualified_root: discovery
                .qualified_root
                .filter(|_| qualified_type(&schema.capabilities, &request.types)),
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
            && self.objects.get(&request.owner).is_some_and(|owner| {
                matches!(
                    owner.kind,
                    MetadataKind::InformationRegister | MetadataKind::AccumulationRegister
                )
            }))
    }

    fn creation_target_source(
        &self,
        id: &ObjectId,
        profile: Option<defined_type::DefinedTypeProfile>,
    ) -> Result<(PathBuf, String), LoadError> {
        #[cfg(test)]
        tests::TARGET_READS.set(tests::TARGET_READS.get() + 1);
        if !profile.is_some_and(defined_type::DefinedTypeProfile::exact_reference) {
            return metadata_parser::descriptor_source(&self.source, id)
                .map(|(location, input)| (location.path, input));
        }
        // A direct target has a single top-level spelling. Resolve it without
        // probing payloads or opening aliases before the checked read.
        let (owner, paths) = self
            .source
            .descriptor_candidates(id)
            .map_err(LoadError::Source)?;
        let [path] = paths.as_slice() else {
            return Err(LoadError::MissingDescriptor(id.clone()));
        };
        if owner != *id {
            return Err(LoadError::ObjectNotFound(id.clone()));
        }
        let input = self
            .source
            .read_exact_xml(path)
            .map_err(LoadError::Source)?
            .ok_or_else(|| LoadError::MissingDescriptor(id.clone()))?;
        Ok((path.clone(), input))
    }

    /// Read the selected target once, even when its revision rules out the indexing default.
    fn indexing_sources(
        &mut self,
        reference: &CreationReference,
        identity: &CreationIdentity,
    ) -> Result<IndexingSources, CreationError> {
        let (path, input) = self
            .creation_target_source(&reference.object, None)
            .map_err(WorkspaceError::Load)?;
        let document = reference_descriptor(&input, &path, &reference.object)?;
        let root = self.indexing_root(reference, document.root_element())?;
        if root.is_some() {
            identity.validate(CreationKind::Attribute, &document)?;
        }
        Ok(IndexingSources {
            target: (reference.object.clone(), (path, snapshot(&input))),
            root: root.map(|source| (self.source.root().id().clone(), source)),
        })
    }

    fn direct_creation_sources(
        &self,
        owner_input: &str,
        references: &[CreationReference],
        prepared: &mut PreparedCreate,
        attribute_ids: &BTreeSet<String>,
    ) -> Result<Vec<TargetSnapshot>, CreationError> {
        let request = &prepared.request;
        let register_field = self.is_register_field_creation(request);
        let mut selected = request
            .types
            .iter()
            .filter_map(|value| match value {
                CreateType::Reference { object } => Some(object),
                _ => None,
            })
            .peekable();
        if selected.peek().is_none() {
            return Ok(Vec::new());
        }
        let profile = if register_field {
            self.defined_type_profile(&request.owner, owner_input, request.kind)
        } else {
            None
        };
        let mut sources = Vec::with_capacity(request.types.len());
        // Only references accepted by the typed plan builder may reach the write guard.
        for object in selected {
            let unknown_reference = || CreationError::Invalid {
                field: "types",
                reason: if profile
                    == Some(defined_type::DefinedTypeProfile::AccumulationAttribute220)
                {
                    "accumulation_attribute_reference"
                } else {
                    "unknown_reference"
                },
            };
            // Explicit reference requests skip enumeration. Both an absent
            // descriptor and a different identity invalidate the chosen reference.
            let target_error = |error| match error {
                WorkspaceError::Load(
                    LoadError::MissingDescriptor(_) | LoadError::ObjectNotFound(_),
                ) if profile.is_some_and(defined_type::DefinedTypeProfile::exact_reference) => {
                    unknown_reference()
                }
                other => CreationError::from(other),
            };
            let (path, input) = self
                .creation_target_source(object, profile)
                .map_err(|error| target_error(WorkspaceError::Load(error)))?;
            let document = reference_descriptor(&input, &path, object).map_err(target_error)?;
            if register_field
                && !references
                    .iter()
                    .find(|reference| &reference.object == object)
                    .is_some_and(|reference| {
                        defined_type::direct_field_target_valid(
                            document.root_element(),
                            reference,
                            profile,
                            attribute_ids,
                            request.types.len(),
                        )
                    })
            {
                return Err(unknown_reference());
            }
            if profile.is_some_and(defined_type::DefinedTypeProfile::exact_reference) {
                // A rebound plan must not give the new field an existing target UUID.
                prepared.identity.validate(request.kind, &document)?;
            }
            let hash = snapshot(&input);
            prepared
                .reference_snapshots
                .insert(object.clone(), hash.clone());
            sources.push((path, hash));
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

fn qualified_type(caps: &CreationCapabilities, types: &[CreateType]) -> bool {
    // Limits and the scale/precision relation were checked by metadata_create::plan.
    caps.primitive_types
        .iter()
        .any(|choice| match (&choice.default, types) {
            (CreateType::String { .. }, [CreateType::String { fixed, .. }]) => {
                !fixed || caps.string_fixed_supported
            }
            (CreateType::Number { .. }, [CreateType::Number { .. }]) => {
                caps.number_qualifiers.is_empty()
            }
            _ => false,
        })
}

fn validate_languages(
    schema: &CreationSchema,
    request: &CreateRequest,
) -> Result<(), CreationError> {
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
    Ok(())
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
