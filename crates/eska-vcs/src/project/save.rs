//! Safe project-scoped commits without exposing Git staging in the public UX.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use gix::{
    ObjectId,
    bstr::{BStr, BString, ByteSlice},
};

use super::{Project, Workspace};
use crate::vcs::{
    command::{Error as CommandError, Executor},
    repository::{CommitIndex, Error as RepositoryError, Head, Repository},
    status::{Change, PathStatus},
};

/// Result of saving one project `ChangeSet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveResult {
    pub commit: ObjectId,
    pub files: usize,
}

/// Exact read-only snapshot of files that one save would include.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavePlan {
    files: Vec<SaveFile>,
}

impl SavePlan {
    #[must_use]
    pub fn files(&self) -> &[SaveFile] {
        &self.files
    }
}

/// One scope-relative path and its staged and unstaged states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFile {
    path: BString,
    index: Option<Change>,
    worktree: Option<Change>,
}

impl SaveFile {
    #[must_use]
    pub fn path(&self) -> &BStr {
        self.path.as_bstr()
    }

    #[must_use]
    pub const fn index(&self) -> Option<Change> {
        self.index
    }

    #[must_use]
    pub const fn worktree(&self) -> Option<Change> {
        self.worktree
    }
}

/// Errors that leave the worktree unchanged and restore prior staging when possible.
#[derive(Debug)]
pub enum SaveError {
    Repository(RepositoryError),
    ProjectOutsideRepository {
        project: PathBuf,
        repository: PathBuf,
    },
    DetachedHead,
    NoChanges,
    NoStagedChanges,
    Conflicts {
        files: usize,
    },
    EmptyMessage,
    OperationInProgress,
    IndexSnapshot {
        path: PathBuf,
        source: io::Error,
    },
    Command(CommandError),
    IndexRestore {
        path: PathBuf,
        source: io::Error,
        original: Box<Self>,
    },
    CommitNotCreated,
}

/// Prepare an exact project save snapshot without changing repository state.
///
/// # Errors
/// Returns the same repository, scope, HEAD, empty-scope and conflict preflight
/// failures as [`execute`].
pub fn plan(project: &Project) -> Result<SavePlan, SaveError> {
    prepare_scope(project.root()).map(|prepared| prepared.plan)
}

/// Prepare an exact workspace save snapshot without changing repository state.
///
/// # Errors
/// Returns the same preflight failures as [`execute_workspace`].
pub fn plan_workspace(workspace: &Workspace) -> Result<SavePlan, SaveError> {
    prepare_scope(workspace.root()).map(|prepared| prepared.plan)
}

/// Preview only staged paths inside one project.
///
/// # Errors
/// Returns repository, scope, conflict or empty-index preflight errors.
pub fn plan_staged(project: &Project) -> Result<SavePlan, SaveError> {
    plan_staged_scope(project.root())
}

/// Preview only staged paths inside one workspace.
///
/// # Errors
/// Returns repository, scope, conflict or empty-index preflight errors.
pub fn plan_workspace_staged(workspace: &Workspace) -> Result<SavePlan, SaveError> {
    plan_staged_scope(workspace.root())
}

/// Commit only the selected project's staged blobs and modes.
///
/// # Errors
/// Returns preflight, index lock, index I/O or Git commit errors.
pub fn execute_staged(project: &Project, message: &str) -> Result<SaveResult, SaveError> {
    execute_staged_scope(project.root(), message)
}

/// Commit only the selected workspace's staged blobs and modes.
///
/// # Errors
/// Returns preflight, index lock, index I/O or Git commit errors.
pub fn execute_workspace_staged(
    workspace: &Workspace,
    message: &str,
) -> Result<SaveResult, SaveError> {
    execute_staged_scope(workspace.root(), message)
}

fn plan_staged_scope(root: &std::path::Path) -> Result<SavePlan, SaveError> {
    let repository = Repository::discover(root).map_err(SaveError::Repository)?;
    prepare_staged_index(root, &repository).map(|(plan, _)| plan)
}

