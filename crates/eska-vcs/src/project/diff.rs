//! Locale-independent file changes scoped to one project inside a Git worktree.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use gix::ObjectId;
use gix::bstr::{BString, ByteSlice};

use super::{
    Project, ProjectName, Workspace, WorkspaceMember,
    metadata::{self, MetadataPath},
};
use crate::vcs::{
    repository::{Error as RepositoryError, Repository},
    status::Change,
};

use crate::vcs::{diff::TreeChange, status::PathStatus};

use crate::vcs::diff::ResolvedCommit;

/// File-level project diff. Object-aware details can be added without changing the command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectDiff {
    pub files: Vec<FileChange>,
    pub display: Vec<DisplayChange>,
}

/// Current changes grouped by selected workspace member and optional workspace-owned files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkspaceDiff {
    pub projects: Vec<WorkspaceProjectDiff>,
    pub workspace_files: Option<ProjectDiff>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceProjectDiff {
    pub name: ProjectName,
    pub diff: ProjectDiff,
}

/// Human-facing target that is either a logical metadata object or an unchanged file path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DisplayTarget {
    Metadata(MetadataPath),
    File(BString),
}

/// Aggregated state for one human-facing target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayChange {
    pub target: DisplayTarget,
    pub index: Option<Change>,
    pub worktree: Option<Change>,
}

/// One changed path relative to the project root, retaining both Git comparison stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: BString,
    pub index: Option<Change>,
    pub worktree: Option<Change>,
}

/// Requested and resolved endpoints of one committed revision comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionComparison {
    pub from_revision: String,
    pub to_revision: String,
    pub from_commit: ObjectId,
    pub to_commit: ObjectId,
    pub merge_base_commit: Option<ObjectId>,
}

/// File-level revision diff with a separate contract from workspace stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionProjectDiff {
    pub comparison: RevisionComparison,
    pub files: Vec<RevisionFileChange>,
    pub display: Vec<RevisionDisplayChange>,
}

/// Committed changes grouped by selected workspace member and optional workspace-owned files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRevisionDiff {
    pub comparison: RevisionComparison,
    pub projects: Vec<WorkspaceRevisionProjectDiff>,
    pub workspace_files: Option<RevisionProjectDiff>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRevisionProjectDiff {
    pub name: ProjectName,
    pub diff: RevisionProjectDiff,
}

/// One changed path between two committed trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionFileChange {
    pub path: BString,
    pub change: Change,
}

/// Aggregated state for one logical target between two committed trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionDisplayChange {
    pub target: DisplayTarget,
    pub change: Change,
}

/// Errors produced while reading a project diff.
#[derive(Debug)]
pub enum DiffError {
    Repository(RepositoryError),
    Revision {
        revision: String,
        source: RepositoryError,
    },
    MergeBase {
        from: String,
        to: String,
        source: RepositoryError,
    },
    ProjectOutsideRepository {
        project: PathBuf,
        repository: PathBuf,
    },
}

/// Inspect current file changes without modifying the worktree, index or references.
///
/// # Errors
/// Returns a structured error when the repository cannot be read or does not contain the project.
pub fn inspect(project: &Project) -> Result<ProjectDiff, DiffError> {
    let repository = Repository::discover(project.root()).map_err(DiffError::Repository)?;
    inspect_in_repository(project, &repository)
}

pub(crate) fn inspect_in_repository(
    project: &Project,
    repository: &Repository,
) -> Result<ProjectDiff, DiffError> {
    ensure_root_in_repository(project.root(), repository)?;
    let status = repository.status().map_err(DiffError::Repository)?;
    Ok(inspect_status_entries(project, repository, &status.entries))
}

/// Inspect every changed file in an ordinary Git worktree without metadata analysis.
///
/// # Errors
/// Returns an error when the repository status cannot be read.
pub fn inspect_repository(repository: &Repository) -> Result<ProjectDiff, DiffError> {
    let status = repository.status().map_err(DiffError::Repository)?;
    Ok(file_diff(
        status
            .entries
            .into_iter()
            .map(|entry| FileChange {
                path: entry.path,
                index: entry.index,
                worktree: entry.worktree,
            })
            .collect(),
    ))
}

