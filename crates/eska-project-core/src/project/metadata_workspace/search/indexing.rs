use super::{IndexFailure, IndexProgress, IndexState, Record, SearchIndex};
use crate::project::{
    configurator::ConfiguratorTree,
    metadata_model::{LocalizedText, MetadataKind, NodeId, ObjectId},
    metadata_parser::PropertiesMode,
    metadata_workspace::{ProjectSession, WorkspaceError},
};
use std::collections::{BTreeMap, BTreeSet};

impl ProjectSession {
    /// Explicitly schedule full metadata coverage; opening/rendering the tree never calls this.
    pub fn start_search_index(&mut self) {
        self.search_index = SearchIndex::default();
        self.search_index.state = IndexState::Building;
        self.search_index
            .pending
            .insert(self.source.root().id().clone(), Vec::new());
    }

    /// Visit up to 64 metadata owners per call, including their optional predefined payloads.
    ///
    /// Every failure is retained in `search_failures` and progress remains visibly incomplete.
    pub fn index_search_step(&mut self, descriptors: usize) -> IndexProgress {
        if self.search_index.state != IndexState::Building {
            return self.search_progress();
        }
        for _ in 0..descriptors.min(64) {
            let Some((owner, ancestors)) = self.search_index.pending.pop_first() else {
                break;
            };
            if let Err(error) = self.index_descriptor(&owner, &ancestors) {
                self.search_index
                    .failures
                    .insert(owner.clone(), IndexFailure::Read(error));
                self.search_index.hide(&owner, self.source.root().id());
            }
        }
        self.search_index.settle();
        if self.search_index.state != IndexState::Building
            && let Some(cache) = &mut self.source.disk_cache
        {
            cache.flush();
        }
        self.search_progress()
    }

    /// Inspect structured failures without copying IO errors or hiding unsupported XML fragments.
    pub fn search_failures(&self) -> impl Iterator<Item = (&ObjectId, &IndexFailure)> {
        self.search_index.failures.iter()
    }

    /// Prepare one descriptor's search data without loading BSL, payloads, or visible tree nodes.
    fn index_descriptor(
        &mut self,
        owner: &ObjectId,
        ancestors: &[NodeId],
    ) -> Result<(), WorkspaceError> {
        let parsed = self.load(owner, PropertiesMode::Summary)?;
        let mut diagnostics = parsed.diagnostics.clone();
        let tree = ConfiguratorTree::build(&self.schema, &parsed, &BTreeMap::new(), "")
            .map_err(WorkspaceError::Tree)?;
        self.verify_source(owner)?;
        let references: BTreeSet<_> = parsed
            .references
            .iter()
            .map(|reference| reference.id.clone())
            .collect();
        let removed: BTreeSet<_> = self
            .search_index
            .references
            .get(owner)
            .into_iter()
            .flatten()
            .filter(|id| !references.contains(*id))
            .cloned()
            .collect();
        self.remove_search_subtrees(&removed)?;
        self.search_index
            .remove_owner(owner, self.source.root().id());
        for object in &parsed.objects {
            let id = object.metadata.id();
            self.insert_search_record(
                owner,
                id,
                object.metadata.kind(),
                object.metadata.name(),
                &object.synonyms,
                full_ancestry(&tree, id, ancestors)?,
            )?;
        }
        for reference in &parsed.references {
            let id = &reference.id;
            let ancestry = full_ancestry(&tree, id, ancestors)?;
            if !self.search_index.references.contains_key(id)
                && !self.search_index.failures.contains_key(id)
            {
                self.search_index
                    .pending
                    .insert(id.clone(), ancestry[..ancestry.len() - 1].to_vec());
            }
            if !self.search_index.records.contains_key(id) {
                self.insert_search_record(
                    owner,
                    id,
                    reference.kind,
                    &reference.name,
                    &[],
                    ancestry,
                )?;
            }
        }
        // A later payload failure hides this branch, but its children are already scheduled.
        // A retry must still be able to remove references dropped from the next descriptor.
        self.search_index
            .references
            .insert(owner.clone(), references);
        for object in &parsed.objects {
            if !crate::project::configurator::ConfiguratorSchema::collections(
                object.metadata.kind(),
            )
            .contains(&MetadataKind::PredefinedItem)
                || object.metadata.kind() == MetadataKind::PredefinedItem
            {
                continue;
            }
            let predefined = self.load_predefined(object.metadata.id(), PropertiesMode::Summary)?;
            let items = ConfiguratorTree::predefined(object.metadata.id(), &predefined)
                .map_err(WorkspaceError::Tree)?;
            let parent_path = full_ancestry(&tree, object.metadata.id(), ancestors)?;
            for item in &predefined.objects {
                self.insert_search_record(
                    owner,
                    item.metadata.id(),
                    item.metadata.kind(),
                    item.metadata.name(),
                    &item.synonyms,
                    full_ancestry(&items, item.metadata.id(), &parent_path)?,
                )?;
            }
            diagnostics.extend(predefined.diagnostics.iter().cloned());
        }
        self.search_index.restore(owner, self.source.root().id());
        self.search_index.failures.remove(owner);
        if !diagnostics.is_empty() {
            self.search_index
                .failures
                .insert(owner.clone(), IndexFailure::Unsupported(diagnostics));
        }
        Ok(())
    }

