//! Exact tracked-path index updates without porcelain pathspec traversal.

use super::command::{Error, Executor, Operation};
use std::{io, io::Write, path::PathBuf, process::Stdio};

impl Executor<'_> {
    /// Update only previously validated tracked paths. Git owns conversion filters,
    /// stat-cache, conflict resolution, cache-tree invalidation and index locking.
    /// Untracked selections use porcelain instead, retaining ignore/sparse checks.
    pub(super) fn stage_tracked_paths(&self, paths: &[PathBuf]) -> Result<(), Error> {
        let error = |source| Error::Spawn {
            operation: Operation::Stage,
            source,
        };
        let mut input = Vec::new();
        for path in paths {
            let bytes = gix::path::into_bstr(path.as_path())
                .map_err(|source| error(io::Error::other(source)))?;
            input.extend_from_slice(&bytes);
            input.push(0);
        }
        let mut child = self
            .command()
            .env("LC_ALL", "C")
            .args(["update-index", "--add", "--remove", "-z", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(error)?;
        let written = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing Git stdin"))
            .and_then(|mut stdin| stdin.write_all(&input));
        let output = child.wait_with_output().map_err(error)?;
        if !output.status.success() {
            return Err(Error::Failed {
                operation: Operation::Stage,
                status: output.status,
                stderr: output.stderr.into(),
            });
        }
        written.map_err(error)
    }
}

/// Read only entries needed by an exact file batch, with bounded scratch
/// storage. Unsupported index layouts return `None` before any mutation.
pub(super) fn read_selected_index(
    repo: &gix::Repository,
    paths: &[gix::bstr::BString],
) -> io::Result<Option<(gix::index::File, gix::hash::ObjectId)>> {
    let Some(mut reader) =
        super::index_stream::Reader::open(&repo.index_path(), repo.object_hash())?
    else {
        return Ok(None);
    };
    let timestamp = reader.timestamp();
    let checksum = reader.checksum();
    let mut projected = b"DIRC".to_vec();
    projected.extend_from_slice(&reader.version().to_be_bytes());
    projected.extend_from_slice(&0u32.to_be_bytes());
    let mut wanted = paths.iter().map(|path| path.as_slice()).collect::<Vec<_>>();
    wanted.sort_unstable();
    wanted.dedup();
    // Lexical neighbors such as `foo.bar` can sort between a tracked ancestor
    // `foo` and a selected leaf `foo/file`. Look up exact ancestor names.
    let mut needed = wanted.clone();
    for path in &wanted {
        needed.extend(
            path.iter()
                .enumerate()
                .filter_map(|(position, byte)| (*byte == b'/').then_some(&path[..position])),
        );
    }
    needed.sort_unstable();
    needed.dedup();
    let mut count = 0u32;
    let mut record = super::index_stream::Record::default();
    while reader.next_entry(&mut record)? {
        let key = record.path();
        // A new file replacing an indexed directory needs Git's D/F orchestration.
        if key.iter().enumerate().any(|(position, byte)| {
            *byte == b'/' && wanted.binary_search(&&key[..position]).is_ok()
        }) {
            return Ok(None);
        }
        if needed.binary_search(&key).is_ok()
            || matches!(
                key.rsplit(|byte| *byte == b'/').next(),
                Some(b".gitattributes" | b".gitignore")
            )
        {
            projected.extend_from_slice(record.bytes());
            count += 1;
        }
    }
    while let Some((signature, size)) = reader.next_extension_header()? {
        if !signature[0].is_ascii_uppercase() {
            return Ok(None);
        }
        reader.skip_extension(size)?;
    }
    projected[8..12].copy_from_slice(&count.to_be_bytes());
    projected.resize(projected.len() + repo.object_hash().len_in_bytes(), 0);
    let (state, _) = gix::index::State::from_bytes(
        &projected,
        timestamp.into(),
        repo.object_hash(),
        gix::index::decode::Options::default(),
    )
    .map_err(io::Error::other)?;
    Ok(Some((
        gix::index::File::from_state(state, repo.index_path()),
        checksum,
    )))
}

#[derive(Clone)]
struct NoSubmodules;
impl gix::status::plumbing::index_as_worktree::traits::SubmoduleStatus for NoSubmodules {
    type Output = gix::submodule::Status;
    fn status(
        &mut self,
        _: &gix::index::Entry,
        _: &gix::bstr::BStr,
    ) -> gix::Result<Option<Self::Output>> {
        Err(gix::Error::from_error(io::Error::other(
            "submodule in exact file selection",
        )))
    }
}

/// The high-level status iterator eagerly resolves all submodules and thereby
/// loads the complete index even for an explicit index projection. File-only
/// staging uses its same comparison engine with a rejecting submodule provider.
pub(super) fn selected_changes(
    repo: &gix::Repository,
    index: &gix::index::State,
    patterns: Vec<gix::bstr::BString>,
) -> gix::Result<Vec<gix::status::Item>> {
    let mut recorder = gix::status::plumbing::index_as_worktree_with_renames::Recorder::default();
    repo.index_worktree_status(
        index,
        patterns,
        &mut recorder,
        gix::status::plumbing::index_as_worktree::traits::FastEq,
        NoSubmodules,
        &mut gix::progress::Discard,
        &std::sync::atomic::AtomicBool::default(),
        gix::status::index_worktree::Options::default(),
    )?;
    Ok(recorder
        .records
        .into_iter()
        .map(|entry| gix::status::Item::IndexWorktree(entry.into()))
        .collect())
}

/// Validate new leaves against Git's ignore stack before the entire batch mutates.
/// Ambiguous tracked replacements and sparse/case-folding policies use porcelain.
pub(super) fn new_paths(
    repo: &super::repository::Repository,
    index: &gix::index::State,
    paths: &[PathBuf],
    keys: &[gix::bstr::BString],
) -> Result<Option<Vec<gix::bstr::BString>>, serde_json::Value> {
    use serde_json::json;
    let missing = keys
        .iter()
        .filter(|key| index.entry_by_path(key.as_ref()).is_none())
        .cloned()
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(Some(missing));
    }
    let config = repo.status_config().map_err(|_| json!("status"))?;
    if [
        "core.sparseCheckout",
        "core.ignoreCase",
        "core.precomposeUnicode",
    ]
    .iter()
    .any(|key| !config.boolean(*key).is_ok_and(|value| value != Some(true)))
    {
        return Ok(None);
    }
    let mut configured = repo.inner.clone();
    if let Some(value) = config.string("core.excludesFile") {
        let mut snapshot = configured.config_snapshot_mut();
        snapshot
            .set_value(&gix::config::tree::Core::EXCLUDES_FILE, value)
            .and_then(|_| snapshot.commit())
            .map_err(|_| json!("status"))?;
    }
    let mut excludes = configured
        .excludes(
            index,
            None,
            gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
        )
        .map_err(|_| json!("status"))?;
    for (path, key) in paths.iter().zip(keys) {
        if !missing.contains(key) {
            continue;
        }
        if index.entries().iter().any(|entry| {
            key.strip_prefix::<[u8]>(entry.path(index).as_ref())
                .is_some_and(|rest| rest.starts_with(b"/"))
        }) {
            return Ok(None);
        }
        if !std::fs::symlink_metadata(repo.work_dir().join(path))
            .is_ok_and(|meta| meta.is_file() || meta.is_symlink())
        {
            return Ok(None);
        }
        if excludes
            .at_path(path, None)
            .map_err(|_| json!("status"))?
            .is_excluded()
        {
            return Err(json!("stale_status"));
        }
    }
    Ok(Some(missing))
}
