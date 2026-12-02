//! Isolated system Git execution for network and mutating operations.

use std::{
    ffi::OsStr,
    fmt, io,
    io::Write,
    path::Path,
    process::{Command, ExitStatus, Output, Stdio},
};

use gix::bstr::{BString, ByteSlice};

#[path = "commit_tree.rs"]
mod commit_tree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Fetch,
    UpdateBase,
    Switch,
    Stage,
    Commit,
    Shelf,
}

pub enum Error {
    Spawn {
        operation: Operation,
        source: io::Error,
    },
    Failed {
        operation: Operation,
        status: ExitStatus,
        stderr: BString,
    },
}

impl fmt::Debug for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { operation, source } => formatter
                .debug_struct("Spawn")
                .field("operation", operation)
                .field("source", source)
                .finish(),
            Self::Failed {
                operation, status, ..
            } => formatter
                .debug_struct("Failed")
                .field("operation", operation)
                .field("status", status)
                .finish_non_exhaustive(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { operation, source } => {
                write!(formatter, "could not start {operation:?}: {source}")
            }
            Self::Failed {
                operation,
                status,
                stderr,
            } => {
                let diagnostic = stderr.to_str_lossy();
                if diagnostic.trim().is_empty() {
                    write!(formatter, "{operation:?} failed with {status}")
                } else {
                    formatter.write_str(diagnostic.trim())
                }
            }
        }
    }
}

impl std::error::Error for Error {}

/// System Git boundary for operations not implemented by the embedded repository layer.
pub struct Executor<'a> {
    work_dir: &'a Path,
}

impl<'a> Executor<'a> {
    #[must_use]
    pub const fn new(work_dir: &'a Path) -> Self {
        Self { work_dir }
    }

    /// Check whether the system Git executable required by capability fallbacks is available.
    #[must_use]
    pub fn git_available(&self) -> bool {
        self.probe(["--version"])
    }

    /// Check whether Git can resolve the effective author used by `git commit`.
    #[must_use]
    pub fn author_configured(&self) -> bool {
        self.probe(["var", "GIT_AUTHOR_IDENT"])
    }

    /// Check whether Git LFS is installed for attributes that select its filter.
    #[must_use]
    pub fn git_lfs_available(&self) -> bool {
        self.probe(["lfs", "version"])
    }

    /// Fetch configured refs from one validated remote without recursing into submodules.
    ///
    /// # Errors
    /// Returns a structured process error when Git cannot start or fetch fails.
    pub fn fetch(&self, remote: &str) -> Result<(), Error> {
        self.success(
            Operation::Fetch,
            ["fetch", "--no-recurse-submodules", remote],
        )
    }

    /// Fast-forward the currently checked out base branch to its remote-tracking ref.
    ///
    /// # Errors
    /// Returns a structured process error when the fast-forward update fails.
    pub fn fast_forward_current(&self, remote_reference: &str) -> Result<(), Error> {
        self.success(
            Operation::UpdateBase,
            ["merge", "--ff-only", remote_reference],
        )
    }

    /// Create and switch to a new branch from a fully qualified local base reference.
    ///
    /// # Errors
    /// Returns a structured process error when branch creation or checkout fails.
    pub fn switch_new_branch(&self, branch: &str, base_reference: &str) -> Result<(), Error> {
        self.success(
            Operation::Switch,
            ["switch", "--no-guess", "--create", branch, base_reference],
        )
    }

    /// Switch to an existing local branch without guessing a remote branch.
    ///
    /// # Errors
    /// Returns a structured process error when the existing branch cannot be checked out.
    pub fn switch_existing_branch(&self, branch: &str) -> Result<(), Error> {
        self.success(
            Operation::Switch,
            [
                "switch",
                "--no-guess",
                "--no-overwrite-ignore",
                "--",
                branch,
            ],
        )
    }

    /// Use only checked references; Git enforces dirty and linked-worktree safety.
    pub(crate) fn scm_switch(
        &self,
        kind: super::scm_branches::Kind,
        name: &str,
        target: &str,
        branch: Option<&str>,
        detached: bool,
    ) -> Result<(), Error> {
        use super::scm_branches::Kind;
        let mut args = vec!["switch", "--no-guess", "--no-overwrite-ignore"];
        if let Some(branch) = branch {
            args.extend(["--create", branch]);
            if !matches!(kind, Kind::Head) {
                args.push(target);
            }
        } else if detached || matches!(kind, Kind::Tag | Kind::Commit | Kind::Head) {
            args.extend(["--detach", target]);
        } else if matches!(kind, Kind::Remote) {
            args.extend(["--track", target]);
        } else {
            args.extend(["--", name]);
        }
        self.success(Operation::Switch, args)
    }