    /// Normalize text once, retaining distinct identities even when labels are identical.
    fn insert_search_record(
        &mut self,
        owner: &ObjectId,
        id: &ObjectId,
        kind: MetadataKind,
        name: &str,
        synonyms: &[LocalizedText],
        ancestry: Vec<NodeId>,
    ) -> Result<(), WorkspaceError> {
        let (descriptor, paths) = self
            .source
            .descriptor_candidates(id)
            .map_err(WorkspaceError::Source)?;
        for path in paths {
            self.search_index.paths.insert(path, descriptor.clone());
        }
        self.search_index.insert(
            id,
            Record {
                owner: owner.clone(),
                kind,
                name: name.to_owned(),
                folded: name.to_lowercase(),
                synonyms: synonyms.to_vec(),
                folded_synonyms: synonyms
                    .iter()
                    .map(|text| (text.language.clone(), text.content.to_lowercase()))
                    .collect(),
                ancestry,
            },
            self.source.root().id(),
        );
        Ok(())
    }

    /// Scan typed ancestry once for the entire batch of removed branches.
    fn remove_search_subtrees(
        &mut self,
        owners: &BTreeSet<ObjectId>,
    ) -> Result<(), WorkspaceError> {
        if owners.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = self
            .search_index
            .records
            .iter()
            .filter(|(_, record)| {
                record
                    .ancestry
                    .iter()
                    .any(|node| matches!(node, NodeId::Object(id) if owners.contains(id)))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.search_index.remove(&id);
            self.search_index.pending.remove(&id);
            self.search_index.references.remove(&id);
            self.search_index.failures.remove(&id);
            self.search_index.restore(&id, self.source.root().id());
            let (_, paths) = self
                .source
                .descriptor_candidates(&id)
                .map_err(WorkspaceError::Source)?;
            for path in paths {
                self.cache.remove(&path);
                self.fingerprints.remove(&path);
                self.search_index.paths.remove(&path);
            }
        }
        Ok(())
    }
}

/// Combine the local projection with its known global virtual ancestry.
fn full_ancestry(
    tree: &ConfiguratorTree,
    owner: &ObjectId,
    ancestors: &[NodeId],
) -> Result<Vec<NodeId>, WorkspaceError> {
    let mut current = Some(NodeId::Object(owner.clone()));
    let mut path = Vec::new();
    while let Some(id) = current.take() {
        let node = tree
            .node(&id)
            .ok_or_else(|| WorkspaceError::UnknownNode(id.clone()))?;
        path.push(id);
        current.clone_from(&node.parent);
    }
    path.reverse();
    let mut result = ancestors.to_vec();
    result.extend(path);
    Ok(result)
}
