use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
};

use super::{WorkspaceError, cache::DescriptorCache};
use crate::project::{
    Project,
    configurator::{
        ChildrenState, ConfiguratorSchema, ConfiguratorTree, ModuleAvailability, TreeLabel,
        TreeNode, TreeOptions,
    },
    designer_source::{DesignerSource, SourceLocation, SourceRole},
    metadata_model::{CollectionKind, LocalizedText, MetadataKind, NodeId, ObjectId, ProjectScope},
    metadata_parser::{LoadError, LocatedProperty, ParsedDescriptor, PropertiesMode},
};

/// Selecting a visible reference does not require its descriptor or invent a UUID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectSummary {
    pub id: ObjectId,
    pub kind: MetadataKind,
    pub name: String,
    pub parent: Option<ObjectId>,
    pub uuid: Option<String>,
    pub synonyms: Vec<LocalizedText>,
}

/// Visible nodes and bounded descriptor cache share an event-driven generation.
#[derive(Debug)]
pub struct ProjectSession {
    pub(super) source: DesignerSource,
    pub(super) schema: ConfiguratorSchema,
    pub(super) root: NodeId,
    pub(super) nodes: BTreeMap<NodeId, TreeNode>,
    pub(super) objects: BTreeMap<ObjectId, ObjectSummary>,
    pub(super) expanded: BTreeSet<ObjectId>,
    /// Only interactive navigation needs to distinguish unopened leaves from
    /// expandable siblings by probing their module paths.
    probe_unopened_leaves: bool,
    pub(super) cache: DescriptorCache,
    pub(super) search_index: super::search::SearchIndex,
    /// Reverse lookup only. Refresh orders affected owners separately by identity.
    pub(super) by_path: HashMap<PathBuf, ObjectId>,
    pub(super) generation: u64,
    /// A root setting belongs to the session even when its descriptor leaves the bounded LRU.
    pub(super) standard_attribute_compatibility: String,
    pub(super) root_xml: super::xml_context::DescriptorContext,
    /// Root declarations must remain unambiguous after eviction of Configuration.xml.
    pub(super) noncanonical_root_ids: BTreeSet<ObjectId>,
    /// Only expanded standard groups record their explicitly referenced metadata dependencies.
    pub(super) standard_attribute_dependencies: BTreeMap<ObjectId, BTreeSet<ObjectId>>,
    pub(super) support_rules: super::support::RuleCache,
    pub(super) support_cache: Option<super::support::SupportCache>,
    pub(super) support_descriptors: super::support::SupportDescriptors,
    pub(super) fingerprints: BTreeMap<PathBuf, [u8; 32]>,
    pub(super) edit_history:
        BTreeMap<super::editing_history::EditedSource, super::editing_history::EditHistory>,
    pub(super) spreadsheet_history_enabled: bool,
    pub(super) source_protections: super::source_protection::SourceProtections,
}

impl ProjectSession {
    /// Open one checked source without loading referenced child descriptors.
    pub(crate) fn open(source: DesignerSource) -> Result<Self, WorkspaceError> {
        Self::open_prepared(source, None)
    }

    /// Consume the root already parsed during checked source opening.
    pub(super) fn open_with_root(
        source: DesignerSource,
        parsed: ParsedDescriptor,
        input: String,
    ) -> Result<Self, WorkspaceError> {
        Self::open_prepared(source, Some((parsed, input)))
    }

    fn open_prepared(
        source: DesignerSource,
        prepared: Option<(ParsedDescriptor, String)>,
    ) -> Result<Self, WorkspaceError> {
        let mut session = Self::unexpanded(source, prepared.is_none());
        let id = session.source.root().id().clone();
        if let Some((parsed, input)) = prepared {
            let parsed = session.admit_opened_root(parsed, &input)?;
            session.expand_parsed(&id, &parsed)?;
        } else {
            session.expand(&id)?;
        }
        Ok(session)
    }

