//! File status relative to the repository root, without parsing Designer XML.

use std::{collections::BTreeMap, fs, io};

use gix::{
    bstr::{BStr, BString, ByteSlice},
    config::{file::includes, tree::Core},
};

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

#[derive(Clone, Copy)]
enum Comparison {
    Snapshot,
    Switch,
    Worktree { tracked_only: bool },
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

    /// A switch needs a live whole-worktree status even if the index TREE was
    /// invalidated by a previous checkout or restoration.
    pub(crate) fn switch_status(&self) -> Result<Status, Error> {
        self.status_paths_inner(&[], &self.status_config()?, Comparison::Switch, None)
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
        self.status_paths_inner(paths, effective, Comparison::Snapshot, None)
    }

    /// Check selected worktree paths without materializing the entire HEAD tree.
    pub(super) fn worktree_status_paths(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        tracked_only: bool,
    ) -> Result<Status, Error> {
        self.status_paths_inner(
            paths,
            effective,
            Comparison::Worktree { tracked_only },
            None,
        )
    }

    pub(super) fn selected_worktree_status_paths(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        index: gix::index::File,
    ) -> Result<Status, Error> {
        self.status_paths_inner(
            paths,
            effective,
            Comparison::Worktree { tracked_only: true },
            Some(index),
        )
    }

    fn status_paths_inner(
        &self,
        paths: &[BString],
        effective: &gix::config::File,
        comparison: Comparison,
        selected_index: Option<gix::index::File>,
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
        let worktree_tracked_only = match comparison {
            Comparison::Worktree { tracked_only } => Some(tracked_only),
            Comparison::Snapshot | Comparison::Switch => None,
        };
        let platform = selected_status_platform(repository, worktree_tracked_only)?;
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
                full_status_items(repository, platform, patterns, comparison)
                    .map_err(|source| Error::operation(Operation::Status, source))?
            };
        let mut paths = BTreeMap::new();
        for item in iter {
            match item.map_err(|source| Error::operation(Operation::Status, source))? {
                gix::status::Item::TreeIndex(change) => record_index(&mut paths, &change),
                gix::status::Item::IndexWorktree(change) => {
                    if let Some(attributes) = lfs_attributes.as_mut()
                        && super::lfs::is_materialized(repository, attributes, &change)
                            .map_err(|source| Error::operation(Operation::Status, source))?
                    {
                        continue;
                    }
                    record_worktree(&mut paths, &change);
                }
            }
        }
        checked_status(paths)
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
    comparison: Comparison,
) -> gix::Result<StatusItems> {
    let index = repo.index_or_empty()?;
    let platform = platform.index(index.clone().into());
    // Small or path-limited comparisons are cheaper via the ordinary iterator.
    if !patterns.is_empty()
        || index.entries().len() < 4096
        || index.is_sparse()
        || index.link().is_some()
    {
        return Ok(Box::new(platform.into_iter(patterns)?));
    }
    let head = repo.head_tree_id_or_empty()?.detach();
    // Exact snapshots need the staged paths on a mismatch. An invalidated
    // TREE commonly means there are staged edits: use the ordinary diff then.
    // This hint can only opt out. It never establishes index equality.
    if matches!(comparison, Comparison::Snapshot)
        && !index
            .tree()
            .is_some_and(|tree| tree.num_entries.is_some() && tree.id == head)
    {
        return Ok(Box::new(platform.head_tree(head).into_iter(patterns)?));
    }
    // Gitoxide starts the live tracked and untracked scan when the iterator is
    // created. Hash the same index concurrently, without writing any objects.
    // A switch also tries the proof when the TREE hint is missing.
    let worktree = platform
        .into_index_worktree_iter(Vec::<BString>::new())?
        .map(|item| item.map(gix::status::Item::IndexWorktree));
    if index_tree_id(&index, repo.object_hash()) == Some(head) {
        return Ok(Box::new(worktree));
    }
    // Preserve the ordinary staged comparison on a mismatch or an unusual
    // index. Consume the worktree scan already in progress exactly once.
    let mut staged = Vec::new();
    let mut pathspec = repo.pathspec(
        false,
        None::<&str>,
        false,
        &index,
        gix::worktree::stack::state::attributes::Source::IdMapping,
    )?;
    repo.tree_index_status(
        &head,
        &index,
        Some(&mut pathspec),
        gix::status::tree_index::TrackRenames::Disabled,
        |change, _, _| {
            staged.push(Ok(gix::status::Item::TreeIndex(change.into_owned())));
            Ok(std::ops::ControlFlow::Continue(()))
        },
    )?;
    Ok(Box::new(staged.into_iter().chain(worktree)))
}

fn index_tree_id(index: &gix::index::State, kind: gix::hash::Kind) -> Option<gix::ObjectId> {
    use gix::{
        index::entry::{Flags, Mode, Stage},
        objs::WriteTo,
    };
    let mut tree =
        gix::objs::tree::Editor::new(gix::objs::Tree::default(), &gix::objs::find::Never, kind);
    for entry in index.entries() {
        if entry.stage() != Stage::Unconflicted
            || entry
                .flags
                .intersects(Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE)
            || !matches!(
                entry.mode,
                Mode::FILE | Mode::FILE_EXECUTABLE | Mode::SYMLINK
            )
            || entry.id.is_null()
        {
            return None;
        }
        let path: &[u8] = entry.path(index).as_ref();
        tree.upsert(
            path.split(|&b| b == b'/').map(BStr::new),
            entry.mode.to_tree_entry_mode()?.kind(),
            entry.id,
        )
        .ok()?;
    }
    let mut bytes = Vec::new();
    let mut leaves = 0;
    let id = tree
        .write(|node| {
            leaves += node.entries.iter().filter(|e| !e.mode.is_tree()).count();
            bytes.clear();
            node.write_to(&mut bytes).map_err(|_| ())?;
            gix::objs::compute_hash(kind, gix::objs::Kind::Tree, &bytes).map_err(|_| ())
        })
        .ok()?;
    (leaves == index.entries().len()).then_some(id)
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
    tracked_only: Option<bool>,
) -> Result<gix::status::Platform<'_, gix::progress::Discard>, Error> {
    let platform = repository
        .status(gix::progress::Discard)
        .map_err(|source| Error::operation(Operation::Status, source))?
        .untracked_files(if tracked_only == Some(true) {
            gix::status::UntrackedFiles::None
        } else {
            gix::status::UntrackedFiles::Files
        })
        .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled)
        .index_worktree_rewrites(None)
        .dirwalk_options(|options| options.empty_patterns_match_prefix(false));
    Ok(platform)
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
