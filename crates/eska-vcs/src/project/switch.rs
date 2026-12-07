//! Repository-wide literal branch switching with a live clean-worktree check.

use super::{Project, discovery::DiscoveryContext};
use crate::vcs::{
    command::{Error as CommandError, Executor},
    repository::{Error as RepositoryError, Head, ReferenceTarget, Repository},
    shelves::{self, Session, Shelf},
    workflow::{PolicyError, WorkflowSettings},
};
use gix::bstr::ByteSlice;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchTarget<'a> {
    Branch(&'a str),
    Base,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchResult {
    pub branch: String,
    /// Commit observed on the requested branch after the live clean-worktree check.
    pub verified_commit: Option<gix::ObjectId>,
    pub saved: Option<Shelf>,
    pub restored: Option<Shelf>,
    pub dry_run: bool,
}

#[derive(Debug)]
pub enum SwitchError {
    WorkflowNotConfigured,
    InvalidBranch,
    Policy(PolicyError),
    Repository(RepositoryError),
    ProjectOutsideRepository {
        project: PathBuf,
        repository: PathBuf,
    },
    BranchMissing {
        branch: String,
    },
    BaseBranchMissing {
        branch: String,
    },
    TargetCheckedOut {
        branch: String,
    },
    Shelf(shelves::Error),
    Dirty,
    SourceChanged,
    NeedsReview,
    Command(CommandError),
    CommandAfterSwitch {
        head: Head,
        error: CommandError,
    },
}

/// Activate an existing local/base branch from a clean working tree.
///
/// # Errors
/// Rejects invalid policy, dirty or unsupported worktrees before switching.
pub fn execute(project: &Project, target: SwitchTarget<'_>) -> Result<SwitchResult, SwitchError> {
    execute_scope(
        project.root(),
        project.configuration().workflow_settings(),
        target,
        false,
    )
}

/// Execute or preview a repository-wide switch using the validated workspace policy.
///
/// # Errors
/// Returns structured policy, preflight and repository errors without locale-dependent text.
pub fn execute_context(
    context: &DiscoveryContext,
    target: SwitchTarget<'_>,
    dry_run: bool,
) -> Result<SwitchResult, SwitchError> {
    let (root, settings) = match context {
        DiscoveryContext::Standalone(project) => {
            (project.root(), project.configuration().workflow_settings())
        }
        DiscoveryContext::Workspace { workspace, .. } => {
            (workspace.root(), workspace.workflow_settings())
        }
    };
    execute_scope(root, settings, target, dry_run)
}

/// Switch to an exact existing local branch without requiring a project manifest.
///
/// # Errors
/// Rejects invalid local references and unsafe repository states.
pub fn execute_branch(
    root: &Path,
    branch: &str,
    dry_run: bool,
) -> Result<SwitchResult, SwitchError> {
    execute_scope(root, None, SwitchTarget::Branch(branch), dry_run)
}

/// Resolve the requested branch before acquiring a mutation lock.
fn execute_scope(
    root: &Path,
    settings: Option<&WorkflowSettings>,
    target: SwitchTarget<'_>,
    dry_run: bool,
) -> Result<SwitchResult, SwitchError> {
    let branch = match target {
        SwitchTarget::Branch(branch) => {
            let reference = format!("refs/heads/{branch}");
            if branch.is_empty()
                || branch.starts_with('-')
                || branch == "@"
                || gix::validate::reference::branch_name(reference.as_bytes().as_bstr()).is_err()
            {
                return Err(SwitchError::InvalidBranch);
            }
            branch.to_owned()
        }
        SwitchTarget::Base => settings
            .ok_or(SwitchError::WorkflowNotConfigured)?
            .resolve(None)
            .map_err(SwitchError::Policy)?
            .base_branch()
            .to_owned(),
    };
    let repository = Repository::discover(root).map_err(SwitchError::Repository)?;
    if matches!(target, SwitchTarget::Base) && !root.starts_with(repository.work_dir()) {
        return Err(SwitchError::ProjectOutsideRepository {
            project: root.to_owned(),
            repository: repository.work_dir().to_owned(),
        });
    }
    let target_ref = format!("refs/heads/{branch}");
    let exists = repository
        .references()
        .map_err(SwitchError::Repository)?
        .into_iter()
        .any(|r| {
            r.name.as_bstr() == target_ref.as_bytes()
                && matches!(r.target, ReferenceTarget::Object(_))
        });
    if !exists {
        return Err(if matches!(target, SwitchTarget::Base) {
            SwitchError::BaseBranchMissing { branch }
        } else {
            SwitchError::BranchMissing { branch }
        });
    }
    let current = repository.head().map_err(SwitchError::Repository)?;
    let same = matches!(&current, Head::Attached {reference,..} if reference.as_bstr() == target_ref.as_bytes());
    if !same
        && repository
            .reference_is_checked_out(&target_ref)
            .map_err(SwitchError::Repository)?
    {
        return Err(SwitchError::TargetCheckedOut { branch });
    }
    let verified_commit = checked_switch(
        &repository,
        &current,
        &target_ref,
        Some(&target_ref),
        dry_run || same,
        || Executor::new(repository.work_dir()).switch_existing_branch(&branch),
    )?;
    Ok(SwitchResult {
        branch,
        verified_commit,
        saved: None,
        restored: None,
        dry_run,
    })
}

/// Guard both the public literal branch command and every SCM selection.
fn checked_switch(
    repo: &Repository,
    source: &Head,
    target: &str,
    expected_ref: Option<&str>,
    preview: bool,
    switch: impl FnOnce() -> Result<(), CommandError>,
) -> Result<Option<gix::ObjectId>, SwitchError> {
    // Coordinate with explicit shelve/unshelve and finish without reading or changing a shelf.
    let _session = if preview {
        None
    } else {
        Some(Session::acquire(repo).map_err(SwitchError::Shelf)?)
    };
    let check_state = || {
        if repo.has_in_progress_operation() {
            return Err(SwitchError::Shelf(shelves::Error::InProgress));
        }
        if repo.index_path().with_extension("lock").exists() {
            return Err(SwitchError::Shelf(shelves::Error::Locked));
        }
        Ok(())
    };
    check_state()?;
    let resolve = || {
        if target == "HEAD" {
            Ok(repo.head().map_err(SwitchError::Repository)?.id())
        } else {
            repo.resolve_commit(target)
                .map(|c| Some(c.id))
                .map_err(SwitchError::Repository)
        }
    };
    let id = resolve()?;
    let index = shelves::switch_index_digest(repo, true).map_err(SwitchError::Shelf)?;
    if repo
        .switch_status()
        .map_err(SwitchError::Repository)?
        .is_dirty()
    {
        return Err(SwitchError::Dirty);
    }
    check_state()?;
    if repo.head().map_err(SwitchError::Repository)? != *source
        || resolve()? != id
        || shelves::switch_index_digest(repo, false).map_err(SwitchError::Shelf)? != index
    {
        return Err(SwitchError::SourceChanged);
    }
    if preview {
        return Ok(None);
    }
    let outcome = switch();
    let live = Repository::discover(repo.work_dir()).map_err(|_| SwitchError::NeedsReview)?;
    let head = live.head().map_err(|_| SwitchError::NeedsReview)?;
    if let Err(error) = outcome {
        return Err(if head == *source {
            SwitchError::Command(error)
        } else {
            SwitchError::CommandAfterSwitch { head, error }
        });
    }
    let reference = match &head {
        Head::Attached { reference, .. } | Head::Unborn { reference } => Some(reference.as_slice()),
        Head::Detached { .. } => None,
    };
    if head.id() != id
        || reference != expected_ref.map(str::as_bytes)
        || live
            .switch_status()
            .map_err(|_| SwitchError::NeedsReview)?
            .is_dirty()
        || live.head().map_err(|_| SwitchError::NeedsReview)? != head
    {
        return Err(SwitchError::NeedsReview);
    }
    Ok(head.id())
}

pub(crate) fn execute_selection(
    repo: &Repository,
    kind: crate::vcs::scm_branches::Kind,
    name: &str,
    target: &str,
    branch: Option<&str>,
    detached: bool,
) -> Result<(), SwitchError> {
    use crate::vcs::scm_branches::Kind;
    let source = repo.head().map_err(SwitchError::Repository)?;
    let attached = match (branch, detached, kind) {
        (Some(name), _, _) => Some(name),
        (None, false, Kind::Remote) => name.split_once('/').map(|(_, local)| local),
        _ => None,
    };
    let expected = attached.map(|s| format!("refs/heads/{s}"));
    checked_switch(repo, &source, target, expected.as_deref(), false, || {
        Executor::new(repo.work_dir()).scm_switch(kind, name, target, branch, detached)
    })
    .map(|_| ())
}
