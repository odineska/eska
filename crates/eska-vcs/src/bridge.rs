//! Narrow process contracts; callers retain ownership of their surrounding file transactions.

use crate::vcs::scm_bridge as scm;

use crate::vcs::{
    git,
    repository::{Error, Head, Repository},
};
use clap::{Args, Subcommand};
use eska_project_core::{
    project::{Project, discovery},
    provenance::GitProvenance,
};
use gix::bstr::ByteSlice;
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Debug, Args)]
pub struct BridgeArgs {
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, Subcommand)]
enum ScmOperation {
    #[command(name = "scm-root")]
    Root,
    #[command(name = "scm-unstage-modified")]
    UnstageModified {
        /// Require this backend to support exact, collision-checked index names.
        #[arg(long, requires = "head_ref")]
        exact_path: bool,
        #[arg(long)]
        head: String,
        #[arg(long)]
        head_ref: Option<String>,
        #[arg(long)]
        blob: String,
        #[arg(long)]
        mode: u32,
        file: PathBuf,
    },
    #[command(name = "scm-stage-lines")]
    StageLines { file: PathBuf },
    #[command(name = "scm-history")]
    History {
        #[arg(long, default_value_t = 100)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    #[command(name = "scm-commit-message")]
    CommitMessage { id: String },
    #[command(name = "scm-status")]
    Status,
    #[command(name = "scm-branches")]
    Branches,
    #[command(name = "scm-refs")]
    Refs,
    #[command(name = "scm-switch")]
    Switch {
        #[arg(long, value_enum)]
        kind: crate::vcs::scm_branches::Kind,
        #[arg(long)]
        branch: Option<String>,
        #[arg(long)]
        detached: bool,
        target: String,
    },
    #[command(name = "scm-checkout")]
    Checkout { branch: String },
    #[command(name = "scm-index-blobs")]
    IndexBlobs,
    #[command(name = "scm-blob")]
    Blob {
        #[arg(long)]
        revision: scm::Revision,
        file: PathBuf,
    },
    #[command(name = "scm-files")]
    Files {
        #[arg(value_enum)]
        action: scm::Action,
        #[arg(long)]
        paths_stdin: bool,
        files: Vec<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum Operation {
    #[command(flatten)]
    Scm(ScmOperation),
    LibraryCheckout {
        repository: OsString,
        #[arg(long)]
        destination: PathBuf,
    },
    Doctor {
        #[arg(long)]
        repository_info: bool,
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long = "attribute-root")]
        attribute_roots: Vec<PathBuf>,
    },
    PatchPlan {
        #[arg(long)]
        base: Option<String>,
    },
    PreparePatch {
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        workspace: PathBuf,
        #[arg(long)]
        expected: String,
    },
    Provenance,
    RepositoryExists,
    SettingsProtection,
    DebugSourceCheck {
        #[arg(long)]
        unsaved: bool,
    },
    DebugSourceUpdate {
        #[arg(long)]
        unsaved: bool,
        #[arg(value_enum)]
        decision: DebugSourceDecision,
    },
    Initialize,
    InitializeReserved,
    SourceChanges {
        #[arg(long)]
        empty_scaffold: bool,
        #[arg(long)]
        files: usize,
    },
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum DebugSourceDecision {
    FastForward,
    SwitchMain,
}

/// Preserve the same available/absent/unavailable semantics as the former in-process adapter.
#[must_use]
pub fn provenance(root: &Path) -> GitProvenance {
    let repository = match Repository::discover(root) {
        Ok(repository) => repository,
        Err(Error::NotFound { .. }) => return GitProvenance::absent(),
        Err(_) => return GitProvenance::unavailable(),
    };
    let commit = match repository.head() {
        Ok(Head::Unborn { .. }) => None,
        Ok(head) => head.id().map(|id| id.to_string()),
        Err(_) => return GitProvenance::unavailable(),
    };
    repository.status().map_or_else(
        |_| GitProvenance::unavailable(),
        |status| GitProvenance::available(commit, status.is_dirty()),
    )
}

/// Count only selected source paths; repository errors never become a clean source result.
///
/// # Errors
/// Returns unreadable or broken repository state while preserving Git-less confirmation rules.
pub fn source_changes(
    project: &Project,
    empty_scaffold: bool,
    files: usize,
) -> Result<usize, Error> {
    let repository = match Repository::discover(project.root()) {
        Ok(repository) => repository,
        Err(Error::NotFound { .. }) => return Ok(if empty_scaffold { 0 } else { files }),
        Err(error) => return Err(error),
    };
    Ok(repository
        .status()?
        .entries
        .iter()
        .filter(|entry| {
            gix::path::from_bstr(entry.path.as_bstr()).is_ok_and(|path| {
                repository
                    .work_dir()
                    .join(path)
                    .starts_with(project.source())
            }) && !(empty_scaffold && entry.path.ends_with(b"/.gitkeep"))
        })
        .count())
}

impl ScmOperation {
    fn run(&self, root: &Path) -> (&'static str, Result<Value, Value>) {
        match self {
            Self::UnstageModified {
                exact_path: _,
                head,
                head_ref,
                blob,
                mode,
                file,
            } => (
                "scm_unstage_modified",
                scm::unstage_modified(root, file, head, head_ref.as_deref(), blob, *mode),
            ),
            Self::StageLines { file } => ("scm_stage_lines", scm::stage_lines_input(root, file)),
            Self::History { limit, cursor } => {
                ("scm_history", scm::history(root, *limit, cursor.as_deref()))
            }
            Self::CommitMessage { id } => ("scm_commit_message", scm::commit_message(root, id)),
            Self::Root => ("scm_root", scm::root(root)),
            Self::Status => ("scm_status", scm::status(root)),
            Self::Branches => ("scm_branches", scm::branches(root)),
            Self::Refs => ("scm_refs", crate::vcs::scm_branches::refs(root)),
            Self::Switch {
                kind,
                branch,
                detached,
                target,
            } => (
                "scm_switch",
                crate::vcs::scm_branches::change(root, *kind, target, branch.as_deref(), *detached),
            ),
            Self::Checkout { branch } => ("scm_checkout", scm::checkout(root, branch)),
            Self::IndexBlobs => ("scm_index_blobs", scm::index_blobs(root)),
            Self::Blob { revision, file } => ("scm_blob", scm::blob(root, revision, file)),
            Self::Files {
                action,
                files,
                paths_stdin,
            } => (
                "scm_files",
                scm::files_input(root, *action, files, *paths_stdin),
            ),
        }
    }
}

impl BridgeArgs {
    /// Emit a complete machine response; mutators require an exclusively owned new namespace.
    pub fn run(&self, root: &Path) -> ExitCode {
        let (operation, result): (&str, Result<Value, Value>) = match &self.operation {
            Operation::Scm(operation) => operation.run(root),
            Operation::LibraryCheckout {
                repository,
                destination,
            } => (
                "library_checkout",
                library_checkout(root, repository, destination),
            ),
            Operation::Doctor {
                repository_info,
                project,
                attribute_roots,
            } => (
                "doctor",
                doctor(root, project.as_deref(), attribute_roots, *repository_info),
            ),
            Operation::PatchPlan { base } => (
                "patch_plan",
                crate::project::patch::plan_reply(root, base.as_deref())
                    .map_err(|error| json!(error)),
            ),
            Operation::PreparePatch {
                base,
                workspace,
                expected,
            } => (
                "prepare_patch",
                crate::project::patch::prepare_reply(root, base.as_deref(), workspace, expected)
                    .map_err(|error| json!(error)),
            ),
            Operation::Provenance => ("provenance", Ok(json!(provenance(root)))),
            Operation::RepositoryExists => (
                "repository_exists",
                git::exists(root)
                    .map(|exists| json!({"exists":exists}))
                    .map_err(|_| json!("repository")),
            ),
            Operation::SettingsProtection => {
                ("settings_protection", Ok(json!(settings_protection(root))))
            }
            Operation::DebugSourceCheck { unsaved } => (
                "debug_source_check",
                discovery::discover(root)
                    .map_err(|_| json!("project"))
                    .map(|project| json!(crate::project::debug_sources::check(&project, *unsaved))),
            ),
            Operation::DebugSourceUpdate { unsaved, decision } => (
                "debug_source_update",
                discovery::discover(root)
                    .map_err(|_| json!("project"))
                    .and_then(|project| {
                        use crate::project::debug_sources::{self, Update};
                        let update = match decision {
                            DebugSourceDecision::FastForward => Update::FastForward,
                            DebugSourceDecision::SwitchMain => Update::SwitchMain,
                        };
                        debug_sources::update(&project, *unsaved, update)
                            .map_err(|_| json!("update"))
                    })
                    .map(|()| json!({"updated":true})),
            ),
            Operation::Initialize => (
                "initialize",
                initialize(root, false).map_err(|error| json!(error)),
            ),
            Operation::InitializeReserved => (
                "initialize_reserved",
                initialize(root, true).map_err(|error| json!(error)),
            ),
            Operation::SourceChanges {
                empty_scaffold,
                files,
            } => (
                "source_changes",
                discovery::discover(root)
                    .map_err(|_| json!("project"))
                    .and_then(|project| {
                        source_changes(&project, *empty_scaffold, *files)
                            .map_err(|_| json!("repository"))
                    })
                    .map(|count| json!({"local_changes": count})),
            ),
        };
        emit_response(operation, result)
    }
}

fn emit_response(operation: &str, result: Result<Value, Value>) -> ExitCode {
    let (data, error, code) = match result {
        Ok(data) => (Some(data), None, ExitCode::SUCCESS),
        Err(error) => (None, Some(error), ExitCode::FAILURE),
    };
    let document = json!({"schema_version":1,"operation":operation,"data":data,"error":error});
    let mut stdout = io::stdout().lock();
    if serde_json::to_writer(&mut stdout, &document).is_err() || writeln!(stdout).is_err() {
        return ExitCode::FAILURE;
    }
    code
}

fn library_checkout(
    root: &Path,
    repository: &std::ffi::OsStr,
    destination: &Path,
) -> Result<Value, Value> {
    use crate::project::clone::{self, CloneError};
    clone::inspect(root, repository, Some(destination), "origin")
        .and_then(clone::execute_master)
        .map(|revision| json!({"revision":revision.to_string(),"reference":"refs/heads/master"}))
        .map_err(|error| json!({"reason":match error {
            CloneError::AlreadyExists { .. } => "destination_exists",
            CloneError::RepositoryUrl(_) | CloneError::LocalRepository { .. } => "repository_url",
            CloneError::Network(_) => "network",
            CloneError::IncompleteCheckout { .. } => "checkout",
            CloneError::Rollback { .. } => "rollback",
            _ => "destination",
        }}))
}

/// Refuse collisions before invoking the initializer; rollback remains the caller's responsibility.
fn initialize(root: &Path, reserved: bool) -> Result<serde_json::Value, &'static str> {
    let metadata = fs::symlink_metadata(root).map_err(|_| "io")?;
    if metadata.is_symlink() || !metadata.is_dir() {
        return Err("destination");
    }
    if reserved {
        if root.file_name().is_none_or(|name| name != ".git")
            || fs::read_dir(root).map_err(|_| "io")?.next().is_some()
        {
            return Err("git_collision");
        }
        git::initialize_reserved(root).map_err(|_| "git_init")?;
    } else {
        match fs::symlink_metadata(root.join(".git")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("git_collision"),
        }
        git::initialize(root).map_err(|_| "git_init")?;
    }
    Ok(json!({"initialized":true}))
}

/// A project failure cannot prevent the caller from requesting independent system Git checks.
fn doctor(
    root: &Path,
    project: Option<&Path>,
    attributes: &[PathBuf],
    repository_info: bool,
) -> Result<Value, Value> {
    let checks = match project {
        Some(path) => {
            let project = discovery::discover(path).map_err(|_| json!("project"))?;
            crate::doctor::inspect_vcs(root, &project, attributes)
        }
        None => crate::doctor::inspect_system_git(root, attributes),
    };
    let details = vec![None::<String>; checks.len()];
    let mut packet = json!({"checks":checks,"details":details});
    if repository_info {
        packet["repository_available"] = json!(Repository::discover(root).is_ok());
    }
    Ok(packet)
}

fn settings_protection(root: &Path) -> &'static str {
    use eska_project_core::project::local_settings::SETTINGS_PATH;

