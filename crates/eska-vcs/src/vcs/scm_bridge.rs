//! Private, locale-independent SCM adapter boundary.
use crate::vcs::{
    command::Executor,
    monitor::Snapshot,
    repository::{Head, Repository},
    status::Change,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_presentation::encoding::{json_git_text, json_path};
use gix::bstr::{BString, ByteSlice};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub use super::scm_history::{commit_message, history};

type Reply = Result<Value, Value>;
#[derive(Clone, Debug)]
pub enum Revision {
    Head,
    Index(gix::index::entry::Stage),
    Commit(String),
}

impl std::str::FromStr for Revision {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        use gix::index::entry::Stage;
        match value {
            "HEAD" | "head" => Ok(Self::Head),
            "index" => Ok(Self::Index(Stage::Unconflicted)),
            "base" => Ok(Self::Index(Stage::Base)),
            "ours" => Ok(Self::Index(Stage::Ours)),
            "theirs" => Ok(Self::Index(Stage::Theirs)),
            name if (name.starts_with("refs/")
                && gix::validate::reference::name(name.as_bytes().as_bstr()).is_ok())
                || gix::ObjectId::from_hex(name.as_bytes()).is_ok() =>
            {
                Ok(Self::Commit(name.to_owned()))
            }
            _ => Err("expected a snapshot, full ref name, or full commit ID"),
        }
    }
}
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Action {
    Stage,
    Unstage,
    Discard,
}
fn repository(root: &Path) -> Result<Repository, Value> {
    Repository::discover(root).map_err(|_| json!("repository"))
}

