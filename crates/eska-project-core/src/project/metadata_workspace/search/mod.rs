//! Explicit, cooperative metadata indexing independent of visible tree expansion.
mod indexing;
mod query;

use super::WorkspaceError;
use crate::project::{
    metadata_model::{LocalizedText, MetadataKind, NodeId, ObjectId, ProjectScope},
    metadata_parser::Diagnostic,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

/// Incomplete work and failed XML are never represented as a successful empty index.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IndexState {
    #[default]
    NotStarted,
    Building,
    Cancelled,
    Ready,
    Incomplete,
}

/// Progress belongs to one project session and generation.
#[derive(Clone, Debug)]
pub struct IndexProgress {
    pub state: IndexState,
    pub generation: u64,
    pub indexed_objects: usize,
    pub pending_descriptors: usize,
    pub failed_descriptors: usize,
}

/// Retain structured reasons for incomplete coverage, including recoverable parser diagnostics.
#[derive(Debug)]
pub enum IndexFailure {
    Read(WorkspaceError),
    Unsupported(Vec<Diagnostic>),
}

/// Literal substring matching; language filters synonym keys only, never object names.
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub limit: usize,
    pub synonym_language: Option<String>,
}

impl Default for SearchOptions {
    /// Keep interactive responses small; callers can request at most 500 hits.
    fn default() -> Self {
        Self {
            limit: 50,
            synonym_language: None,
        }
    }
}

/// Stable ranking: exact, prefix, substring; names win over synonyms within each category.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MatchRank {
    ExactName,
    ExactSynonym,
    PrefixName,
    PrefixSynonym,
    SubstringName,
    SubstringSynonym,
}

/// A real object hit, scoped independently from objects with identical labels elsewhere.
#[derive(Clone, Debug)]
pub struct SearchHit {
    pub project: ProjectScope,
    pub generation: u64,
    pub object: ObjectId,
    pub node: NodeId,
    pub kind: MetadataKind,
    pub name: String,
    pub synonyms: Vec<LocalizedText>,
    /// Inclusive root-to-object tree ancestry, including virtual collections.
    pub ancestry: Vec<NodeId>,
    pub rank: MatchRank,
}

#[derive(Clone, Debug)]
pub struct SearchResponse {
    pub progress: IndexProgress,
    pub hits: Vec<SearchHit>,
    pub truncated: bool,
}

#[derive(Debug)]
pub(super) struct Record {
    pub owner: ObjectId,
    pub kind: MetadataKind,
    pub name: String,
    pub folded: String,
    pub synonyms: Vec<LocalizedText>,
    pub folded_synonyms: Vec<(String, String)>,
    pub ancestry: Vec<NodeId>,
}

#[derive(Debug, Default)]
pub(crate) struct SearchIndex {
    pub(super) records: BTreeMap<ObjectId, Record>,
    pub(super) pending: BTreeMap<ObjectId, Vec<NodeId>>,
    pub(super) references: BTreeMap<ObjectId, BTreeSet<ObjectId>>,
    pub(super) failures: BTreeMap<ObjectId, IndexFailure>,
    dirty: BTreeSet<ObjectId>,
    /// Number of records hidden by one or more dirty ancestors.
    hidden: usize,
    /// Fall back to typed scans if a projection breaks the logical ID hierarchy.
    non_hierarchical: bool,
    pub(super) state: IndexState,
    /// Path order is irrelevant to both search ranking and descriptor scheduling.
    pub(crate) paths: HashMap<PathBuf, ObjectId>,
}

impl SearchIndex {
    /// Hide superseded records immediately while scheduling just their owning descriptor.
    pub(crate) fn invalidate(&mut self, owner: &ObjectId, root: &ObjectId) {
        if self.state == IndexState::NotStarted {
            return;
        }
        let ancestry = if owner == root {
            Some(Vec::new())
        } else {
            self.records
                .get(owner)
                .map(|record| record.ancestry[..record.ancestry.len() - 1].to_vec())
        };
        if let Some(ancestry) = ancestry {
            self.pending.insert(owner.clone(), ancestry);
            self.hide(owner, root);
            self.failures.remove(owner);
            if self.state != IndexState::Cancelled {
                self.state = IndexState::Building;
            }
        }
    }

    /// IDs only narrow the scan. Membership still requires exact ownership or typed ancestry.
    /// Configuration children do not include the project root in their IDs.
    fn candidates<'a>(
        &'a self,
        owner: &'a ObjectId,
        root: &ObjectId,
    ) -> impl Iterator<Item = (&'a ObjectId, &'a Record)> {
        use std::ops::Bound::{Included, Unbounded};
        let all = owner == root || self.non_hierarchical;
        let start = if all { Unbounded } else { Included(owner) };
        self.records
            .range::<ObjectId, _>((start, Unbounded))
            .take_while(move |(id, _)| all || id.as_str().starts_with(owner.as_str()))
    }

    /// Count only records whose visibility changes when this one dirty flag toggles.
    fn visible_branch(&self, owner: &ObjectId, root: &ObjectId) -> usize {
        self.candidates(owner, root)
            .filter(|(_, record)| {
                record
                    .ancestry
                    .iter()
                    .any(|node| matches!(node, NodeId::Object(id) if id == owner))
                    && self.visible(record)
            })
            .count()
    }

    fn hide(&mut self, owner: &ObjectId, root: &ObjectId) {
        if !self.dirty.contains(owner) {
            self.hidden += self.visible_branch(owner, root);
            self.dirty.insert(owner.clone());
        }
    }

    fn restore(&mut self, owner: &ObjectId, root: &ObjectId) {
        if self.dirty.remove(owner) {
            self.hidden -= self.visible_branch(owner, root);
        }
    }

    fn insert(&mut self, id: &ObjectId, record: Record, root: &ObjectId) {
        let outside =
            |parent: &ObjectId| parent != root && !id.as_str().starts_with(parent.as_str());
        self.non_hierarchical |= outside(&record.owner)
            || record
                .ancestry
                .iter()
                .any(|node| matches!(node, NodeId::Object(parent) if outside(parent)));
        self.hidden += usize::from(!self.visible(&record));
        if let Some(old) = self.records.insert(id.clone(), record) {
            self.hidden -= usize::from(!self.visible(&old));
        }
    }

    /// A failed first attempt can leave partial records even without a complete descriptor.
    fn remove_owner(&mut self, owner: &ObjectId, root: &ObjectId) {
        if !self.dirty.contains(owner) {
            return;
        }
        let old: Vec<_> = self
            .candidates(owner, root)
            .filter(|(_, record)| &record.owner == owner)
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            self.remove(&id);
        }
    }

    fn remove(&mut self, id: &ObjectId) {
        if let Some(old) = self.records.remove(id) {
            self.hidden -= usize::from(!self.visible(&old));
        }
    }

    /// Membership is tested by typed ancestry, never by ambiguous textual ID prefixes.
    pub(super) fn visible(&self, record: &Record) -> bool {
        self.dirty.is_empty()
            || !record
                .ancestry
                .iter()
                .any(|node| matches!(node, NodeId::Object(id) if self.dirty.contains(id)))
    }

    /// Settle completed cooperative work without losing cancellation intent.
    pub(super) fn settle(&mut self) {
        if self.state == IndexState::Cancelled || self.state == IndexState::NotStarted {
            return;
        }
        self.state = if !self.pending.is_empty() {
            IndexState::Building
        } else if self.failures.is_empty() {
            IndexState::Ready
        } else {
            IndexState::Incomplete
        };
    }
}