    /// Only the root and the two selected declarations are needed by a one-shot role
    /// operation. A navigation tree would also probe unrelated configuration modules.
    pub(super) fn open_role_pair(
        source: DesignerSource,
        parsed: ParsedDescriptor,
        input: &str,
        captured_bytes: usize,
    ) -> Result<Self, WorkspaceError> {
        let mut session = Self::unexpanded(source, false);
        // This short-lived session retains at most three already bounded inputs.
        session.set_cache_limits(super::CacheLimits {
            descriptors: 3,
            source_bytes: captured_bytes,
        });
        let parsed = session.admit_opened_root(parsed, input)?;
        session.retain_objects(&parsed)?;
        Ok(session)
    }

    fn unexpanded(source: DesignerSource, probe_unopened_leaves: bool) -> Self {
        let schema = ConfiguratorSchema::for_source(&source);
        let root = NodeId::Object(source.root().id().clone());
        Self {
            source,
            schema,
            root,
            nodes: BTreeMap::new(),
            objects: BTreeMap::new(),
            expanded: BTreeSet::new(),
            probe_unopened_leaves,
            cache: DescriptorCache::default(),
            search_index: super::search::SearchIndex::default(),
            by_path: HashMap::new(),
            generation: 0,
            standard_attribute_compatibility: String::new(),
            root_xml: super::xml_context::DescriptorContext::default(),
            noncanonical_root_ids: BTreeSet::new(),
            standard_attribute_dependencies: BTreeMap::new(),
            support_cache: None,
            support_descriptors: super::support::SupportDescriptors::default(),
            support_rules: super::support::RuleCache::default(),
            fingerprints: BTreeMap::new(),
            edit_history: BTreeMap::new(),
            spreadsheet_history_enabled: true,
            source_protections: super::source_protection::SourceProtections::default(),
        }
    }

    /// Return checked project paths and manifest settings.
    #[must_use]
    pub const fn project(&self) -> &Project {
        self.source.project()
    }

    /// Return the selected member's namespace.
    #[must_use]
    pub const fn scope(&self) -> &ProjectScope {
        self.source.scope()
    }

    /// Return the stable root ID; use node to inspect its presentation data without IO.
    #[must_use]
    pub const fn root(&self) -> &NodeId {
        &self.root
    }

    /// Select an already exposed node without reading or parsing any file.
    ///
    /// # Errors
    /// Returns an unknown ID; arbitrary identities do not trigger source discovery.
    pub fn node(&self, id: &NodeId) -> Result<&TreeNode, WorkspaceError> {
        self.nodes
            .get(id)
            .ok_or_else(|| WorkspaceError::UnknownNode(id.clone()))
    }

    /// Return metadata already known from the owner or its reference, without IO.
    ///
    /// # Errors
    /// Returns an unknown object, including a fabricated descendant not exposed by its owner.
    pub fn object(&self, id: &ObjectId) -> Result<&ObjectSummary, WorkspaceError> {
        self.objects
            .get(id)
            .ok_or_else(|| WorkspaceError::UnknownObject(id.clone()))
    }

    /// Expand only the requested object's descriptor, retaining all virtual parent links.
    ///
    /// # Errors
    /// Distinguishes unknown IDs, missing sources and malformed descriptors.
    /// A failed branch remains selectable and can be retried after the file is corrected.
    pub fn children(
        &mut self,
        id: &NodeId,
        options: TreeOptions,
    ) -> Result<Vec<&TreeNode>, WorkspaceError> {
        self.ensure_children(id)?;
        self.visible_children(id, options)
    }

    fn ensure_children(&mut self, id: &NodeId) -> Result<(), WorkspaceError> {
        self.node(id)?;
        if let NodeId::Object(owner) = id
            && !self.expanded.contains(owner)
            && let Err(error) = self.expand(owner)
        {
            if let Some(node) = self.nodes.get_mut(id) {
                node.state = ChildrenState::Error;
            }
            return Err(error);
        }
        if let NodeId::Collection {
            owner,
            kind: CollectionKind::Metadata(MetadataKind::PredefinedItem),
        } = id
            && matches!(
                self.node(id)?.state,
                ChildrenState::Unloaded | ChildrenState::Error
            )
            && let Err(error) = self.expand_predefined(owner)
        {
            if let Some(node) = self.nodes.get_mut(id) {
                node.state = ChildrenState::Error;
            }
            return Err(error);
        }
        if let NodeId::Collection {
            owner,
            kind: CollectionKind::StandardAttributes,
        } = id
            && matches!(
                self.node(id)?.state,
                ChildrenState::Unloaded | ChildrenState::Error
            )
            && let Err(error) = self.expand_standard_attributes(owner)
        {
            if let Some(node) = self.nodes.get_mut(id) {
                node.state = ChildrenState::Error;
            }
            return Err(error);
        }
        Ok(())
    }

