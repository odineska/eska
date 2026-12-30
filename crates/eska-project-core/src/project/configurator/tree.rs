//! Tree values do not own XML, scan directories, or decide presentation locale.

use std::collections::BTreeMap;

use super::ConfiguratorSchema;
use crate::project::{
    designer_source::{DesignerSource, SourceError},
    metadata_model::{MetadataKind, ModuleRole, NodeId, ObjectId},
    metadata_parser::{Diagnostic, ParsedDescriptor},
};

mod builder;

/// Only proven emptiness can hide a root section; unloaded/error states are distinct.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChildrenState {
    Empty,
    NonEmpty,
    Unloaded,
    Error,
}

/// Text from metadata is not localized; schema labels are resolved outside core.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TreeLabel {
    Name(String),
    Key(String),
    IndexedKey { key: String, index: u32 },
}

/// One stable tree node; virtual parents are separate from metadata's logical ancestry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreeNode {
    pub id: NodeId,
    /// Authoritative object kind, including inline children; virtual nodes have no object kind.
    pub metadata_kind: Option<MetadataKind>,
    pub parent: Option<NodeId>,
    pub label: TreeLabel,
    pub children: Vec<NodeId>,
    pub state: ChildrenState,
    pub expanded_by_default: bool,
    pub root_section: bool,
    /// A supported module role may still be absent; discovery checks exact files before writing.
    pub module_creation: bool,
    pub diagnostics: Vec<Diagnostic>,
}

impl TreeNode {
    /// Numbered subaccounts share a localized pattern rather than embedding translated names.
    pub(crate) fn standard_attribute(
        owner: &ObjectId,
        owner_kind: MetadataKind,
        name: String,
    ) -> Self {
        let label = ["ExtDimensionType", "ExtDimension"]
            .into_iter()
            .find_map(|prefix| {
                name.strip_prefix(prefix)?
                    .parse()
                    .ok()
                    .map(|index| TreeLabel::IndexedKey {
                        key: format!("platform-value-StandardAttribute-{prefix}"),
                        index,
                    })
            })
            .unwrap_or_else(|| {
                TreeLabel::Key(
                    if owner_kind == MetadataKind::DocumentJournal && name == "Type" {
                        "platform-property-md-Type".into()
                    } else {
                        format!("platform-value-StandardAttribute-{name}")
                    },
                )
            });
        Self {
            id: NodeId::StandardAttribute {
                owner: owner.clone(),
                name,
            },
            metadata_kind: None,
            parent: Some(NodeId::Collection {
                owner: owner.clone(),
                kind: crate::project::metadata_model::CollectionKind::StandardAttributes,
            }),
            label,
            children: Vec::new(),
            state: ChildrenState::Empty,
            expanded_by_default: false,
            root_section: false,
            module_creation: false,
            diagnostics: Vec::new(),
        }
    }

    /// Empty known leaves cannot expand; unloaded and failed branches may be opened or retried.
    #[must_use]
    pub fn can_expand(&self) -> bool {
        !self.children.is_empty() || self.state != ChildrenState::Empty
    }
}

/// File availability is supplied separately so projection itself never touches the filesystem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModuleAvailability {
    Unloaded,
    /// Roles of existing BSL files, not hypothetical or binary-only modules.
    Loaded(Vec<ModuleRole>),
    /// The caller retains the structured source error; the tree must not claim emptiness.
    Failed,
}

impl ModuleAvailability {
    /// Probe only applicable BSL paths of this owner; never read module bodies or child XML.
    ///
    /// # Errors
    /// Returns source containment/layout failures, to be preserved by the workspace boundary.
    pub fn resolve(
        source: &DesignerSource,
        schema: &ConfiguratorSchema,
        owner: &ObjectId,
        kind: MetadataKind,
    ) -> Result<Self, SourceError> {
        let mut roles = Vec::new();
        for &role in schema.modules(owner, kind) {
            if source.module(owner, role)?.is_some() {
                roles.push(role);
            }
        }
        Ok(Self::Loaded(roles))
    }
}

/// View filtering leaves identities, nested collections and underlying nodes unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TreeOptions {
    pub hide_empty_root_sections: bool,
}

impl Default for TreeOptions {
    /// The user requested root-only empty-section filtering enabled initially.
    fn default() -> Self {
        Self {
            hide_empty_root_sections: true,
        }
    }
}

/// Projection of one descriptor, including unopened references and already parsed inline data.
#[derive(Clone, Debug)]
pub struct ConfiguratorTree {
    root: NodeId,
    nodes: BTreeMap<NodeId, TreeNode>,
}

/// Reject inconsistent caller-supplied metadata rather than constructing a partial false tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TreeError {
    EmptyDescriptor,
    DuplicateObject(ObjectId),
    MissingChild(ObjectId),
    InvalidStandardAttributeCount { owner: ObjectId, value: String },
}

impl ConfiguratorTree {
    /// Project a descriptor and module availability without opening descendants.
    ///
    /// # Errors
    /// Returns an empty descriptor, duplicate identity or unresolved logical child reference.
    pub fn build(
        schema: &ConfiguratorSchema,
        descriptor: &ParsedDescriptor,
        modules: &BTreeMap<ObjectId, ModuleAvailability>,
        compatibility: &str,
    ) -> Result<Self, TreeError> {
        builder::build(schema, descriptor, modules, compatibility)
    }

    /// Project one predefined payload without loading unrelated metadata or modules.
    pub(crate) fn predefined(
        owner: &ObjectId,
        descriptor: &ParsedDescriptor,
    ) -> Result<Self, TreeError> {
        builder::predefined(owner, descriptor)
    }

    /// Return the projection root; separate nested descriptors retain their original identity.
    #[must_use]
    pub const fn root(&self) -> &NodeId {
        &self.root
    }

    /// Locate a node by identity without parsing XML or performing filesystem operations.
    #[must_use]
    pub fn node(&self, id: &NodeId) -> Option<&TreeNode> {
        self.nodes.get(id)
    }

    /// Return immediate children with root-only filtering applied, preserving declaration order.
    #[must_use]
    pub fn children(&self, id: &NodeId, options: TreeOptions) -> Option<Vec<&TreeNode>> {
        self.node(id).map(|node| {
            node.children
                .iter()
                .filter_map(|id| self.node(id))
                .filter(|node| {
                    !(options.hide_empty_root_sections
                        && node.root_section
                        && node.state == ChildrenState::Empty)
                })
                .collect()
        })
    }

    /// Iterate all projected nodes for inspection, including sections hidden by view options.
    pub fn nodes(&self) -> impl Iterator<Item = &TreeNode> {
        self.nodes.values()
    }

    /// Transfer the completed tree into the session without copying labels,
    /// child vectors, diagnostics or the `BTreeMap`'s storage.
    pub(crate) fn into_nodes(self) -> BTreeMap<NodeId, TreeNode> {
        self.nodes
    }
}
