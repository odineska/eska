//! File status relative to the repository root, without parsing Designer XML.

use std::{collections::BTreeMap, fs, io};

use gix::{
    bstr::{BStr, BString, ByteSlice},
    config::{file::includes, tree::Core},
};

mod index_tree;
mod parallel_walk;

use super::repository::{Error, Operation, Repository};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    TypeChanged,
    Untracked,
    IntentToAdd,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathStatus {
    /// Git-relative byte path with `/` separators, without lossy UTF-8 conversion.
    pub path: BString,
    /// HEAD-to-index change. Unmerged entries are always `Conflict` here.
    pub index: Option<Change>,
    /// Index-to-worktree change, including untracked and intent-to-add entries.
    pub worktree: Option<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// One entry per changed path, sorted by byte path. Ignored files are excluded.
    pub entries: Vec<PathStatus>,
}

/// Blob snapshots used to refine a changed metadata XML file without invoking Git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVersions {
    pub head: Option<Vec<u8>>,
    pub index: Option<Vec<u8>>,
    pub worktree: Option<Vec<u8>>,
}

impl Status {
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        !self.entries.is_empty()
    }

    /// All changed paths, including both endpoints of moves, without scanning again.
    pub fn changed_paths(&self) -> impl Iterator<Item = &BStr> {
        self.entries.iter().map(|entry| entry.path.as_ref())
    }
}

impl Repository {
    /// Compare HEAD, index and worktree; list individual untracked files across the repository.
    /// Renames are represented as deletion/addition pairs, avoiding similarity scans.
    /// Stat refresh suggestions are discarded, so this operation never writes the index.
    /// Repository-local ignore rules and attributes are handled by `gix`.
    ///
    /// # Errors
    /// Returns an index preflight error or `Operation::Status` for unreadable data or unrepresentable paths.
    pub fn status(&self) -> Result<Status, Error> {
        self.status_paths(&[], &self.status_config()?)
    }

    /// Whole-root status for checkout: a partial directory listing cannot authorize a mutation.
    pub(crate) fn switch_status(&self) -> Result<Status, Error> {
        self.status_paths_inner(&[], &self.status_config()?, None, None, true)
    }

    pub(super) fn status_config(&self) -> Result<gix::config::File, Error> {
        effective_git_config(&self.inner)
            .map_err(|source| Error::operation(Operation::Status, source))
    }

    pub(super) fn status_paths(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
    ) -> Result<Status, Error> {
        self.status_paths_inner(paths, effective, None, None, false)
    }

    /// Check selected worktree paths without materializing the entire HEAD tree.
    pub(super) fn worktree_status_paths(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        tracked_only: bool,
    ) -> Result<Status, Error> {
        self.status_paths_inner(paths, effective, Some(tracked_only), None, false)
    }

    pub(super) fn selected_worktree_status_paths(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        index: gix::index::File,
    ) -> Result<Status, Error> {
        self.status_paths_inner(paths, effective, Some(true), Some(index), false)
    }