    fn visible_children(
        &self,
        id: &NodeId,
        options: TreeOptions,
    ) -> Result<Vec<&TreeNode>, WorkspaceError> {
        Ok(self
            .node(id)?
            .children
            .iter()
            .filter_map(|child| self.nodes.get(child))
            .filter(|node| {
                !(options.hide_empty_root_sections
                    && node.root_section
                    && node.state == ChildrenState::Empty)
            })
            .collect())
    }

    /// Expose a creation target only for the selected, editable IDE branch.
    ///
    /// Pure tree consumers see existing sources only. A binary module is never
    /// shown as BSL, nor offered as missing merely because it has no BSL file.
    ///
    /// # Errors
    /// Returns the same source and navigation failures as regular child lookup.
    pub fn children_for_authoring(
        &mut self,
        id: &NodeId,
        options: TreeOptions,
        writable: bool,
    ) -> Result<Vec<&TreeNode>, WorkspaceError> {
        self.ensure_children(id)?;
        let NodeId::Object(owner) = id else {
            return self.visible_children(id, options);
        };
        if self.schema.has_direct_modules(owner) {
            return self.visible_children(id, options);
        }
        let collection = NodeId::Collection {
            owner: owner.clone(),
            kind: CollectionKind::Modules,
        };
        let available =
            writable && self.node(id)?.module_creation && self.can_preview_module_creation(owner);
        if let Some(node) = self.nodes.get_mut(&collection) {
            if available || node.state != ChildrenState::Empty {
                node.module_creation = available;
            } else {
                self.nodes.remove(&collection);
                if let Some(parent) = self.nodes.get_mut(id) {
                    parent.children.retain(|child| child != &collection);
                }
            }
        } else if available {
            self.nodes.insert(
                collection.clone(),
                TreeNode {
                    id: collection.clone(),
                    metadata_kind: None,
                    parent: Some(id.clone()),
                    label: TreeLabel::Key("tree-collection-modules".into()),
                    children: Vec::new(),
                    state: ChildrenState::Empty,
                    expanded_by_default: false,
                    root_section: false,
                    module_creation: true,
                    diagnostics: Vec::new(),
                },
            );
            if let Some(node) = self.nodes.get_mut(id) {
                node.children.insert(0, collection);
                if node.state == ChildrenState::Empty {
                    node.state = ChildrenState::NonEmpty;
                }
            }
        }
        self.visible_children(id, options)
    }

    /// Return the inclusive root-to-node presentation path, including virtual collections.
    ///
    /// # Errors
    /// Returns unknown IDs or a broken/cyclic presentation ancestry.
    pub fn ancestry(&self, id: &NodeId) -> Result<Vec<NodeId>, WorkspaceError> {
        let mut path = Vec::new();
        let mut current = Some(id);
        while let Some(id) = current {
            if path.len() >= self.nodes.len() {
                return Err(WorkspaceError::BrokenAncestry(id.clone()));
            }
            let node = self.node(id)?;
            path.push(id.clone());
            current = node.parent.as_ref();
        }
        path.reverse();
        Ok(path)
    }