pub fn root(start: &Path) -> Reply {
    let repo = repository(start)?;
    let (root, root_encoding) = json_path(repo.work_dir().as_os_str());
    let git_available = Executor::new(repo.work_dir()).git_available();
    Ok(json!({"root":root,"root_encoding":root_encoding,
        "index_blobs_available":true,"history_available":true,"history_message_available":true,"safe_switch_available":true,"mutations_available":git_available,"branches_available":git_available,"branch_actions_available":git_available,"line_staging_available":true}))
}
/// List existing local branch names without remote guessing or a second repository watcher.
pub fn branches(start: &Path) -> Reply {
    let repo = repository(start)?;
    if !Executor::new(repo.work_dir()).git_available() {
        return Err(json!("git_unavailable"));
    }
    let branches = repo
        .references()
        .map_err(|_| json!("references"))?
        .into_iter()
        .filter_map(|reference| {
            reference.name.strip_prefix(b"refs/heads/").map(|name| {
                let (name, name_encoding) = json_git_text(name);
                json!({"name":name,"name_encoding":name_encoding})
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"branches":branches}))
}

/// Switch only to an exact local branch; Git retains its worktree safety checks.
pub fn checkout(start: &Path, branch: &str) -> Reply {
    let reference = format!("refs/heads/{branch}");
    if branch.is_empty()
        || branch.starts_with('-')
        || branch == "@"
        || gix::validate::reference::branch_name(reference.as_bytes().as_bstr()).is_err()
    {
        return Err(json!("branch_invalid"));
    }
    let repo = repository(start)?;
    if !repo
        .references()
        .map_err(|_| json!("references"))?
        .iter()
        .any(|candidate| candidate.name.as_slice() == reference.as_bytes())
    {
        return Err(json!("branch_not_found"));
    }
    let executor = Executor::new(repo.work_dir());
    if !executor.git_available() {
        return Err(json!("git_unavailable"));
    }
    executor
        .switch_existing_branch(branch)
        .map_err(|_| json!("checkout_failed"))?;
    Ok(json!({}))
}

pub fn status(start: &Path) -> Reply {
    let repo = repository(start)?;
    let snapshot = Snapshot::read(&repo).map_err(|_| json!("status"))?;
    Ok(crate::cli::commands::monitor::document(&snapshot))
}

/// Reject recursive pathspecs, metadata and traversal through foreign worktrees or symlink directories.
pub(super) fn validate(repo: &Repository, path: &Path) -> Result<(), Value> {
    let index = repo.inner.index_or_empty().map_err(|_| json!("index"))?;
    validate_path(repo, Some(&index), path)
}

pub(super) fn validate_path(
    repo: &Repository,
    index: Option<&gix::index::State>,
    path: &Path,
) -> Result<(), Value> {
    if path.as_os_str().is_empty()
        || path.components().any(
            |part| !matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
        )
    {
        return Err(json!("path"));
    }
    let mut relative = PathBuf::new();
    let mut full = repo.work_dir().to_owned();
    let count = path.components().count();
    for (number, part) in path.components().enumerate() {
        full.push(part);
        if let Some(index) = index {
            relative.push(part);
            let key = gix::path::into_bstr(relative.as_path()).map_err(|_| json!("path"))?;
            let key = gix::path::to_unix_separators_on_windows(key);
            if index
                .entry_by_path(key.as_ref())
                .is_some_and(|entry| entry.mode.is_submodule())
            {
                return Err(json!("path"));
            }
        }
        if number + 1 < count {
            match fs::symlink_metadata(&full) {
                Ok(meta)
                    if meta.is_dir()
                        && !meta.is_symlink()
                        && fs::symlink_metadata(full.join(".git"))
                            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(json!("path")),
            }
        } else if fs::symlink_metadata(&full).is_ok_and(|meta| meta.is_dir()) {
            return Err(json!("path"));
        }
    }
    Ok(())
}
mod index_blobs;
pub fn index_blobs(start: &Path) -> Reply {
    index_blobs::read(start, std::io::stdin().lock())
}
pub fn blob(start: &Path, revision: &Revision, path: &Path) -> Reply {
    let repo = repository(start)?;
    let id = match revision {
        Revision::Head | Revision::Commit(_) => {
            validate_path(&repo, None, path)?;
            let tree = if let Revision::Commit(name) = revision {
                let commit = repo.resolve_commit(name).map_err(|_| json!("revision"))?;
                repo.inner
                    .find_commit(commit.id)
                    .map_err(|_| json!("blob"))?
                    .tree()
                    .map_err(|_| json!("blob"))?
            } else {
                let id = repo
                    .inner
                    .head_tree_id_or_empty()
                    .map_err(|_| json!("blob"))?;
                repo.inner.find_tree(id).map_err(|_| json!("blob"))?
            };
            let entry = tree.lookup_entry_by_path(path).map_err(|_| json!("blob"))?;
            match entry {
                Some(entry) if entry.mode().is_blob_or_symlink() => Some(entry.object_id()),
                Some(_) => return Err(json!("path")),
                None => None,
            }
        }
        Revision::Index(stage) => {
            repo.check_index_size().map_err(|_| json!("index"))?;
            let index = repo.inner.index_or_empty().map_err(|_| json!("index"))?;
            validate_path(&repo, Some(&index), path)?;
            let key = gix::path::into_bstr(path).map_err(|_| json!("path"))?;
            let key = gix::path::to_unix_separators_on_windows(key);
            index
                .entry_by_path_and_stage(key.as_ref(), *stage)
                .map(|entry| entry.id)
        }
    };
    let content = id
        .map(|id| repo.bounded_scm_blob(id))
        .transpose()
        .map_err(|_| json!("blob"))?;
    Ok(json!({"content":content.map(|bytes| STANDARD.encode(&bytes))}))
}

/// A handled=false response guarantees that neither the index nor the worktree was changed.
pub fn unstage_modified(
    start: &Path,
    path: &Path,
    head: &str,
    head_ref: Option<&str>,
    blob: &str,
    mode: u32,
) -> Reply {
    let repo = repository(start)?;
    let parse =
        |value: &str| gix::ObjectId::from_hex(value.as_bytes()).map_err(|_| json!("stale_status"));
    super::scm_stage_write::unstage_modified(
        &repo,
        path,
        parse(head)?,
        head_ref,
        parse(blob)?,
        mode,
    )
    .map(|applied| json!({"applied":applied}))
}
pub fn files_input(start: &Path, action: Action, paths: &[PathBuf], stdin: bool) -> Reply {
    use std::io::Read;
    if !stdin {
        return files(start, action, paths);
    }
    if !paths.is_empty() {
        return Err(json!("paths"));
    }
    let mut input = Vec::new();
    std::io::stdin()
        .lock()
        .take(262_145)
        .read_to_end(&mut input)
        .map_err(|_| json!("input"))?;
    if input.len() > 262_144 {
        return Err(json!("paths_limit"));
    }
    let paths: Vec<PathBuf> = serde_json::from_slice(&input).map_err(|_| json!("paths"))?;
    files(start, action, &paths)
}
fn selected_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Value> {
    if paths.is_empty()
        || paths.len() > 2048
        || paths
            .iter()
            .map(|path| path.as_os_str().len())
            .sum::<usize>()
            > 262_144
    {
        return Err(json!("paths_limit"));
    }
    let mut expanded = paths.to_vec();
    expanded.sort();
    expanded.dedup();
    Ok(expanded)
}

/// A tracked blob modified between HEAD and the index cannot be a rename endpoint.
fn staged_file_modified(
    repo: &Repository,
    index: &gix::index::State,
    path: &Path,
) -> Result<bool, Value> {
    use gix::index::entry::{Mode, Stage};
    let key = gix::path::into_bstr(path).map_err(|_| json!("path"))?;
    let key = gix::path::to_unix_separators_on_windows(key);
    let Some(entry) = index.entry_by_path_and_stage(key.as_ref(), Stage::Unconflicted) else {
        return Ok(false);
    };
    if !matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE) || entry.id.is_null() {
        return Ok(false);
    }
    let Some(head) = repo.head().map_err(|_| json!("head"))?.id() else {
        return Ok(false);
    };
    let tree = repo
        .inner
        .find_commit(head)
        .and_then(|commit| commit.tree())
        .map_err(|_| json!("status"))?;
    let previous = tree
        .lookup_entry_by_path(path)
        .map_err(|_| json!("status"))?;
    Ok(previous.is_some_and(|old| old.mode().is_blob() && old.object_id() != entry.id))
}