    fn status_paths_inner(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        worktree_tracked_only: Option<bool>,
        selected_index: Option<gix::index::File>,
        strict_walk: bool,
    ) -> Result<Status, Error> {
        self.check_index_size()?;
        let patterns = literal_patterns(paths);
        let autocrlf = effective
            .string_implicit(Core::AUTO_CRLF)
            .map(|value| value.unwrap_or_else(|| "true".into()));
        let mut configured;
        let repository = if let Some(value) = autocrlf.as_ref()
            && self
                .inner
                .config_snapshot()
                .string(Core::AUTO_CRLF)
                .as_ref()
                != Some(value)
        {
            configured = self.inner.clone();
            let mut config = configured.config_snapshot_mut();
            config
                .set_value(&Core::AUTO_CRLF, value)
                .and_then(|_| config.commit())
                .map_err(|source| Error::operation(Operation::Status, source))?
        } else {
            &self.inner
        };
        let mut attributes_repository;
        let mut lfs_attributes = if super::lfs::standard_driver(effective) {
            let attributes_source = if let Some(value) = effective.string(Core::ATTRIBUTES_FILE) {
                attributes_repository = repository.clone();
                let mut config = attributes_repository.config_snapshot_mut();
                config
                    .set_value(&Core::ATTRIBUTES_FILE, value.as_bstr())
                    .and_then(|_| config.commit())
                    .map_err(|source| Error::operation(Operation::Status, source))?;
                &attributes_repository
            } else {
                repository
            };
            let index = if let Some(index) = selected_index.as_ref() {
                gix::worktree::IndexPersistedOrInMemory::InMemory(index.clone())
            } else {
                repository
                    .index_or_empty()
                    .map_err(|source| Error::operation(Operation::Status, source))?
                    .into()
            };
            Some(
                attributes_source
                    .attributes_only(
                        &index,
                        gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
                    )
                    .map_err(|source| Error::operation(Operation::Status, source))?,
            )
        } else {
            None
        };
        let walk = if worktree_tracked_only == Some(true) {
            None
        } else {
            Some(
                untracked_options(repository, strict_walk)
                    .map_err(|error| Error::operation(Operation::Status, error))?,
            )
        };
        let platform = selected_status_platform(repository, walk)?;
        let mut result = BTreeMap::new();
        let iter: Box<dyn Iterator<Item = gix::Result<gix::status::Item>> + '_> =
            if let Some(index) = selected_index {
                Box::new(
                    super::scm_stage::selected_changes(repository, &index, patterns)
                        .map_err(|source| Error::operation(Operation::Status, source))?
                        .into_iter()
                        .map(Ok),
                )
            } else if worktree_tracked_only.is_some() {
                Box::new(
                    platform
                        .into_index_worktree_iter(patterns)
                        .map_err(|source| Error::operation(Operation::Status, source))?
                        .map(|item| item.map(gix::status::Item::IndexWorktree)),
                )
            } else {
                full_status_items(repository, platform, patterns, &mut result, walk)
                    .map_err(|source| Error::operation(Operation::Status, source))?
            };
        for item in iter {
            match item.map_err(|source| Error::operation(Operation::Status, source))? {
                gix::status::Item::TreeIndex(change) => record_index(&mut result, &change),
                gix::status::Item::IndexWorktree(change) => {
                    if let Some(attributes) = lfs_attributes.as_mut()
                        && super::lfs::is_materialized(repository, attributes, &change)
                            .map_err(|source| Error::operation(Operation::Status, source))?
                    {
                        continue;
                    }
                    record_worktree(&mut result, &change);
                }
            }
        }
        checked_status(result)
    }

    pub(super) fn check_index_size(&self) -> Result<(), Error> {
        let path = self.inner.index_path();
        match fs::metadata(&path) {
            // Reject files too short to contain an index header and object-hash checksum.
            // Normal Git updates use rename; concurrent in-place corruption is outside the
            // snapshot guarantees of gix.
            Ok(metadata)
                if metadata.len() < 12 + self.inner.object_hash().len_in_bytes() as u64 =>
            {
                Err(Error::InvalidIndex { path })
            }
            Ok(_) => Ok(()),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(Error::Io { path, source }),
        }
    }
}

type StatusItems = Box<dyn Iterator<Item = gix::Result<gix::status::Item>>>;

/// For a large unfiltered status, avoid expanding HEAD into a second complete index
/// when its tree can be proved identical from the current index entries.
fn full_status_items(
    repo: &gix::Repository,
    platform: gix::status::Platform<'_, gix::progress::Discard>,
    patterns: Vec<BString>,
    paths: &mut BTreeMap<BString, PathStatus>,
    walk: Option<gix::dirwalk::Options>,
) -> gix::Result<StatusItems> {
    let index = repo.index_or_empty()?;
    if index.is_sparse() {
        return sparse_items(repo, platform, &index, patterns);
    }
    let platform = platform.index(index.clone().into());
    // Small or path-limited comparisons are cheaper via the ordinary iterator.
    if !patterns.is_empty() || index.entries().len() < 4096 || index.link().is_some() {
        return Ok(Box::new(platform.into_iter(patterns)?));
    }
    let workers = parallel_walk::workers(index.entries().len());
    if let Some(options) = walk.filter(|_| workers > 1) {
        return parallel_walk::with_untracked(repo, &index, workers, options, || {
            compare_large_index(
                repo,
                platform.untracked_files(gix::status::UntrackedFiles::None),
                &index,
                paths,
            )
        });
    }
    compare_large_index(repo, platform, &index, paths)
}