fn prepare_staged_index(
    root: &std::path::Path,
    repository: &Repository,
) -> Result<(SavePlan, CommitIndex), SaveError> {
    ensure_scope_in_repository(root, repository)?;
    if matches!(
        repository.head().map_err(SaveError::Repository)?,
        Head::Detached { .. }
    ) {
        return Err(SaveError::DetachedHead);
    }
    if repository.has_in_progress_operation() {
        return Err(SaveError::OperationInProgress);
    }
    let (entries, state) = repository
        .scoped_staged_index(root)
        .map_err(SaveError::Repository)?;
    let conflicts = entries
        .iter()
        .filter(|entry| entry.index == Some(Change::Conflict))
        .count();
    if conflicts > 0 {
        return Err(SaveError::Conflicts { files: conflicts });
    }
    let files = entries
        .iter()
        .filter_map(|entry| save_file(repository, root, entry))
        .collect::<Vec<_>>();
    if files.is_empty() {
        return Err(SaveError::NoStagedChanges);
    }
    Ok((SavePlan { files }, state))
}

fn execute_staged_scope(root: &std::path::Path, message: &str) -> Result<SaveResult, SaveError> {
    validate_message(message)?;
    let repository = Repository::discover(root).map_err(SaveError::Repository)?;
    let index_path = repository.index_path();
    // Keep the real index immutable until Git has finished running hooks and signing.
    let _lock = repository.lock_index().map_err(SaveError::Repository)?;
    ensure_scope_in_repository(root, &repository)?;
    if matches!(
        repository.head().map_err(SaveError::Repository)?,
        Head::Detached { .. }
    ) {
        return Err(SaveError::DetachedHead);
    }
    if repository.has_in_progress_operation() {
        return Err(SaveError::OperationInProgress);
    }
    if Executor::new(root).prepared_tree_commit_supported(repository.git_dir(), message)
        && let Some(prepared) = repository
            .staged_tree(root)
            .map_err(SaveError::Repository)?
    {
        if prepared.files == 0 {
            return Err(SaveError::NoStagedChanges);
        }
        if let Some(commit) = Executor::new(root)
            .commit_prepared_tree(
                prepared.tree,
                prepared.parent,
                prepared.reference.as_bstr(),
                repository.git_dir(),
                message,
            )
            .map_err(SaveError::Command)?
        {
            return Ok(SaveResult {
                commit,
                files: prepared.files,
            });
        }
    }
    let (plan, state) = prepare_staged_index(root, &repository)?;
    let skip_refresh =
        Executor::new(root).commit_index_can_skip_worktree_refresh(repository.git_dir());
    let directory = repository.git_dir().to_owned();
    drop(repository);
    let snapshot_error = |source| SaveError::IndexSnapshot {
        path: index_path.clone(),
        source,
    };
    let mut temporary = gix::tempfile::new(
        &directory,
        gix::tempfile::ContainingDirectory::Exists,
        gix::tempfile::AutoRemove::Tempfile,
    )
    .map_err(snapshot_error)?;
    let temporary_path = temporary
        .with_mut(|output| -> io::Result<_> {
            let path = output.path().to_owned();
            state.write_snapshot(&index_path, &path, output.as_file_mut(), skip_refresh)?;
            Ok(path)
        })
        .map_err(snapshot_error)?
        .map_err(snapshot_error)?;
    let temporary = temporary.close().map_err(snapshot_error)?;
    // The real entries already match the new HEAD inside scope, so no index rewrite
    // or rollback can overwrite sibling staging or a later external index update.
    Executor::new(root)
        .commit_index(&temporary_path, message)
        .map_err(SaveError::Command)?;
    drop(temporary);
    let commit = Repository::discover(root)
        .and_then(|repository| repository.head())
        .map_err(SaveError::Repository)?
        .id()
        .ok_or(SaveError::CommitNotCreated)?;
    Ok(SaveResult {
        commit,
        files: plan.files.len(),
    })
}