    /// Read properties from the owning XML, resolving unloaded descendants by declaration.
    ///
    /// Repeated requests use the bounded descriptor cache until invalidation or eviction.
    /// Before publishing a snapshot, reject source changes even without a delivered file event.
    ///
    /// # Errors
    /// Returns unknown objects, absent descriptors, containment or parser failures.
    pub fn properties(&mut self, id: &ObjectId) -> Result<Vec<LocatedProperty>, WorkspaceError> {
        // Refresh and structural edits can leave only the top-level declaration visible.
        match self.object(id) {
            Ok(_) => {}
            Err(WorkspaceError::UnknownObject(_)) if id.parent().is_some() => {
                self.reveal_declared_object(id)?;
            }
            Err(error) => return Err(error),
        }
        let parsed = self.load(id, PropertiesMode::All)?;
        self.verify_source(id)?;
        parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == id)
            .map(|object| object.properties.clone().unwrap_or_default())
            .ok_or_else(|| WorkspaceError::Load(LoadError::ObjectNotFound(id.clone())))
    }

    /// Read the current picture bytes only for common-picture objects, without caching binaries.
    ///
    /// # Errors
    /// Returns an unknown-object error; payload failures are represented inside the preview.
    pub fn picture_preview(
        &self,
        id: &ObjectId,
    ) -> Result<Option<crate::project::designer_source::PicturePreview>, WorkspaceError> {
        Ok((self.object(id)?.kind == MetadataKind::CommonPicture)
            .then(|| self.source.picture_preview(id)))
    }

    /// Return all applicable existing sources; virtual collections intentionally have none.
    ///
    /// Paths are relative to `project().source()`. Module nodes select only their BSL role;
    /// selecting an object retains its descriptor, modules and form/template payloads.
    ///
    /// # Errors
    /// Returns unknown nodes, missing physical sources or structured resolver failures.
    pub fn source(&self, id: &NodeId) -> Result<Vec<SourceLocation>, WorkspaceError> {
        self.node(id)?;
        let sources: Vec<_> = match id {
            NodeId::Collection { .. } | NodeId::StandardAttribute { .. } => return Ok(Vec::new()),
            NodeId::Module { owner, role } => self
                .source
                .module(owner, *role)
                .map_err(WorkspaceError::Source)?
                .into_iter()
                .collect(),
            NodeId::Object(owner) => {
                let object = self.object(owner)?;
                let roles = self.schema.modules(owner, object.kind);
                self.source
                    .sources(owner)
                    .map_err(WorkspaceError::Source)?
                    .into_iter()
                    .filter(|source| match source.role {
                        SourceRole::Module(role) => roles.contains(&role),
                        _ => true,
                    })
                    .collect()
            }
        };
        if sources.is_empty() {
            return Err(WorkspaceError::MissingSource(id.clone()));
        }
        Ok(sources)
    }

    /// Prepare a branch completely before publishing any nodes or object summaries.
    pub(super) fn expand(&mut self, id: &ObjectId) -> Result<(), WorkspaceError> {
        let parsed = self.load(id, PropertiesMode::All)?;
        self.expand_parsed(id, &parsed)
    }

    pub(super) fn expand_parsed(
        &mut self,
        id: &ObjectId,
        parsed: &ParsedDescriptor,
    ) -> Result<(), WorkspaceError> {
        let modules = parsed
            .objects
            .iter()
            .map(|object| {
                ModuleAvailability::resolve(
                    &self.source,
                    &self.schema,
                    object.metadata.id(),
                    object.metadata.kind(),
                )
                .map(|availability| (object.metadata.id().clone(), availability))
            })
            .collect::<Result<_, _>>()
            .map_err(WorkspaceError::Source)?;
        let compatibility = if id == self.source.root().id() {
            parsed
                .objects
                .iter()
                .find(|object| object.metadata.id() == id)
                .and_then(|object| {
                    crate::project::metadata_edit::choice_fields::standard::property(
                        object,
                        "CompatibilityMode",
                    )
                })
                .and_then(|field| match &field.value {
                    crate::project::metadata_model::MetadataValue::Text(value) => {
                        Some(value.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default()
        } else {
            self.standard_attribute_compatibility.clone()
        };
        let tree = ConfiguratorTree::build(&self.schema, parsed, &modules, &compatibility)
            .map_err(WorkspaceError::Tree)?;
        self.verify_source(id)?;
        for object in &parsed.objects {
            let current = ModuleAvailability::resolve(
                &self.source,
                &self.schema,
                object.metadata.id(),
                object.metadata.kind(),
            )
            .map_err(WorkspaceError::Source)?;
            if modules.get(object.metadata.id()) != Some(&current) {
                return Err(WorkspaceError::SourceChanged(
                    self.source.descriptor().to_path_buf(),
                ));
            }
        }
        self.publish_tree(tree);
        self.retain_objects(parsed)?;
        if id == self.source.root().id() {
            self.noncanonical_root_ids
                .clone_from(&parsed.noncanonical_ids);
            self.root_xml = super::xml_context::DescriptorContext::from_descriptor(
                parsed,
                self.project().configuration().project_type(),
            );
        }
        self.standard_attribute_compatibility = compatibility;
        Ok(())
    }

    fn publish_tree(&mut self, tree: ConfiguratorTree) {
        let mut projected = tree.into_nodes();
        if self.nodes.is_empty() && self.expanded.is_empty() {
            // Opening a fresh workspace owns the entire validated projection.
            // Transfer its map directly instead of allocating a duplicate tree.
            if self.probe_unopened_leaves {
                for node in projected.values_mut() {
                    self.probe_unopened_node(node);
                }
            }
            self.nodes = projected;
            return;
        }
        for (key, mut node) in projected {
            // The branch root has no parent in its local projection; retain the global parent.
            if let NodeId::Object(owner) = &key
                && self.expanded.contains(owner)
            {
                continue;
            }
            self.probe_unopened_node(&mut node);
            if let Some(previous) = self.nodes.get(&key) {
                node.parent.clone_from(&previous.parent);
            }
            self.nodes.insert(key, node);
        }
    }

    fn probe_unopened_node(&self, node: &mut TreeNode) {
        if self.probe_unopened_leaves
            && node.state == ChildrenState::Unloaded
            && let NodeId::Object(owner) = &node.id
            && let Some(kind) = node.metadata_kind
        {
            node.state = self.unexpanded_state(owner, kind);
        }
    }

    /// Prove leaf status from the schema and BSL file presence without parsing child XML.
    /// Unsupported structures and failed probes remain expandable for lazy diagnostics.
    pub(super) fn unexpanded_state(&self, owner: &ObjectId, kind: MetadataKind) -> ChildrenState {
        if kind == MetadataKind::ExternalDataSource
            || self.schema.has_root_sections(owner)
            || !self.schema.owner_collections(owner, kind).is_empty()
        {
            return ChildrenState::Unloaded;
        }
        match ModuleAvailability::resolve(&self.source, &self.schema, owner, kind) {
            Ok(ModuleAvailability::Loaded(roles)) if roles.is_empty() => ChildrenState::Empty,
            _ => ChildrenState::Unloaded,
        }
    }

    /// Publish a complete predefined branch only after bounded parsing and source validation.
    fn expand_predefined(&mut self, owner: &ObjectId) -> Result<(), WorkspaceError> {
        let parsed = self.load_predefined(owner, PropertiesMode::Summary)?;
        let tree = ConfiguratorTree::predefined(owner, &parsed).map_err(WorkspaceError::Tree)?;
        let root = tree.root().clone();
        for (key, mut node) in tree.into_nodes() {
            if key == root {
                node.parent = Some(NodeId::Object(owner.clone()));
            }
            self.nodes.insert(key, node);
        }
        self.retain_objects(&parsed)
    }

    /// Keep lightweight navigation summaries separately from the bounded descriptor cache.
    fn retain_objects(&mut self, parsed: &ParsedDescriptor) -> Result<(), WorkspaceError> {
        for reference in &parsed.references {
            self.register_paths(&reference.id)?;
            self.objects
                .entry(reference.id.clone())
                .or_insert_with(|| ObjectSummary {
                    parent: reference.id.parent(),
                    id: reference.id.clone(),
                    kind: reference.kind,
                    name: reference.name.clone(),
                    uuid: None,
                    synonyms: Vec::new(),
                });
        }
        for object in &parsed.objects {
            let metadata = &object.metadata;
            self.register_paths(metadata.id())?;
            self.expanded.insert(metadata.id().clone());
            self.objects.insert(
                metadata.id().clone(),
                ObjectSummary {
                    id: metadata.id().clone(),
                    kind: metadata.kind(),
                    name: metadata.name().to_owned(),
                    parent: metadata.parent().cloned(),
                    uuid: Some(metadata.uuid().to_owned()),
                    synonyms: object.synonyms.clone(),
                },
            );
        }
        Ok(())
    }

    /// Index source layout without stat calls, scans, or opening referenced descriptors.
    pub(super) fn register_paths(&mut self, id: &ObjectId) -> Result<(), WorkspaceError> {
        let (owner, paths) = self
            .source
            .descriptor_candidates(id)
            .map_err(WorkspaceError::Source)?;
        for path in paths {
            self.by_path.insert(path, owner.clone());
        }
        Ok(())
    }
}