fn files(start: &Path, action: Action, paths: &[PathBuf]) -> Reply {
    let mut expanded = selected_paths(paths)?;
    let repo = repository(start)?;
    if matches!(action, Action::Stage) {
        return stage_selected(repo, &expanded);
    }
    let index = repo.inner.index_or_empty().map_err(|_| json!("index"))?;
    for path in &expanded {
        validate_path(&repo, Some(&index), path)?;
    }
    if matches!(action, Action::Unstage)
        && let [path] = expanded.as_slice()
        && staged_file_modified(&repo, &index, path)?
    {
        Executor::new(repo.work_dir())
            .scm_files("unstage", false, &expanded)
            .map_err(|_| json!("mutation"))?;
        return Ok(json!({}));
    }
    // An unstage selection can have a rename partner outside the selected paths.
    let scope = if matches!(action, Action::Unstage) {
        Vec::new()
    } else {
        path_keys(&expanded)?
    };
    let config = repo.status_config().map_err(|_| json!("status"))?;
    let status = repo
        .status_paths(&scope, &config)
        .map_err(|_| json!("status"))?;
    if matches!(action, Action::Unstage) {
        for (from, to) in
            super::scm_details::renames(&repo, &status).map_err(|_| json!("status"))?
        {
            let from = gix::path::from_bstr(from.as_bstr())
                .map_err(|_| json!("path"))?
                .into_owned();
            let to = gix::path::from_bstr(to.as_bstr())
                .map_err(|_| json!("path"))?
                .into_owned();
            if expanded.contains(&from) || expanded.contains(&to) {
                if !expanded.contains(&from) {
                    expanded.push(from);
                }
                if !expanded.contains(&to) {
                    expanded.push(to);
                }
            }
        }
    }
    let mut tracked = Vec::new();
    let mut untracked = Vec::new();
    for path in &expanded {
        validate_path(&repo, Some(&index), path)?;
        let bytes = gix::path::into_bstr(path.as_path()).map_err(|_| json!("path"))?;
        let bytes = gix::path::to_unix_separators_on_windows(bytes);
        let entry = status
            .entries
            .iter()
            .find(|entry| entry.path.as_slice() == bytes.as_ref())
            .ok_or_else(|| json!("stale_status"))?;
        if matches!(action, Action::Discard) {
            if entry.index == Some(Change::Conflict) {
                return Err(json!("conflict"));
            }
            if index.entry_by_path(bytes.as_ref()).is_some() {
                tracked.push(path.clone());
            } else if entry.worktree == Some(Change::Untracked)
                && fs::symlink_metadata(repo.work_dir().join(path))
                    .is_ok_and(|meta| meta.is_file() || meta.is_symlink())
            {
                untracked.push(path);
            } else {
                return Err(json!("stale_status"));
            }
        } else {
            tracked.push(path.clone());
        }
    }
    let action_name = match action {
        Action::Stage => "stage",
        Action::Unstage => "unstage",
        Action::Discard => "discard",
    };
    if !tracked.is_empty() {
        Executor::new(repo.work_dir())
            .scm_files(
                action_name,
                matches!(repo.head().map_err(|_| json!("head"))?, Head::Unborn { .. }),
                &tracked,
            )
            .map_err(|_| json!("mutation"))?;
    }
    for path in untracked {
        fs::remove_file(repo.work_dir().join(path)).map_err(|_| json!("mutation"))?;
    }
    Ok(json!({}))
}

