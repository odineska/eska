//! Document and catalog targets can far outnumber the descriptor LRU. Keep only verified root
//! summaries on the resident list owner, never as independently navigable branches.

use super::{ProjectSession, metadata_parser};
use crate::project::{
    metadata_model::{LocalizedText, MetadataKind, ObjectId},
    metadata_parser::ParsedObject,
    metadata_workspace::MemberIssue,
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) type RootSummaries = BTreeMap<usize, ([u8; 32], ParsedObject)>;

/// Temporary XML buffers belong to one request, not to the session.
#[derive(Default)]
pub(in crate::project::metadata_workspace) struct RootSummaryBatch {
    owner: Option<PathBuf>,
    input: String,
    check: String,
}

impl ProjectSession {
    pub(in crate::project::metadata_workspace) fn root_summary_batch(
        &self,
        id: &ObjectId,
    ) -> RootSummaryBatch {
        RootSummaryBatch {
            owner: self
                .source
                .descriptor_candidates(id)
                .ok()
                .and_then(|(_, paths)| {
                    paths
                        .into_iter()
                        .find(|p| self.cache.entries.contains_key(p))
                }),
            ..RootSummaryBatch::default()
        }
    }

    pub(in crate::project::metadata_workspace) fn root_summary_member(
        &mut self,
        batch: &mut RootSummaryBatch,
        index: usize,
        id: &ObjectId,
        kind: MetadataKind,
        emit: impl FnOnce(&ParsedObject),
    ) -> Result<(), MemberIssue> {
        let Some(location) = self
            .source
            .object_descriptor(id)
            .map_err(|_| MemberIssue::Unavailable)?
        else {
            let known = self
                .source
                .descriptor_candidates(id)
                .is_ok_and(|(_, paths)| {
                    paths
                        .iter()
                        .any(|path| self.fingerprints.contains_key(path))
                });
            return Err(if known {
                MemberIssue::Unavailable
            } else {
                MemberIssue::Missing
            });
        };
        let path = location.path;
        if !self
            .source
            .read_xml_into(&path, true, &mut batch.input)
            .map_err(|_| MemberIssue::Unavailable)?
        {
            return Err(MemberIssue::Unavailable);
        }
        let hash = self.hash_descriptor(&batch.input);
        if self.fingerprints.contains_key(&path) {
            self.verify_fingerprint(&path, Some(&hash))
                .map_err(|_| MemberIssue::Unavailable)?;
            if let Some(parsed) = self.cache.peek(&path) {
                emit(parsed.canonical_root(id).ok_or(MemberIssue::Unavailable)?);
                return Ok(());
            }
            let previous = batch
                .owner
                .as_ref()
                .and_then(|path| self.cache.entries.get(path))
                .and_then(|entry| entry.root_summaries.get(&index))
                .filter(|(_, object)| object.metadata.id() == id);
            if let Some((digest, object)) = previous
                && *digest == hash
            {
                emit(object);
                return Ok(());
            }
        }
        self.cache.stats.parses += 1;
        self.cache.stats.last_parsed = Some(path.clone());
        // Reuse the admission buffer for the projection before the second read.
        let object =
            metadata_parser::reference_root_summary(&batch.input, id, kind, &mut batch.check)
                .map_err(|_| MemberIssue::Unavailable)?;
        // Match ordinary admission: a concurrent rewrite must not publish a mixed snapshot.
        if !self
            .source
            .read_xml_into(&path, true, &mut batch.check)
            .map_err(|_| MemberIssue::Unavailable)?
            || batch.check != batch.input
        {
            return Err(MemberIssue::Unavailable);
        }
        self.fingerprints.insert(path, hash);
        emit(&object);
        // Subsystem lists permit more rows than other list profiles.
        // Bound retained summaries by count, not by the original row index.
        if compact(&object)
            && let Some(entry) = batch
                .owner
                .as_ref()
                .and_then(|p| self.cache.entries.get_mut(p))
            && (entry.root_summaries.len() < super::super::list_members::MAX_MEMBERS
                || entry.root_summaries.contains_key(&index))
        {
            entry.root_summaries.insert(index, (hash, object));
        }
        Ok(())
    }
}

// The number of slots is bounded by MAX_MEMBERS. Never retain large UUIDs or
// synonym payloads from individual targets in the owner's cache entry.
fn compact(object: &ParsedObject) -> bool {
    object.metadata.uuid().len()
        + object.metadata.name().len()
        + object.metadata.id().as_str().len()
        + object.synonyms.capacity() * size_of::<LocalizedText>()
        + object
            .synonyms
            .iter()
            .map(|text| text.language.capacity() + text.content.capacity())
            .sum::<usize>()
        <= 1024
}