/// Gitoxide's tree/index comparison needs leaf entries. Expand only the captured
/// index in memory, using the staged directory IDs (which can differ from HEAD).
fn sparse_items(
    repo: &gix::Repository,
    platform: gix::status::Platform<'_, gix::progress::Discard>,
    index: &gix::index::State,
    patterns: Vec<BString>,
) -> gix::Result<StatusItems> {
    use gix::index::entry::{Flags, Stat};
    let mut skipped = std::collections::HashSet::<BString>::new();
    let mut result = gix::index::State::new(repo.object_hash());
    result.set_timestamp(index.timestamp());
    for entry in index.entries() {
        let path = entry.path(index);
        if !entry.mode.is_sparse() {
            let mut flags = entry.flags;
            if flags.contains(Flags::SKIP_WORKTREE) {
                skipped.insert(path.into());
                flags.remove(Flags::SKIP_WORKTREE);
            }
            result.dangerously_push_entry(entry.stat, entry.id, flags, entry.mode, path);
            continue;
        }
        let subtree = repo.index_from_tree(&entry.id)?;
        let mut name = path.to_vec();
        if !name.ends_with(b"/") {
            name.push(b'/');
        }
        let prefix = name.len();
        for leaf in subtree.entries() {
            name.truncate(prefix);
            name.extend_from_slice(leaf.path(&subtree));
            skipped.insert(name.as_bstr().into());
            result.dangerously_push_entry(
                Stat::default(),
                leaf.id,
                Flags::empty(),
                leaf.mode,
                name.as_bstr(),
            );
        }
    }
    result.sort_entries();
    result.verify_entries().map_err(gix::Error::from_error)?;
    let expanded = gix::index::File::from_state(result, repo.index_path());
    // A user can materialize a file or an untracked directory outside the cone.
    // Walk these paths normally; only an absent formerly skipped leaf is expected.
    let iter = platform
        .index(gix::worktree::IndexPersistedOrInMemory::InMemory(expanded))
        .into_iter(patterns)?;
    Ok(Box::new(iter.filter(move |item| !matches!(item,Ok(gix::status::Item::IndexWorktree(change)) if change.summary()==Some(gix::status::index_worktree::iter::Summary::Removed) && skipped.contains(change.rela_path())))))
}

fn compare_large_index(
    repo: &gix::Repository,
    platform: gix::status::Platform<'_, gix::progress::Discard>,
    index: &gix::index::State,
    paths: &mut BTreeMap<BString, PathStatus>,
) -> gix::Result<StatusItems> {
    let head = repo.head_tree_id_or_empty()?.detach();
    // The same captured index is used throughout. The TREE extension may be
    // stale even when its root ID matches HEAD.
    let kind = repo.object_hash();
    let Some(staged) = index_tree::compare(index, kind, head) else {
        return Ok(Box::new(
            platform.head_tree(head).into_iter(Vec::<BString>::new())?,
        ));
    };
    let worktree = platform
        .into_index_worktree_iter(Vec::<BString>::new())?
        .map(|item| item.map(gix::status::Item::IndexWorktree));
    if let index_tree::Comparison::Different { id, memory } = staged {
        // The overlay is private to this call. Only trees on differing paths
        // are read by the diff; neither tree nor blob objects are written.
        let mut overlay = repo.clone();
        overlay.objects.set_object_memory(memory);
        let old = overlay.find_tree(head)?;
        let new = overlay.find_tree(id)?;
        let mut recorder = gix::diff::tree::Recorder::default();
        gix::diff::tree(
            gix::objs::TreeRefIter::from_bytes(&old.data, kind),
            gix::objs::TreeRefIter::from_bytes(&new.data, kind),
            gix::diff::tree::State::default(),
            &overlay.objects,
            &mut recorder,
        )
        .map_err(gix::Error::from_error)?;
        for record in recorder.records {
            use gix::diff::tree::recorder::Change as TreeChange;
            let (path, change) = match record {
                TreeChange::Addition {
                    path, entry_mode, ..
                } if !entry_mode.is_tree() => (path, Change::Added),
                TreeChange::Deletion {
                    path, entry_mode, ..
                } if !entry_mode.is_tree() => (path, Change::Deleted),
                TreeChange::Modification {
                    path,
                    previous_entry_mode,
                    entry_mode,
                    ..
                } if !entry_mode.is_tree() && !previous_entry_mode.is_tree() => {
                    let kind = if entry_mode == previous_entry_mode
                        || (entry_mode.is_blob() && previous_entry_mode.is_blob())
                    {
                        Change::Modified
                    } else {
                        Change::TypeChanged
                    };
                    (path, kind)
                }
                _ => continue,
            };
            entry(paths, path.as_bstr()).index = Some(change);
        }
    }
    Ok(Box::new(worktree))
}

fn checked_status(paths: BTreeMap<BString, PathStatus>) -> Result<Status, Error> {
    for entry in paths.values() {
        gix::path::from_bstr(entry.path.as_bstr())
            .map_err(|source| Error::operation(Operation::Status, source))?;
    }
    Ok(Status {
        entries: paths.into_values().collect(),
    })
}

fn selected_status_platform(
    repository: &gix::Repository,
    walk: Option<gix::dirwalk::Options>,
) -> Result<gix::status::Platform<'_, gix::progress::Discard>, Error> {
    let platform = repository
        .status(gix::progress::Discard)
        .map_err(|source| Error::operation(Operation::Status, source))?
        .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled)
        .index_worktree_rewrites(None)
        .index_worktree_options_mut(|options| options.dirwalk_options = walk);
    Ok(platform)
}

