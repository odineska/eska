//! Guarded native Git commit creation for an already prepared tree.

use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Command, Output, Stdio},
};

use gix::{
    ObjectId,
    bstr::{BStr, ByteSlice},
};

use super::{Error, Executor, Operation};

impl Executor<'_> {
    pub(crate) fn commit_index_can_skip_worktree_refresh(&self, git_dir: &Path) -> bool {
        plain_commit_metadata(git_dir)
            && self.commit_can_skip_worktree_refresh()
            && self.commit_tree_configuration_is_supported()
    }

    pub(crate) fn prepared_tree_commit_supported(&self, git_dir: &Path, message: &str) -> bool {
        canonical_message_subject(message).is_some()
            && std::env::var_os("GIT_REFLOG_ACTION").is_none()
            && self.commit_index_can_skip_worktree_refresh(git_dir)
    }

    /// Return `None` before mutation when full porcelain semantics are required.
    pub(crate) fn commit_prepared_tree(
        &self,
        tree: ObjectId,
        parent: ObjectId,
        reference: &BStr,
        git_dir: &Path,
        message: &str,
    ) -> Result<Option<ObjectId>, Error> {
        if reference.to_str().is_err()
            || !self.prepared_tree_commit_supported(git_dir, message)
            || !self.prepared_ref_transactions_available()
        {
            return Ok(None);
        }
        let Some(subject) = canonical_message_subject(message) else {
            return Ok(None);
        };
        let author = self.commit_identity("GIT_AUTHOR_IDENT")?;
        let committer = self.commit_identity("GIT_COMMITTER_IDENT")?;
        let (Ok(author), Ok(committer)) = (
            gix::actor::SignatureRef::from_bytes(author.trim_ascii()),
            gix::actor::SignatureRef::from_bytes(committer.trim_ascii()),
        ) else {
            return Ok(None);
        };
        let (Ok(author_name), Ok(author_email), Ok(committer_name), Ok(committer_email)) = (
            author.name.to_str(),
            author.email.to_str(),
            committer.name.to_str(),
            committer.email.to_str(),
        ) else {
            return Ok(None);
        };
        let identities = |command: &mut Command| {
            command
                .env("GIT_AUTHOR_NAME", author_name)
                .env("GIT_AUTHOR_EMAIL", author_email)
                .env("GIT_AUTHOR_DATE", format!("@{}", author.time))
                .env("GIT_COMMITTER_NAME", committer_name)
                .env("GIT_COMMITTER_EMAIL", committer_email)
                .env("GIT_COMMITTER_DATE", format!("@{}", committer.time));
        };
        let mut command = self.command();
        identities(&mut command);
        let output = checked(command.args([
            "commit-tree",
            &tree.to_string(),
            "-p",
            &parent.to_string(),
            "-m",
            message,
        ]))?;
        let commit = ObjectId::from_hex(output.stdout.trim_ascii()).map_err(io_error)?;
        // Match porcelain's explicit-message file. A failed ref update leaves
        // this draft and an unreachable commit, never a second commit attempt.
        let final_newline = if message.ends_with('\n') { "" } else { "\n" };
        std::fs::write(
            git_dir.join("COMMIT_EDITMSG"),
            format!("{message}{final_newline}"),
        )
        .map_err(io_error)?;
        let mut update = self.command();
        identities(&mut update);
        update.args(["update-ref", "-m", &format!("commit: {subject}"), "--stdin"]);
        self.commit_ref_transaction(&mut update, commit, parent, reference)?;
        // Porcelain also treats automatic maintenance as best effort after the
        // successful ref update; its failure must never trigger another commit.
        let _ = self
            .command()
            .args(["maintenance", "run", "--auto", "--quiet", "--detach"])
            .output();
        Ok(Some(commit))
    }

    fn commit_tree_configuration_is_supported(&self) -> bool {
        self.command()
            .args([
                "config", "--type=bool", "--get-regexp",
                "^(commit\\..*|i18n\\.commitencoding|core\\.(commentchar|commentstring)|extensions\\.refstorage|rerere\\..*)$",
            ])
            .output()
            .is_ok_and(|output| {
                output.stderr.is_empty() && (output.status.code() == Some(1)
                    || output.status.success()
                        && output.stdout.split(|byte| *byte == b'\n').all(|line| {
                            matches!(line.trim_ascii(), b"" | b"commit.gpgsign false")
                        }))
            })
    }

    fn prepared_ref_transactions_available(&self) -> bool {
        let Ok(mut child) = self
            .command()
            .args(["update-ref", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return false;
        };
        let written = child
            .stdin
            .take()
            .is_some_and(|mut stdin| stdin.write_all(b"start\nprepare\nabort\n").is_ok());
        if !written {
            let _ = child.kill();
        }
        child.wait_with_output().is_ok_and(|output| {
            written
                && output.status.success()
                && output.stderr.is_empty()
                && output.stdout == b"start: ok\nprepare: ok\nabort: ok\n"
        })
    }

    fn commit_identity(&self, name: &str) -> Result<Vec<u8>, Error> {
        checked(self.command().args(["var", name])).map(|output| output.stdout)
    }

    fn commit_ref_transaction(
        &self,
        command: &mut Command,
        commit: ObjectId,
        parent: ObjectId,
        reference: &BStr,
    ) -> Result<(), Error> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(io_error)?;
        let interaction = (|| -> io::Result<()> {
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("missing Git transaction output"))?;
            let mut stdout = BufReader::new(stdout);
            let stdin = child
                .stdin
                .as_mut()
                .ok_or_else(|| io::Error::other("missing Git transaction input"))?;
            write!(stdin, "start\nupdate HEAD {commit} {parent}\nprepare\n")?;
            stdin.flush()?;
            expect_response(&mut stdout, b"start: ok\n")?;
            expect_response(&mut stdout, b"prepare: ok\n")?;
            // The native files backend now holds HEAD.lock and the referent's
            // lock. Checking the symbolic target under those locks also rejects
            // a concurrent same-OID switch to another branch.
            let head = self
                .command()
                .args(["symbolic-ref", "--quiet", "HEAD"])
                .output()?;
            if !head.status.success()
                || head.stdout.strip_suffix(b"\n").unwrap_or(&head.stdout) != reference.as_bytes()
            {
                stdin.write_all(b"abort\n")?;
                stdin.flush()?;
                expect_response(&mut stdout, b"abort: ok\n")?;
                return Err(io::Error::other(
                    "HEAD changed before its prepared commit could be published",
                ));
            }
            stdin.write_all(b"commit\n")?;
            stdin.flush()?;
            expect_response(&mut stdout, b"commit: ok\n")
        })();
        if interaction.is_err() {
            let _ = child.kill();
        }
        drop(child.stdin.take());
        let output = child.wait_with_output().map_err(io_error)?;
        if !output.status.success() && !output.stderr.is_empty() {
            return Err(Error::Failed {
                operation: Operation::Commit,
                status: output.status,
                stderr: output.stderr.into(),
            });
        }
        interaction.map_err(io_error)?;
        if !output.status.success() {
            return Err(Error::Failed {
                operation: Operation::Commit,
                status: output.status,
                stderr: output.stderr.into(),
            });
        }
        Ok(())
    }
}