impl CommitIndex {
    fn write_snapshot(
        self,
        index_path: &Path,
        snapshot_path: &Path,
        output: &mut fs::File,
        skip_refresh: bool,
    ) -> io::Result<()> {
        match self {
            Self::CopyCurrent(Some(index)) if skip_refresh => {
                // The repository was dropped before writing, so its shared
                // snapshot can transfer ownership without cloning all entries.
                let (state, _) = index.into_owned_or_cloned().into_parts();
                Self::Scoped(Box::new(state)).write_snapshot(
                    index_path,
                    snapshot_path,
                    output,
                    true,
                )
            }
            Self::CopyCurrent(_) => {
                let mut source = fs::File::open(index_path)?;
                io::copy(&mut source, output)?;
                // Keep Git's timestamp boundary for racy-clean worktree entries.
                output.set_modified(source.metadata()?.modified()?)
            }
            Self::Scoped(mut state) => {
                if skip_refresh {
                    // This index is disposable and commits only already selected
                    // blobs. A full export may have replaced every worktree file;
                    // rehashing those files cannot change the intended commit.
                    // Hooks retain the original flags through compatibility mode.
                    for entry in state.entries_mut() {
                        entry.flags.insert(
                            gix::index::entry::Flags::ASSUME_VALID
                                | gix::index::entry::Flags::EXTENDED
                                | gix::index::entry::Flags::SKIP_WORKTREE,
                        );
                    }
                }
                let mut writer = io::BufWriter::new(output);
                // copy_metadata_from has already invalidated the affected cache entries.
                let options = gix::index::write::Options {
                    extensions: gix::index::write::Extensions::AllUnconditionally,
                    ..Default::default()
                };
                gix::index::File::from_state(*state, snapshot_path)
                    .write_to(&mut writer, options)
                    .map_err(io::Error::other)?;
                writer.flush()
            }
        }
    }
}

/// Validate a supplied commit message before preparing or executing a save.
///
/// # Errors
/// Returns [`SaveError::EmptyMessage`] when the message contains only whitespace.
pub fn validate_message(message: &str) -> Result<(), SaveError> {
    if message.trim().is_empty() {
        Err(SaveError::EmptyMessage)
    } else {
        Ok(())
    }
}

/// Save every current change below the project root in one commit.
///
/// Existing staged changes outside the project are excluded and preserved. If staging or commit
/// creation fails, the original index is restored byte-for-byte. Concurrent index mutation and
/// abrupt process termination are outside this rollback guarantee.
///
/// # Errors
/// Returns a structured error for invalid repository state, conflicts, empty changes, index I/O
/// or a failed Git staging/commit operation.
pub fn execute(project: &Project, message: Option<&str>) -> Result<SaveResult, SaveError> {
    execute_scope(project.root(), SaveMessage::Explicit(message))
}

/// Save every current project change after opening Git's editor with a generated draft.
///
/// # Errors
/// Returns the same structured preflight, staging, editor, commit and rollback failures as
/// [`execute`]. An empty generated draft is rejected before repository mutation.
pub fn execute_with_draft(project: &Project, draft: &str) -> Result<SaveResult, SaveError> {
    execute_scope(project.root(), SaveMessage::Draft(draft))
}

/// Save every current change inside a workspace while preserving repository siblings.
///
/// # Errors
/// Returns the same structured preflight, staging, commit and rollback failures as [`execute`].
pub fn execute_workspace(
    workspace: &Workspace,
    message: Option<&str>,
) -> Result<SaveResult, SaveError> {
    execute_scope(workspace.root(), SaveMessage::Explicit(message))
}

/// Save every current workspace change after opening Git's editor with a generated draft.
///
/// # Errors
/// Returns the same structured failures as [`execute_workspace`].
pub fn execute_workspace_with_draft(
    workspace: &Workspace,
    draft: &str,
) -> Result<SaveResult, SaveError> {
    execute_scope(workspace.root(), SaveMessage::Draft(draft))
}

#[derive(Clone, Copy)]
enum SaveMessage<'a> {
    Explicit(Option<&'a str>),
    Draft(&'a str),
}

impl SaveMessage<'_> {
    /// Return whether the selected message source is empty before invoking Git.
    fn is_empty(&self) -> bool {
        match self {
            Self::Explicit(None) => false,
            Self::Explicit(Some(message)) | Self::Draft(message) => {
                validate_message(message).is_err()
            }
        }
    }
}