fn untracked_options(repo: &gix::Repository, strict: bool) -> gix::Result<gix::dirwalk::Options> {
    // This only configures a read-only walk. The default inventory counts and skips
    // read_dir errors; checkout requires it to return the error to the caller.
    let mode = strict
        .then_some(gix::dir::walk::ForDeletionMode::IgnoredDirectoriesCanHideNestedRepositories);
    Ok(repo
        .dirwalk_options()?
        .for_deletion(mode)
        .emit_untracked(gix::dir::walk::EmissionMode::Matching)
        .empty_patterns_match_prefix(false))
}

pub(super) fn literal_patterns(paths: &[BString]) -> Vec<BString> {
    paths
        .iter()
        .map(|path| {
            let mut pattern = BString::from(":(top,literal)");
            pattern.extend_from_slice(path);
            pattern
        })
        .collect()
}

/// Resolve Git's file scopes and includes for the worktree being compared.
/// Consumers apply only the settings needed for their specific operation.
pub(super) fn effective_git_config(repository: &gix::Repository) -> gix::Result<gix::config::File> {
    let mut options = gix::open::Options::default();
    options.permissions.config.git_binary = true;
    options.permissions.config.env = false;
    options.permissions.config.includes = false;
    let mut config = gix::config(None, &options)?;
    config.append(repository.config_snapshot().plumbing().clone())?;

    // Resolve conditional includes after all file scopes are present, with the
    // actual linked worktree, branch and remote URLs available to Gitoxide.
    let branch = repository.head_name()?;
    let home = gix::path::env::home_dir();
    let install_dir = repository.install_dir().ok();
    config.resolve_includes(gix::config::file::init::Options {
        includes: includes::Options::follow(
            gix::config::path::interpolate::Context {
                home_dir: home.as_deref(),
                git_install_dir: install_dir.as_deref(),
                home_for_user: Some(gix::config::path::interpolate::home_for_user),
            },
            includes::conditional::Context {
                git_dir: Some(repository.git_dir()),
                branch_name: branch.as_ref().map(AsRef::as_ref),
            },
        ),
        ..Default::default()
    })?;
    Ok(config)
}

fn entry<'a>(paths: &'a mut BTreeMap<BString, PathStatus>, path: &BStr) -> &'a mut PathStatus {
    paths.entry(path.to_owned()).or_insert_with(|| PathStatus {
        path: path.to_owned(),
        index: None,
        worktree: None,
    })
}

pub(super) fn record_index(
    paths: &mut BTreeMap<BString, PathStatus>,
    change: &gix::diff::index::Change,
) {
    use gix::diff::index::Change as GitChange;
    let kind = match change {
        GitChange::Addition { .. } => Change::Added,
        GitChange::Deletion { .. } => Change::Deleted,
        GitChange::Modification {
            previous_entry_mode,
            entry_mode,
            ..
        } => {
            // The executable bit is a modification, not a file type change.
            if (*previous_entry_mode == gix::index::entry::Mode::SYMLINK)
                != (*entry_mode == gix::index::entry::Mode::SYMLINK)
                || previous_entry_mode.is_submodule() != entry_mode.is_submodule()
            {
                Change::TypeChanged
            } else {
                Change::Modified
            }
        }
        GitChange::Rewrite {
            source_location,
            copy,
            ..
        } => {
            if !copy {
                entry(paths, source_location).index = Some(Change::Deleted);
            }
            Change::Added
        }
    };
    let value = entry(paths, change.location());
    if value.index != Some(Change::Conflict) {
        value.index = Some(kind);
    }
}

fn record_worktree(
    paths: &mut BTreeMap<BString, PathStatus>,
    change: &gix::status::index_worktree::Item,
) {
    use gix::status::index_worktree::{Item, iter::Summary};
    let Some(summary) = change.summary() else {
        return;
    };
    if let Item::Rewrite {
        source,
        copy: false,
        ..
    } = change
    {
        entry(paths, source.rela_path()).worktree = Some(Change::Deleted);
    }
    let value = entry(paths, change.rela_path());
    let kind = match summary {
        Summary::Added | Summary::Renamed | Summary::Copied => Change::Untracked,
        Summary::Removed => Change::Deleted,
        Summary::Modified => Change::Modified,
        Summary::TypeChange => Change::TypeChanged,
        Summary::IntentToAdd => Change::IntentToAdd,
        Summary::Conflict => {
            value.index = Some(Change::Conflict);
            return;
        }
    };
    value.worktree = Some(kind);
}
