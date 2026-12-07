//! Index metadata for SCM snapshots.
use super::{
    repository::{Error, Operation, Repository},
    status::{Change, Status},
};
use gix::{bstr::ByteSlice, index::entry::Stage};
use std::collections::BTreeMap;

pub type Rename = (Vec<u8>, Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Details {
    pub renames: Vec<Rename>,
    pub conflicts: Vec<Conflict>,
    pub modified: BTreeMap<Vec<u8>, (u32, gix::ObjectId)>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub path: Vec<u8>,
    pub base: bool,
    pub ours: bool,
    pub theirs: bool,
}
impl Details {
    /// Read details only for relevant status entries.
    ///
    /// # Errors
    /// Returns an error if the required index or HEAD metadata cannot be read.
    pub fn read(repo: &Repository, status: &Status) -> Result<Self, Error> {
        let mut details = Self::default();
        if status
            .entries
            .iter()
            .any(|entry| matches!(entry.index, Some(Change::Conflict | Change::Modified)))
        {
            let index = repo
                .inner
                .index_or_empty()
                .map_err(|source| Error::operation(Operation::Status, source))?;
            if !index.is_sparse() && index.link().is_none() {
                for changed in status
                    .entries
                    .iter()
                    .filter(|entry| entry.index == Some(Change::Modified))
                {
                    if let Some(entry) =
                        index.entry_by_path_and_stage(changed.path.as_bstr(), Stage::Unconflicted)
                        && matches!(
                            entry.mode,
                            gix::index::entry::Mode::FILE
                                | gix::index::entry::Mode::FILE_EXECUTABLE
                        )
                        && !entry.id.is_null()
                    {
                        details
                            .modified
                            .insert(changed.path.to_vec(), (entry.mode.bits(), entry.id));
                    }
                }
            }
            for entry in status
                .entries
                .iter()
                .filter(|entry| entry.index == Some(Change::Conflict))
            {
                let has = |stage| {
                    index
                        .entry_by_path_and_stage(entry.path.as_bstr(), stage)
                        .is_some()
                };
                details.conflicts.push(Conflict {
                    path: entry.path.to_vec(),
                    base: has(Stage::Base),
                    ours: has(Stage::Ours),
                    theirs: has(Stage::Theirs),
                });
            }
        }
        if status
            .entries
            .iter()
            .any(|entry| entry.index == Some(Change::Added))
            && status
                .entries
                .iter()
                .any(|entry| entry.index == Some(Change::Deleted))
        {
            details.renames = renames(repo, status)?;
        }
        Ok(details)
    }
}
/// Keep exact matches unambiguous. For unmatched Designer forms also compare staged blobs.
pub(super) fn renames(repo: &Repository, status: &Status) -> Result<Vec<Rename>, Error> {
    let Some(head) = repo.head()?.id() else {
        return Ok(Vec::new());
    };
    let tree = repo
        .inner
        .find_commit(head)
        .and_then(|commit| commit.tree())
        .map_err(|source| Error::operation(Operation::Status, source))?;
    let index = repo
        .inner
        .index_or_empty()
        .map_err(|source| Error::operation(Operation::Status, source))?;
    let mut removed = BTreeMap::<gix::ObjectId, Vec<Vec<u8>>>::new();
    let mut added = BTreeMap::<gix::ObjectId, Vec<Vec<u8>>>::new();
    for entry in &status.entries {
        match entry.index {
            Some(Change::Deleted) => {
                let path = gix::path::from_bstr(entry.path.as_bstr())
                    .map_err(|source| Error::operation(Operation::Status, source))?;
                if let Some(old) = tree
                    .lookup_entry_by_path(path.as_ref())
                    .map_err(|source| Error::operation(Operation::Status, source))?
                {
                    removed
                        .entry(old.object_id())
                        .or_default()
                        .push(entry.path.to_vec());
                }
            }
            Some(Change::Added) => {
                if let Some(new) = index.entry_by_path(entry.path.as_bstr()) {
                    added.entry(new.id).or_default().push(entry.path.to_vec());
                }
            }
            _ => {}
        }
    }
    let mut pairs: Vec<_> = removed
        .iter()
        .filter_map(|(id, old)| {
            let new = added.get(id)?;
            (old.len() == 1 && new.len() == 1).then(|| (old[0].clone(), new[0].clone()))
        })
        .collect();

    // An ID present on both sides is already paired or ambiguous. Keep these
    // paths out of similarity detection so it cannot reinterpret an exact move.
    let candidates = |side: &BTreeMap<_, Vec<Vec<u8>>>, other: &BTreeMap<_, Vec<Vec<u8>>>| {
        side.iter()
            .filter(|(id, _)| !other.contains_key(*id))
            .flat_map(|(_, paths)| paths)
            .filter(|path| {
                let mut parts = path.rsplit(|b| *b == b'/');
                parts
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case(b"Form.xml"))
                    && parts
                        .next()
                        .is_some_and(|dir| dir.eq_ignore_ascii_case(b"Ext"))
            })
            .cloned()
            .map(gix::bstr::BString::from)
            .collect::<Vec<_>>()
    };
    let mut paths = candidates(&removed, &added);
    let destinations = candidates(&added, &removed);
    if !paths.is_empty() && !destinations.is_empty() {
        paths.extend(destinations);
        let mut pathspec = repo
            .inner
            .pathspec(
                false,
                super::status::literal_patterns(&paths),
                false,
                &index,
                gix::worktree::stack::state::attributes::Source::IdMapping,
            )
            .map_err(|source| Error::operation(Operation::Status, source))?;
        repo.inner
            .tree_index_status(
                &tree.id,
                &index,
                Some(&mut pathspec),
                gix::status::tree_index::TrackRenames::Given(gix::diff::Rewrites::default()),
                |change, _, _| {
                    if let gix::diff::index::ChangeRef::Rewrite {
                        source_location,
                        location,
                        copy: false,
                        ..
                    } = change
                    {
                        pairs.push((source_location.to_vec(), location.to_vec()));
                    }
                    Ok(gix::diff::index::Action::Continue(()))
                },
            )
            .map_err(|source| Error::operation(Operation::Status, source))?;
    }
    Ok(pairs)
}