    let root = git::native_path(root);
    let repository = match gix::discover(root.as_ref()) {
        Ok(repository) => repository,
        Err(error) if error.classify().has(gix::error::Class::NotFound) => return "no_repository",
        Err(_) => return "unknown",
    };
    let Some(worktree) = repository.workdir() else {
        return "unknown";
    };
    let worktree = git::native_path(worktree);
    let Ok(relative) = root.strip_prefix(worktree.as_ref()) else {
        return "unknown";
    };
    settings_index(&repository, &relative.join(SETTINGS_PATH)).unwrap_or("unknown")
}

fn settings_index(repository: &gix::Repository, path: &Path) -> Option<&'static str> {
    let index = repository.index_or_empty().ok()?;
    let relative = gix::path::into_bstr(path).ok()?;
    let normalized = gix::path::to_unix_separators_on_windows(relative);
    if index.prefixed_entries(&normalized).is_some_and(|entries| {
        entries
            .iter()
            .any(|entry| entry.path(&index) == normalized.as_ref())
    }) {
        return Some("tracked");
    }
    let mut excludes = repository
        .excludes(
            &index,
            None,
            gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
        )
        .ok()?;
    let ignored = excludes.at_path(path, None).ok()?.is_excluded();
    Some(if ignored { "ignored" } else { "exposed" })
}