/// Execute the shared project-scoped staging, commit and rollback transaction.
fn execute_scope(
    root: &std::path::Path,
    message: SaveMessage<'_>,
) -> Result<SaveResult, SaveError> {
    if message.is_empty() {
        return Err(SaveError::EmptyMessage);
    }

    let PreparedSave { repository, plan } = prepare_scope(root)?;
    let files = plan.files.len();

    let snapshot = IndexSnapshot::capture(repository.index_path())?;
    let executor = Executor::new(root);
    if let Err(error) = executor.stage_all().map_err(SaveError::Command) {
        return snapshot.restore_after(error);
    }
    let commit = match message {
        SaveMessage::Explicit(message) => executor.commit_only(message),
        SaveMessage::Draft(draft) => executor.commit_only_with_draft(draft),
    };
    if let Err(error) = commit.map_err(SaveError::Command) {
        return snapshot.restore_after(error);
    }

    let repository = Repository::discover(root).map_err(SaveError::Repository)?;
    let commit = repository
        .head()
        .map_err(SaveError::Repository)?
        .id()
        .ok_or(SaveError::CommitNotCreated)?;
    Ok(SaveResult { commit, files })
}

struct PreparedSave {
    repository: Repository,
    plan: SavePlan,
}

/// Read and validate every repository input that determines the save scope.
fn prepare_scope(root: &std::path::Path) -> Result<PreparedSave, SaveError> {
    let repository = Repository::discover(root).map_err(SaveError::Repository)?;
    ensure_scope_in_repository(root, &repository)?;
    if matches!(
        repository.head().map_err(SaveError::Repository)?,
        Head::Detached { .. }
    ) {
        return Err(SaveError::DetachedHead);
    }

    let status = repository.status().map_err(SaveError::Repository)?;
    let files = status
        .entries
        .iter()
        .filter_map(|entry| save_file(&repository, root, entry))
        .collect::<Vec<_>>();
    if files.is_empty() {
        return Err(SaveError::NoChanges);
    }
    let conflicts = files
        .iter()
        .filter(|file| {
            file.index == Some(Change::Conflict) || file.worktree == Some(Change::Conflict)
        })
        .count();
    if conflicts > 0 {
        return Err(SaveError::Conflicts { files: conflicts });
    }

    Ok(PreparedSave {
        repository,
        plan: SavePlan { files },
    })
}

fn ensure_scope_in_repository(
    root: &std::path::Path,
    repository: &Repository,
) -> Result<(), SaveError> {
    if root.starts_with(repository.work_dir()) {
        Ok(())
    } else {
        Err(SaveError::ProjectOutsideRepository {
            project: root.to_owned(),
            repository: repository.work_dir().to_owned(),
        })
    }
}

fn save_file(
    repository: &Repository,
    root: &std::path::Path,
    entry: &PathStatus,
) -> Option<SaveFile> {
    let absolute = repository
        .work_dir()
        .join(gix::path::from_bstr(entry.path.as_bstr()).ok()?);
    let relative = absolute.strip_prefix(root).ok()?;
    let path =
        gix::path::to_unix_separators_on_windows(gix::path::into_bstr(relative).ok()?).into_owned();
    Some(SaveFile {
        path,
        index: entry.index,
        worktree: entry.worktree,
    })
}

struct IndexSnapshot {
    path: PathBuf,
    contents: Option<Vec<u8>>,
}

impl IndexSnapshot {
    fn capture(path: PathBuf) -> Result<Self, SaveError> {
        let contents = match fs::read(&path) {
            Ok(contents) => Some(contents),
            Err(source) if source.kind() == io::ErrorKind::NotFound => None,
            Err(source) => return Err(SaveError::IndexSnapshot { path, source }),
        };
        Ok(Self { path, contents })
    }

    fn restore_after<T>(self, original: SaveError) -> Result<T, SaveError> {
        match self.restore() {
            Ok(()) => Err(original),
            Err(source) => Err(SaveError::IndexRestore {
                path: self.path,
                source,
                original: Box::new(original),
            }),
        }
    }

    fn restore(&self) -> Result<(), io::Error> {
        self.contents.as_ref().map_or_else(
            || match fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            },
            |contents| fs::write(&self.path, contents),
        )
    }
}