/// Compare revisions across the whole Git worktree without reading metadata descriptors.
///
/// # Errors
/// Returns an error when revisions, history or trees cannot be read.
pub fn compare_repository(
    repository: &Repository,
    from_revision: &str,
    to_revision: &str,
    since_branch_point: bool,
) -> Result<RevisionProjectDiff, DiffError> {
    let (comparison, changes) =
        compare_entries(repository, from_revision, to_revision, since_branch_point)?;
    Ok(revision_file_diff(
        comparison,
        changes
            .into_iter()
            .map(|entry| RevisionFileChange {
                path: entry.path,
                change: entry.change,
            })
            .collect(),
    ))
}

/// Inspect selected workspace members from one read-only repository snapshot.
///
/// # Errors
/// Returns a structured error when the repository cannot be read or contain the workspace.
pub fn inspect_workspace(
    workspace: &Workspace,
    selected: &[&WorkspaceMember],
    include_workspace_files: bool,
) -> Result<WorkspaceDiff, DiffError> {
    let repository = Repository::discover(workspace.root()).map_err(DiffError::Repository)?;
    inspect_workspace_in_repository(workspace, selected, include_workspace_files, &repository)
}

pub(crate) fn inspect_workspace_in_repository(
    workspace: &Workspace,
    selected: &[&WorkspaceMember],
    include_workspace_files: bool,
    repository: &Repository,
) -> Result<WorkspaceDiff, DiffError> {
    ensure_root_in_repository(workspace.root(), repository)?;
    let status = repository.status().map_err(DiffError::Repository)?;
    let projects = selected
        .iter()
        .map(|member| WorkspaceProjectDiff {
            name: member.name().clone(),
            diff: inspect_status_entries(member.project(), repository, &status.entries),
        })
        .collect();
    let workspace_files = include_workspace_files
        .then(|| workspace_status_files(workspace, repository, &status.entries));
    Ok(WorkspaceDiff {
        projects,
        workspace_files,
    })
}

fn inspect_status_entries(
    project: &Project,
    repository: &Repository,
    entries: &[PathStatus],
) -> ProjectDiff {
    let mut versions_reader = None;
    let mut files = Vec::new();
    let mut display = BTreeMap::new();
    let mut references = Vec::new();
    for entry in entries {
        let Some(path) =
            project_relative_path(repository.work_dir(), project.root(), entry.path.as_bstr())
        else {
            continue;
        };
        let source_path = source_relative_path(project.root(), project.source(), path.as_bstr());
        if let Some((base, source_path)) = source_path.and_then(|source_path| {
            metadata::from_path(
                project.configuration().project_type(),
                source_path.as_bstr(),
            )
            .map(|base| (base, source_path))
        }) {
            let versions = metadata::is_main_descriptor(
                project.configuration().project_type(),
                source_path.as_bstr(),
            )
            .then(|| {
                versions_reader
                    .get_or_insert_with(|| repository.file_version_reader())
                    .as_ref()
                    .ok()
                    .and_then(|reader| reader.read(entry.path.as_bstr()).ok())
            })
            .flatten();
            record_metadata_stage(
                &mut display,
                &mut references,
                &base,
                entry.index,
                versions.as_ref().and_then(|value| value.head.as_deref()),
                versions.as_ref().and_then(|value| value.index.as_deref()),
                true,
            );
            record_metadata_stage(
                &mut display,
                &mut references,
                &base,
                entry.worktree,
                versions.as_ref().and_then(|value| value.index.as_deref()),
                versions
                    .as_ref()
                    .and_then(|value| value.worktree.as_deref()),
                false,
            );
        } else {
            record_display(
                &mut display,
                DisplayTarget::File(path.clone()),
                entry.index,
                entry.worktree,
            );
        }
        files.push(FileChange {
            path,
            index: entry.index,
            worktree: entry.worktree,
        });
    }
    for (target, state, index) in references {
        let row = display.entry(target.clone()).or_insert(DisplayChange {
            target,
            index: None,
            worktree: None,
        });
        (if index {
            &mut row.index
        } else {
            &mut row.worktree
        })
        .get_or_insert(state);
    }
    ProjectDiff {
        files,
        display: display.into_values().collect(),
    }
}

