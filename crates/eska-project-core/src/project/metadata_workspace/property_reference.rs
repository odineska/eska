//! Resolve explicit metadata paths against declared objects, without a workspace scan.

use super::{ObjectSummary, ProjectSession, WorkspaceError};
use crate::project::{
    configurator::TreeOptions,
    metadata_model::{CollectionKind, MetadataKind, NodeId, ObjectId},
    metadata_parser::{LoadError, PropertiesMode},
};

impl ProjectSession {
    /// Resolve an externally supplied logical ID through declared ancestry, without an index scan.
    ///
    /// # Errors
    /// Rejects malformed IDs, undeclared ancestors and missing or invalid descriptors.
    pub fn reveal_declared_object(
        &mut self,
        id: &ObjectId,
    ) -> Result<ObjectSummary, WorkspaceError> {
        let parts =
            crate::project::designer_source::identity_parts(id).map_err(WorkspaceError::Source)?;
        let references: Vec<_> = parts
            .iter()
            .map(|part| (part.kind, part.name.as_str()))
            .collect();
        let object = self.property_reference(&references)?;
        if &object.id != id {
            return Err(WorkspaceError::UnknownObject(id.clone()));
        }
        Ok(object)
    }

    /// Load only the declared ancestors and target of an explicit Designer reference.
    ///
    /// # Errors
    /// Rejects undeclared objects and missing or malformed target descriptors.
    pub fn property_reference(
        &mut self,
        parts: &[(MetadataKind, &str)],
    ) -> Result<ObjectSummary, WorkspaceError> {
        let mut parent: Option<ObjectId> = None;
        let mut previous_kind = None;
        for &(kind, name) in parts {
            if let Some(id) = &parent {
                self.children(&NodeId::Object(id.clone()), TreeOptions::default())?;
                if kind == MetadataKind::PredefinedItem
                    && previous_kind != Some(MetadataKind::PredefinedItem)
                {
                    self.children(
                        &NodeId::Collection {
                            owner: id.clone(),
                            kind: CollectionKind::Metadata(MetadataKind::PredefinedItem),
                        },
                        TreeOptions::default(),
                    )?;
                }
            }
            previous_kind = Some(kind);
            let id = ObjectId::from_parts(parent.as_ref(), kind.as_str(), name);
            self.object(&id)?;
            parent = Some(id);
        }
        let id = parent.ok_or_else(|| WorkspaceError::UnknownNode(self.root().clone()))?;
        let parsed = self.load(&id, PropertiesMode::Summary)?;
        let object = parsed
            .objects
            .iter()
            .find(|object| object.metadata.id() == &id)
            .ok_or_else(|| WorkspaceError::Load(LoadError::ObjectNotFound(id.clone())))?;
        let mut summary = self.object(&id)?.clone();
        summary.synonyms.clone_from(&object.synonyms);
        summary.uuid = Some(object.metadata.uuid().to_owned());
        Ok(summary)
    }
}

impl ProjectSession {
    /// Resolve a design-time value by its globally named item within one predefined payload.
    ///
    /// # Errors
    /// Rejects missing or ambiguous names and uses the usual bounded parser and containment checks.
    pub fn predefined_reference(
        &mut self,
        owner: &ObjectId,
        name: &str,
    ) -> Result<ObjectSummary, WorkspaceError> {
        self.children(&NodeId::Object(owner.clone()), TreeOptions::default())?;
        let collection = NodeId::Collection {
            owner: owner.clone(),
            kind: CollectionKind::Metadata(MetadataKind::PredefinedItem),
        };
        self.children(&collection, TreeOptions::default())?;
        let parsed = self.load_predefined(owner, PropertiesMode::Summary)?;
        let mut found = parsed
            .objects
            .iter()
            .filter(|item| item.metadata.name() == name);
        let item = found.next().ok_or_else(|| {
            WorkspaceError::UnknownObject(ObjectId::from_parts(
                Some(owner),
                MetadataKind::PredefinedItem.as_str(),
                name,
            ))
        })?;
        if found.next().is_some() {
            return Err(WorkspaceError::BrokenAncestry(collection));
        }
        Ok(self.object(item.metadata.id())?.clone())
    }
}