    /// Clean only captured tracked paths using a NUL-delimited literal pathspec file.
    ///
    /// # Errors
    /// Returns a process error; the caller retains its durable shelf before invoking this.
    pub(crate) fn clean_shelved_paths(&self, base: &str, paths: &Path) -> Result<(), Error> {
        let paths = super::git::native_path(paths);
        self.success(
            Operation::Shelf,
            [
                OsStr::new("--literal-pathspecs"),
                OsStr::new("restore"),
                OsStr::new("--source"),
                OsStr::new(base),
                OsStr::new("--staged"),
                OsStr::new("--worktree"),
                OsStr::new("--no-recurse-submodules"),
                OsStr::new("--pathspec-file-nul"),
                OsStr::new("--pathspec-from-file"),
                paths.as_os_str(),
            ],
        )
    }

    /// Stage all tracked and untracked changes below the executor directory.
    ///
    /// # Errors
    /// Returns a structured process error when Git cannot update the index.
    pub fn stage_all(&self) -> Result<(), Error> {
        self.success(Operation::Stage, ["add", "--all", "--", "."])
    }

    /// Commit only paths below the executor directory, leaving staged sibling paths untouched.
    ///
    /// When `message` is absent Git opens its configured editor with terminal I/O inherited.
    ///
    /// # Errors
    /// Returns a structured process error when Git cannot create the commit.
    pub fn commit_only(&self, message: Option<&str>) -> Result<(), Error> {
        if let Some(message) = message {
            return self.success(
                Operation::Commit,
                [
                    "commit",
                    "--quiet",
                    "--only",
                    "--message",
                    message,
                    "--",
                    ".",
                ],
            );
        }

        let mut command = self.command();
        let status = command
            .args(["commit", "--quiet", "--only", "--", "."])
            .status()
            .map_err(|source| Error::Spawn {
                operation: Operation::Commit,
                source,
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Failed {
                operation: Operation::Commit,
                status,
                stderr: BString::default(),
            })
        }
    }

    /// Commit only paths below the executor directory after editing a generated draft.
    ///
    /// Git receives the draft as a message and `--edit` opens the configured editor with
    /// terminal I/O inherited. The final user-edited message remains subject to Git hooks.
    ///
    /// # Errors
    /// Returns a structured process error when Git cannot start the editor or create the commit.
    pub fn commit_only_with_draft(&self, draft: &str) -> Result<(), Error> {
        let mut command = self.command();
        let status = command
            .args([
                "commit",
                "--quiet",
                "--only",
                "--edit",
                "--message",
                draft,
                "--",
                ".",
            ])
            .status()
            .map_err(|source| Error::Spawn {
                operation: Operation::Commit,
                source,
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Failed {
                operation: Operation::Commit,
                status,
                stderr: BString::default(),
            })
        }
    }

    /// Commit an isolated index, retaining Git hooks and configured signing.
    pub(crate) fn commit_index(&self, index: &Path, message: &str) -> Result<(), Error> {
        let output = self
            .command()
            .env("GIT_INDEX_FILE", super::git::native_path(index).as_os_str())
            .env("LC_ALL", "C")
            .args(["commit", "--quiet", "--message", message])
            .output()
            .map_err(|source| Error::Spawn {
                operation: Operation::Commit,
                source,
            })?;
        if output.status.success() {
            Ok(())
        } else {
            Err(Error::Failed {
                operation: Operation::Commit,
                status: output.status,
                stderr: output.stderr.into(),
            })
        }
    }