/// Accept messages unchanged by Git's default explicit-message whitespace cleanup.
fn canonical_message_subject(message: &str) -> Option<&str> {
    if message
        .chars()
        .any(|character| character.is_control() && character != '\n')
    {
        return None;
    }
    let content = message.strip_suffix('\n').unwrap_or(message);
    let mut lines = content.split('\n');
    let subject = lines.next()?;
    if subject.is_empty() || subject.trim() != subject || subject.starts_with("Signed-off-by: ") {
        return None;
    }
    if let Some(separator) = lines.next() {
        if !separator.is_empty() {
            return None;
        }
        let mut previous_empty = true;
        for line in lines {
            if line.trim_end() != line || line.is_empty() && previous_empty {
                return None;
            }
            previous_empty = line.is_empty();
        }
        if previous_empty {
            return None;
        }
    }
    Some(subject)
}

fn plain_commit_metadata(git_dir: &Path) -> bool {
    // Porcelain cleans up sequencer/merge state, learns rerere resolutions and
    // can apply MERGE_AUTOSTASH after publishing. Preserve those workflows in
    // the full compatibility path, including shared linked-worktree metadata.
    [
        "commondir",
        "sequencer",
        "rebase-apply",
        "rebase-merge",
        "rr-cache",
        "MERGE_RR",
        "MERGE_HEAD",
        "MERGE_LABELS",
        "MERGE_MSG",
        "MERGE_MODE",
        "SQUASH_MSG",
        "MERGE_AUTOSTASH",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "REBASE_HEAD",
        "AUTO_MERGE",
    ]
    .into_iter()
    .all(|name| {
        std::fs::symlink_metadata(git_dir.join(name))
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    })
}

fn checked(command: &mut Command) -> Result<Output, Error> {
    let output = command.output().map_err(io_error)?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(Error::Failed {
            operation: Operation::Commit,
            status: output.status,
            stderr: output.stderr.into(),
        })
    }
}

fn expect_response(reader: &mut impl BufRead, expected: &[u8]) -> io::Result<()> {
    let mut response = Vec::new();
    reader.read_until(b'\n', &mut response)?;
    if response == expected {
        Ok(())
    } else {
        Err(io::Error::other(
            "Git did not acknowledge the reference transaction",
        ))
    }
}

fn io_error(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error {
    Error::Spawn {
        operation: Operation::Commit,
        source: io::Error::other(source),
    }
}