fn workspace_status_files(
    workspace: &Workspace,
    repository: &Repository,
    entries: &[PathStatus],
) -> ProjectDiff {
    let files = entries
        .iter()
        .filter(|entry| {
            let Ok(path) = gix::path::from_bstr(entry.path.as_bstr()) else {
                return false;
            };
            let absolute = repository.work_dir().join(path);
            absolute.starts_with(workspace.root())
                && !workspace
                    .members()
                    .iter()
                    .any(|member| absolute.starts_with(member.root()))
        })
        .filter_map(|entry| {
            project_relative_path(
                repository.work_dir(),
                workspace.root(),
                entry.path.as_bstr(),
            )
            .map(|path| FileChange {
                path,
                index: entry.index,
                worktree: entry.worktree,
            })
        })
        .collect::<Vec<_>>();
    file_diff(files)
}

fn file_diff(files: Vec<FileChange>) -> ProjectDiff {
    let display = files
        .iter()
        .map(|file| DisplayChange {
            target: DisplayTarget::File(file.path.clone()),
            index: file.index,
            worktree: file.worktree,
        })
        .collect();
    ProjectDiff { files, display }
}

/// Compare two committed revisions, optionally using their merge base as the effective start.
///
/// # Errors
/// Returns a structured error when revisions, history, trees or project scope cannot be read.
pub fn compare(
    project: &Project,
    from_revision: &str,
    to_revision: &str,
    since_branch_point: bool,
) -> Result<RevisionProjectDiff, DiffError> {
    let repository = Repository::discover(project.root()).map_err(DiffError::Repository)?;
    let snapshot = revision_snapshot(
        project.root(),
        &repository,
        from_revision,
        to_revision,
        since_branch_point,
    )?;
    Ok(snapshot.project_diff(project))
}

/// Compare revisions once and group their changes by selected workspace scopes.
///
/// # Errors
/// Returns a structured error when revisions, history, trees or workspace scope cannot be read.
pub fn compare_workspace(
    workspace: &Workspace,
    selected: &[&WorkspaceMember],
    include_workspace_files: bool,
    from_revision: &str,
    to_revision: &str,
    since_branch_point: bool,
) -> Result<WorkspaceRevisionDiff, DiffError> {
    let repository = Repository::discover(workspace.root()).map_err(DiffError::Repository)?;
    let snapshot = revision_snapshot(
        workspace.root(),
        &repository,
        from_revision,
        to_revision,
        since_branch_point,
    )?;
    Ok(snapshot.workspace_diff(workspace, selected, include_workspace_files))
}

/// Keep resolved endpoints and their ordered blob pairs together for one CLI operation.
pub(crate) struct RevisionSnapshot<'a> {
    pub repository: &'a Repository,
    pub comparison: RevisionComparison,
    pub entries: Vec<TreeChange>,
}

pub(crate) fn revision_snapshot<'a>(
    root: &Path,
    repository: &'a Repository,
    from_revision: &str,
    to_revision: &str,
    since_branch_point: bool,
) -> Result<RevisionSnapshot<'a>, DiffError> {
    ensure_root_in_repository(root, repository)?;
    let (comparison, entries) =
        compare_entries(repository, from_revision, to_revision, since_branch_point)?;
    Ok(RevisionSnapshot {
        repository,
        comparison,
        entries,
    })
}