    /// Whether a private commit index can omit refresh without changing external callbacks.
    ///
    /// Ask Git for its effective configuration, including conditional includes and
    /// command-scoped environment configuration. Hooks, signing, filesystem
    /// monitors and any uncertainty use the normal index.
    pub(crate) fn commit_can_skip_worktree_refresh(&self) -> bool {
        let Ok(config) = self
            .command()
            .args([
                "config",
                "--type=bool",
                "--get-regexp",
                "^(core\\.fsmonitor|commit\\.gpgsign|hook\\..*)$",
            ])
            .output()
        else {
            return false;
        };
        if !config.stderr.is_empty()
            || !(config.status.code() == Some(1)
                || config.status.success()
                    && config.stdout.split(|byte| *byte == b'\n').all(|line| {
                        matches!(
                            line.trim_ascii(),
                            b"" | b"core.fsmonitor false" | b"commit.gpgsign false"
                        )
                    }))
        {
            return false;
        }
        let Ok(hooks) = self
            .command()
            .args(["rev-parse", "--path-format=absolute", "--git-path", "hooks"])
            .output()
        else {
            return false;
        };
        if !hooks.status.success() || !hooks.stderr.is_empty() {
            return false;
        }
        // Git prints a native path with one trailing line ending. Do not trim
        // whitespace that may be part of the configured directory name.
        let mut path = hooks.stdout.as_slice();
        if let Some(without_lf) = path.strip_suffix(b"\n") {
            path = without_lf;
            #[cfg(windows)]
            if let Some(without_cr) = path.strip_suffix(b"\r") {
                path = without_cr;
            }
        }
        let Ok(path) = gix::path::from_bstr(path.as_bstr()) else {
            return false;
        };
        let hooks = if path.is_absolute() {
            path.into_owned()
        } else {
            self.work_dir.join(path)
        };
        for name in [
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
        ] {
            // Even non-executable hooks select compatibility mode to retain
            // Git's warnings. An empty hooksPath points at the repository root;
            // unrelated files there are not hooks.
            match std::fs::symlink_metadata(hooks.join(name)) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Ok(_) | Err(_) => return false,
            }
        }
        true
    }

    /// Execute a validated, literal list of SCM file paths.
    pub(crate) fn scm_files(
        &self,
        action: &str,
        unborn: bool,
        paths: &[std::path::PathBuf],
    ) -> Result<(), Error> {
        let mut args = vec![OsStr::new("--literal-pathspecs")];
        match action {
            "stage" => args.extend([OsStr::new("add"), OsStr::new("--all")]),
            "unstage" if unborn => args.extend([
                OsStr::new("rm"),
                OsStr::new("--cached"),
                OsStr::new("--force"),
                OsStr::new("--ignore-unmatch"),
            ]),
            "unstage" => args.extend([
                OsStr::new("restore"),
                OsStr::new("--staged"),
                OsStr::new("--source=HEAD"),
            ]),
            _ => args.extend([OsStr::new("restore"), OsStr::new("--worktree")]),
        }
        args.extend([
            OsStr::new("--pathspec-from-file=-"),
            OsStr::new("--pathspec-file-nul"),
        ]);
        let mut input = Vec::new();
        for path in paths {
            let bytes = gix::path::into_bstr(path.as_path()).map_err(|source| Error::Spawn {
                operation: Operation::Stage,
                source: io::Error::other(source),
            })?;
            input.extend_from_slice(&bytes);
            input.push(0);
        }
        let mut child = self
            .command()
            .env("LC_ALL", "C")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| Error::Spawn {
                operation: Operation::Stage,
                source,
            })?;
        let written = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing Git stdin"))
            .and_then(|mut stdin| stdin.write_all(&input));
        let output = child.wait_with_output().map_err(|source| Error::Spawn {
            operation: Operation::Stage,
            source,
        })?;
        if !output.status.success() {
            return Err(Error::Failed {
                operation: Operation::Stage,
                status: output.status,
                stderr: output.stderr.into(),
            });
        }
        written.map_err(|source| Error::Spawn {
            operation: Operation::Stage,
            source,
        })
    }

    fn success<I, S>(&self, operation: Operation, args: I) -> Result<(), Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = self.output(operation, args)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(Error::Failed {
                operation,
                status: output.status,
                stderr: output.stderr.into(),
            })
        }
    }

    fn output<I, S>(&self, operation: Operation, args: I) -> Result<Output, Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command()
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .map_err(|source| Error::Spawn { operation, source })
    }

    /// Run a read-only capability probe without exposing localized process output.
    fn probe<I, S>(&self, args: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command()
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    pub(super) fn command(&self) -> Command {
        let mut command = Command::new("git");
        remove_repository_redirects(&mut command);
        command.current_dir(self.work_dir);
        command
    }
}

/// Prevent inherited Git variables from redirecting an operation outside the discovered worktree.
fn remove_repository_redirects(command: &mut Command) {
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    ] {
        command.env_remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn redirecting_environment_is_removed_without_dropping_credentials() {
        let mut command = Command::new("git");
        command.env("GIT_DIR", PathBuf::from("elsewhere"));
        command.env("SSH_AUTH_SOCK", PathBuf::from("agent"));

        remove_repository_redirects(&mut command);

        let environment: Vec<_> = command.get_envs().collect();
        assert!(environment.contains(&(OsStr::new("GIT_DIR"), None)));
        assert!(environment.contains(&(OsStr::new("SSH_AUTH_SOCK"), Some(OsStr::new("agent")))));
    }
}