fn path_keys(paths: &[PathBuf]) -> Result<Vec<BString>, Value> {
    paths
        .iter()
        .map(|path| {
            gix::path::into_bstr(path.as_path())
                .map(|path| gix::path::to_unix_separators_on_windows(path).into_owned())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| json!("path"))
}

fn stage_selected(repo: Repository, paths: &[PathBuf]) -> Reply {
    let keys = path_keys(paths)?;
    let projected =
        super::scm_stage::read_selected_index(&repo.inner, &keys).map_err(|_| json!("index"))?;
    let streamed = projected.as_ref().map(|(_, checksum)| *checksum);
    let index: gix::worktree::IndexPersistedOrInMemory = match projected {
        Some((index, _)) => index.into(),
        None => repo
            .inner
            .index_or_empty()
            .map_err(|_| json!("index"))?
            .into(),
    };
    for path in paths {
        validate_path(&repo, Some(&index), path)?;
    }
    if streamed.is_some() {
        if let Some(new) = super::scm_stage::new_paths(&repo, &index, paths, &keys)? {
            return stage_files(repo, index, paths, streamed, &new);
        }
        let index = repo.inner.index_or_empty().map_err(|_| json!("index"))?;
        return stage_files(repo, index.into(), paths, None, &[]);
    }
    stage_files(repo, index, paths, streamed, &[])
}

fn stage_files(
    repo: Repository,
    index: gix::worktree::IndexPersistedOrInMemory,
    paths: &[PathBuf],
    streamed: Option<gix::hash::ObjectId>,
    new: &[BString],
) -> Reply {
    let keys = paths
        .iter()
        .map(|path| {
            gix::path::into_bstr(path.as_path())
                .map(|path| gix::path::to_unix_separators_on_windows(path).into_owned())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| json!("path"))?;
    let tracked_only = keys
        .iter()
        .all(|key| index.entry_by_path(key.as_ref()).is_some());
    let plumbing_supported = keys.iter().all(|key| {
        index.entry_by_path(key.as_ref()).is_none_or(|entry| {
            !entry.flags.intersects(
                gix::index::entry::Flags::SKIP_WORKTREE | gix::index::entry::Flags::ASSUME_VALID,
            )
        })
    });
    let effective = repo.status_config().map_err(|_| json!("status"))?;
    // Porcelain applies sparse-checkout policy beyond an entry's skip bit.
    let plumbing_supported = plumbing_supported
        && effective
            .boolean("core.sparseCheckout")
            .is_ok_and(|value| value != Some(true));
    let mut status = if streamed.is_some() {
        repo.selected_worktree_status_paths(&keys, &effective, index.clone().into_owned())
    } else {
        repo.worktree_status_paths(&keys, &effective, tracked_only)
    }
    .map_err(|_| json!("status"))?;
    for path in new {
        status.entries.push(super::status::PathStatus {
            path: path.clone(),
            index: None,
            worktree: Some(Change::Untracked),
        });
    }
    status
        .entries
        .sort_by(|left, right| left.path.cmp(&right.path));
    let missing = keys
        .iter()
        .filter(|key| {
            status
                .entries
                .binary_search_by(|entry| entry.path.cmp(key))
                .is_err()
        })
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        // Already-staged paths can have clean worktree bytes. Keep the exact
        // full-status semantics for these uncommon requests, without building
        // a HEAD index for the usual batch of actual worktree changes.
        let staged = repo
            .status_paths(&missing, &effective)
            .map_err(|_| json!("status"))?;
        if missing.iter().any(|key| {
            staged
                .entries
                .binary_search_by(|entry| entry.path.cmp(key))
                .is_err()
        }) {
            return Err(json!("stale_status"));
        }
    }
    for path in paths {
        validate_path(&repo, Some(&index), path)?;
    }
    if plumbing_supported
        && let Some(checksum) = streamed
        && super::scm_stage_write::try_stage(&repo, &index, paths, &keys, &effective, checksum)
            .map_err(|_| json!("mutation"))?
    {
        return Ok(json!({}));
    }
    let root = repo.work_dir().to_owned();
    let unborn = matches!(repo.head().map_err(|_| json!("head"))?, Head::Unborn { .. });
    drop(status);
    drop(index);
    drop(repo);
    let executor = Executor::new(&root);
    if plumbing_supported && tracked_only {
        executor.stage_tracked_paths(paths)
    } else {
        executor.scm_files("stage", unborn, paths)
    }
    .map_err(|_| json!("mutation"))?;
    Ok(json!({}))
}

pub fn stage_lines_input(start: &Path, path: &Path) -> Reply {
    super::scm_stage_lines::input(start, path)
}