impl RevisionSnapshot<'_> {
    pub(crate) fn project_diff(&self, project: &Project) -> RevisionProjectDiff {
        revision_diff_from_entries(
            project,
            self.repository,
            &self.entries,
            self.comparison.clone(),
        )
    }

    pub(crate) fn workspace_files(&self, workspace: &Workspace) -> RevisionProjectDiff {
        workspace_revision_files(
            workspace,
            self.repository,
            &self.entries,
            self.comparison.clone(),
        )
    }

    pub(crate) fn workspace_diff(
        &self,
        workspace: &Workspace,
        selected: &[&WorkspaceMember],
        include_workspace_files: bool,
    ) -> WorkspaceRevisionDiff {
        let projects = selected
            .iter()
            .map(|member| WorkspaceRevisionProjectDiff {
                name: member.name().clone(),
                diff: self.project_diff(member.project()),
            })
            .collect();
        WorkspaceRevisionDiff {
            comparison: self.comparison.clone(),
            projects,
            workspace_files: include_workspace_files.then(|| self.workspace_files(workspace)),
        }
    }
}

fn compare_entries(
    repository: &Repository,
    from_revision: &str,
    to_revision: &str,
    since_branch_point: bool,
) -> Result<(RevisionComparison, Vec<TreeChange>), DiffError> {
    let from = resolve_revision(repository, from_revision)?;
    let to = resolve_revision(repository, to_revision)?;
    let merge_base = since_branch_point
        .then(|| {
            repository
                .merge_base_commit(from, to)
                .map_err(|source| DiffError::MergeBase {
                    from: from_revision.to_owned(),
                    to: to_revision.to_owned(),
                    source,
                })
        })
        .transpose()?;
    let effective_from = merge_base.unwrap_or(from);
    let changes = repository
        .diff_commits(effective_from, to)
        .map_err(DiffError::Repository)?;
    Ok((
        RevisionComparison {
            from_revision: from_revision.to_owned(),
            to_revision: to_revision.to_owned(),
            from_commit: from.id,
            to_commit: to.id,
            merge_base_commit: merge_base.map(|commit| commit.id),
        },
        changes,
    ))
}

fn revision_diff_from_entries(
    project: &Project,
    repository: &Repository,
    changes: &[TreeChange],
    comparison: RevisionComparison,
) -> RevisionProjectDiff {
    let mut files = Vec::new();
    let mut display = BTreeMap::new();
    let mut references = Vec::new();
    for entry in changes {
        let Some(path) =
            project_relative_path(repository.work_dir(), project.root(), entry.path.as_bstr())
        else {
            continue;
        };
        let source_path = source_relative_path(project.root(), project.source(), path.as_bstr());
        if let Some((base, source_path)) = source_path.and_then(|source_path| {
            metadata::from_path(
                project.configuration().project_type(),
                source_path.as_bstr(),
            )
            .map(|base| (base, source_path))
        }) {
            let versions = if entry.change == Change::Modified
                && metadata::is_main_descriptor(
                    project.configuration().project_type(),
                    source_path.as_bstr(),
                ) {
                entry.before.zip(entry.after).and_then(|(before, after)| {
                    repository
                        .blob(before)
                        .ok()
                        .zip(repository.blob(after).ok())
                })
            } else {
                None
            };
            for (metadata_path, state, reference_only) in refined_metadata_changes(
                &base,
                entry.change,
                versions.as_ref().map(|value| value.0.as_slice()),
                versions.as_ref().map(|value| value.1.as_slice()),
            ) {
                let target = DisplayTarget::Metadata(metadata_path);
                if reference_only {
                    references.push((target, state));
                } else {
                    record_revision_display(&mut display, target, state);
                }
            }
        } else {
            record_revision_display(
                &mut display,
                DisplayTarget::File(path.clone()),
                entry.change,
            );
        }
        files.push(RevisionFileChange {
            path,
            change: entry.change,
        });
    }
    for (target, change) in references {
        display
            .entry(target.clone())
            .or_insert(RevisionDisplayChange { target, change });
    }
    RevisionProjectDiff {
        comparison,
        files,
        display: display.into_values().collect(),
    }
}

fn workspace_revision_files(
    workspace: &Workspace,
    repository: &Repository,
    changes: &[TreeChange],
    comparison: RevisionComparison,
) -> RevisionProjectDiff {
    let files = changes
        .iter()
        .filter(|entry| {
            let Ok(path) = gix::path::from_bstr(entry.path.as_bstr()) else {
                return false;
            };
            let absolute = repository.work_dir().join(path);
            absolute.starts_with(workspace.root())
                && !workspace
                    .members()
                    .iter()
                    .any(|member| absolute.starts_with(member.root()))
        })
        .filter_map(|entry| {
            project_relative_path(
                repository.work_dir(),
                workspace.root(),
                entry.path.as_bstr(),
            )
            .map(|path| RevisionFileChange {
                path,
                change: entry.change,
            })
        })
        .collect::<Vec<_>>();
    revision_file_diff(comparison, files)
}

fn revision_file_diff(
    comparison: RevisionComparison,
    files: Vec<RevisionFileChange>,
) -> RevisionProjectDiff {
    let display = files
        .iter()
        .map(|file| RevisionDisplayChange {
            target: DisplayTarget::File(file.path.clone()),
            change: file.change,
        })
        .collect();
    RevisionProjectDiff {
        comparison,
        files,
        display,
    }
}

fn ensure_root_in_repository(root: &Path, repository: &Repository) -> Result<(), DiffError> {
    if root.starts_with(repository.work_dir()) {
        Ok(())
    } else {
        Err(DiffError::ProjectOutsideRepository {
            project: root.to_owned(),
            repository: repository.work_dir().to_owned(),
        })
    }
}

/// Resolve one requested revision while retaining its original spelling in errors.
fn resolve_revision(repository: &Repository, revision: &str) -> Result<ResolvedCommit, DiffError> {
    repository
        .resolve_commit(revision)
        .map_err(|source| DiffError::Revision {
            revision: revision.to_owned(),
            source,
        })
}

/// Convert a project-relative Git path into a path relative to the configured source root.
fn source_relative_path(
    project_root: &Path,
    source_root: &Path,
    project_path: &gix::bstr::BStr,
) -> Option<BString> {
    let absolute = project_root.join(gix::path::from_bstr(project_path).ok()?);
    let relative = absolute.strip_prefix(source_root).ok()?;
    Some(
        gix::path::to_unix_separators_on_windows(gix::path::into_bstr(relative).ok()?).into_owned(),
    )
}

/// Refine a modified descriptor into changed child identities when both snapshots parse.
fn record_metadata_stage(
    display: &mut BTreeMap<DisplayTarget, DisplayChange>,
    references: &mut Vec<(DisplayTarget, Change, bool)>,
    base: &MetadataPath,
    change: Option<Change>,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    index: bool,
) {
    let Some(change) = change else {
        return;
    };
    for (path, state, reference_only) in refined_metadata_changes(base, change, before, after) {
        if reference_only {
            references.push((DisplayTarget::Metadata(path), state, index));
            continue;
        }
        let (index_change, worktree_change) = if index {
            (Some(state), None)
        } else {
            (None, Some(state))
        };
        record_display(
            display,
            DisplayTarget::Metadata(path),
            index_change,
            worktree_change,
        );
    }
}

/// Refine a parsed descriptor without removing independent owner changes or ambiguous registration.
fn refined_metadata_changes(
    base: &MetadataPath,
    change: Change,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Vec<(MetadataPath, Change, bool)> {
    if let (Change::Modified, Some(before), Some(after)) = (change, before, after)
        && let Some(paths) = metadata::changed_children(before, after)
    {
        if !paths.is_empty() {
            return paths
                .iter()
                .map(|suffix| (base.with_suffix(suffix), change, false))
                .collect();
        }
        if let Some(references) = metadata::changed_child_references(before, after)
            && !references.is_empty()
        {
            return references
                .into_iter()
                .map(|(child, added)| {
                    (
                        base.with_suffix(&[child]),
                        if added {
                            Change::Added
                        } else {
                            Change::Deleted
                        },
                        true,
                    )
                })
                .collect();
        }
    }
    vec![(base.clone(), change, false)]
}

/// Merge backing files that represent one logical target in a revision comparison.
fn record_revision_display(
    display: &mut BTreeMap<DisplayTarget, RevisionDisplayChange>,
    target: DisplayTarget,
    change: Change,
) {
    let value = display
        .entry(target.clone())
        .or_insert(RevisionDisplayChange { target, change });
    value.change = merge_change(Some(value.change), Some(change)).unwrap_or(change);
}

/// Merge multiple backing files that represent the same logical object.
fn record_display(
    display: &mut BTreeMap<DisplayTarget, DisplayChange>,
    target: DisplayTarget,
    index: Option<Change>,
    worktree: Option<Change>,
) {
    let value = display.entry(target.clone()).or_insert(DisplayChange {
        target,
        index: None,
        worktree: None,
    });
    value.index = merge_change(value.index, index);
    value.worktree = merge_change(value.worktree, worktree);
}

/// Collapse differing states from multiple files into a conservative logical modification.
fn merge_change(current: Option<Change>, incoming: Option<Change>) -> Option<Change> {
    match (current, incoming) {
        (None, value) | (value, None) => value,
        (Some(left), Some(right)) if left == right => Some(left),
        (Some(Change::Conflict), _) | (_, Some(Change::Conflict)) => Some(Change::Conflict),
        _ => Some(Change::Modified),
    }
}

/// Convert a repository-relative byte path into a project-relative byte path.
fn project_relative_path(
    work_dir: &Path,
    project_root: &Path,
    repository_path: &gix::bstr::BStr,
) -> Option<BString> {
    let absolute = work_dir.join(gix::path::from_bstr(repository_path).ok()?);
    let relative = absolute.strip_prefix(project_root).ok()?;
    Some(
        gix::path::to_unix_separators_on_windows(gix::path::into_bstr(relative).ok()?).into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gix::bstr::ByteSlice;

    use super::{DisplayTarget, project_relative_path, record_metadata_stage};
    use crate::{
        project::{ProjectType, metadata},
        vcs::status::Change,
    };

    /// Project scoping must remove an ancestor repository prefix without admitting sibling paths.
    #[test]
    fn relativizes_only_paths_inside_the_project() {
        let worktree = Path::new("/workspace");
        let project = Path::new("/workspace/components/app");

        assert_eq!(
            project_relative_path(
                worktree,
                project,
                b"components/app/src/module.bsl".as_bstr()
            ),
            Some("src/module.bsl".into())
        );
        assert_eq!(
            project_relative_path(worktree, project, b"components/other/file".as_bstr()),
            None
        );
    }

    /// A modified owner descriptor is refined to the exact changed child object.
    #[test]
    fn refines_modified_xml_to_a_metadata_attribute() {
        let base = metadata::from_path(
            ProjectType::Configuration,
            b"Catalogs/Partners.xml".as_bstr(),
        )
        .unwrap();
        let before = descriptor("Old");
        let after = descriptor("New");
        let mut display = std::collections::BTreeMap::new();
        record_metadata_stage(
            &mut display,
            &mut Vec::new(),
            &base,
            Some(Change::Modified),
            Some(before.as_bytes()),
            Some(after.as_bytes()),
            false,
        );

        let change = display.into_values().next().unwrap();
        let DisplayTarget::Metadata(path) = change.target else {
            panic!("metadata target expected");
        };
        assert_eq!(path.parts.last().unwrap().kind, "attribute");
        assert_eq!(path.parts.last().unwrap().name.as_deref(), Some("Code"));
        assert_eq!(change.worktree, Some(Change::Modified));
    }

    /// Build a minimal metadata owner used to test logical child refinement.
    fn descriptor(comment: &str) -> String {
        format!(
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Catalog><Properties><Name>Partners</Name></Properties><ChildObjects><Attribute><Properties><Name>Code</Name><Comment>{comment}</Comment></Properties></Attribute></ChildObjects></Catalog></MetaDataObject>"#
        )
    }
}
