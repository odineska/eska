//! Selective ordinary-file staging with a streaming index rewrite.

use super::{
    command::Executor,
    index_stream::{Reader, Record},
    repository::{Head, Repository},
};
use gix::{
    bstr::{BString, ByteSlice},
    index::entry::{Flags, Mode, Stage, Stat},
};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Stdio,
};

struct Update {
    stat: Stat,
    mode: Mode,
    id: gix::hash::ObjectId,
}

pub(super) fn try_stage(
    repo: &Repository,
    index: &gix::index::State,
    paths: &[PathBuf],
    keys: &[BString],
    config: &gix::config::File,
    checksum: gix::hash::ObjectId,
) -> io::Result<bool> {
    if !supported(repo, index, paths, keys, config)? {
        return Ok(false);
    }
    let mut lock = repo
        .lock_index()
        .map_err(|_| io::Error::other("index locked"))?;
    let Some(reader) = Reader::open(&repo.index_path(), repo.inner.object_hash())? else {
        return Ok(false);
    };
    if reader.checksum() != checksum {
        return Err(io::Error::other("index changed during preflight"));
    }
    let Some(extensions) = read_extensions(reader)? else {
        return Ok(false);
    };
    let before = paths
        .iter()
        .map(|path| file_stat(&repo.work_dir().join(path)))
        .collect::<io::Result<Vec<_>>>()?;
    let ids = hash_paths(&Executor::new(repo.work_dir()), keys)?;
    if ids.len() != paths.len() {
        return Err(io::Error::other("invalid hash-object reply"));
    }
    let file_mode = config
        .boolean("core.fileMode")
        .map_err(io::Error::other)?
        .unwrap_or(true);
    let mut updates = BTreeMap::new();
    for (((path, key), (stat, executable)), id) in paths.iter().zip(keys).zip(before).zip(ids) {
        if file_stat(&repo.work_dir().join(path))? != (stat, executable) {
            return Err(io::Error::other("worktree changed while hashing"));
        }
        let mode = if file_mode {
            if executable {
                Mode::FILE_EXECUTABLE
            } else {
                Mode::FILE
            }
        } else {
            index
                .entry_by_path(key.as_ref())
                .map_or(Mode::FILE, |entry| entry.mode)
        };
        updates.insert(key.clone(), Update { stat, mode, id });
    }
    let additions = keys
        .iter()
        .filter(|key| index.entry_by_path(key.as_ref()).is_none())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    if let Err(error) = rewrite(repo, &mut lock, checksum, &updates, &additions, extensions) {
        if error.kind() == io::ErrorKind::Unsupported {
            return Ok(false);
        }
        return Err(error);
    }
    // File metadata is checked once more after writing the index; no stat entry
    // can claim bytes read before a concurrent worktree edit.
    for (path, key) in paths.iter().zip(keys) {
        if file_stat(&repo.work_dir().join(path))?.0 != updates[key].stat {
            return Err(io::Error::other("worktree changed before index commit"));
        }
    }
    lock.flush()?;
    lock.commit().map_err(io::Error::other)?;
    Ok(true)
}

type Extensions = Vec<([u8; 4], Vec<u8>)>;

// Consume the preflight reader so Windows can replace the index when the lock commits.
fn read_extensions(mut reader: Reader) -> io::Result<Option<Extensions>> {
    let mut record = Record::default();
    while reader.next_entry(&mut record)? {}
    let mut extensions = Vec::new();
    while let Some((signature, size)) = reader.next_extension_header()? {
        if !matches!(&signature, b"TREE" | b"IEOT" | b"EOIE") || size > 8 * 1024 * 1024 {
            return Ok(None);
        }
        let data = reader.extension_bytes(size)?;
        if signature == *b"IEOT" && ieot_blocks(&data).is_err() {
            return Ok(None);
        }
        extensions.push((signature, data));
    }
    Ok(Some(extensions))
}

fn unstage_config_supported(
    repo: &Repository,
    config: &gix::config::File,
) -> Result<bool, serde_json::Value> {
    use serde_json::json;
    let ordinary_index = [
        "core.sparseCheckout",
        "core.precomposeUnicode",
        "index.skipHash",
        "index.sparse",
    ]
    .iter()
    .all(|key| {
        config
            .boolean(*key)
            .is_ok_and(|setting| setting != Some(true))
    }) && [
        "index.version",
        "index.threads",
        "core.sharedRepository",
        "core.fsyncMethod",
    ]
    .iter()
    .all(|key| config.string(*key).is_none())
        && [
            "GIT_INDEX_FILE",
            "GIT_INDEX_VERSION",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
        ]
        .iter()
        .all(|key| std::env::var_os(key).is_none());
    Ok(ordinary_index
        && configuration_allows_streaming(config, true)
        && hooks_allow_streaming(repo, config).map_err(|_| json!("index"))?)
}

// Win32 short names, alternate streams and normalized suffixes depend on the volume.
fn uncertain_component(name: &[u8]) -> bool {
    name.contains(&b'~')
        || name.contains(&b':')
        || name.contains(&b'\\')
        || name.ends_with(b".")
        || name.ends_with(b" ")
}

// Git index and tree names are byte-exact. On a folding worktree also rule out
// a differently spelled file or directory at every component of the selection.
fn ambiguous_component(selected: &[u8], other: &[u8]) -> bool {
    if selected == other {
        return false;
    }
    if uncertain_component(selected) || uncertain_component(other) {
        return true;
    }
    if selected.is_ascii() && other.is_ascii() {
        return selected.eq_ignore_ascii_case(other);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{
            CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringOrdinal,
        };
        let (Ok(left), Ok(right)) = (std::str::from_utf8(selected), std::str::from_utf8(other))
        else {
            return true;
        };
        let left: Vec<_> = left.encode_utf16().collect();
        let right: Vec<_> = right.encode_utf16().collect();
        let (Ok(left_len), Ok(right_len)) = (i32::try_from(left.len()), i32::try_from(right.len()))
        else {
            return true;
        };
        // Both buffer lengths are exact and they live for the synchronous call.
        let order =
            unsafe { CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) };
        !matches!(order, CSTR_LESS_THAN | CSTR_GREATER_THAN)
    }
    #[cfg(not(windows))]
    {
        true
    } // Unknown filesystem folding rules.
}

fn ambiguous_index_path(selected: &[u8], other: &[u8]) -> bool {
    let mut selected = selected.split(|b| *b == b'/');
    let mut other = other.split(|b| *b == b'/');
    loop {
        match (selected.next(), other.next()) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => return ambiguous_component(a, b),
            (None, None) => return false,
            _ => return true, // File/directory conflict.
        }
    }
}

fn ordinary_unstage_index(index: &gix::index::State) -> bool {
    !index.is_sparse()
        && index.link().is_none()
        && index
            .entries()
            .iter()
            .all(|e| e.stage() == Stage::Unconflicted)
}

fn unique_index_spelling(index: &gix::index::State, key: &[u8]) -> Result<bool, serde_json::Value> {
    if key.split(|b| *b == b'/').any(uncertain_component) {
        return Ok(false);
    }
    let mut exact = 0;
    for entry in index.entries() {
        let name = entry.path(index).as_bytes();
        if name == key {
            exact += 1;
        } else if ambiguous_index_path(key, name) {
            return Ok(false);
        }
    }
    if exact != 1 {
        return Err(serde_json::json!("stale_status"));
    }
    Ok(true)
}

fn head_blob_for_unstage(
    repo: &Repository,
    expected_head: gix::ObjectId,
    path: &Path,
    key: &[u8],
    folding: bool,
) -> Result<Option<(Mode, gix::ObjectId)>, serde_json::Value> {
    use serde_json::json;
    let tree = repo
        .inner
        .find_commit(expected_head)
        .and_then(|commit| commit.tree())
        .map_err(|_| json!("head"))?;
    if folding && ambiguous_head_path(tree.clone(), key)? {
        return Ok(None);
    }
    let old = tree
        .lookup_entry_by_path(path)
        .map_err(|_| json!("head"))?
        .ok_or_else(|| json!("stale_status"))?;
    let mode = match old.mode().value() {
        0o100_644 => Mode::FILE,
        0o100_755 => Mode::FILE_EXECUTABLE,
        _ => return Ok(None),
    };
    Ok(Some((mode, old.object_id())))
}

fn ambiguous_head_path(mut tree: gix::Tree<'_>, key: &[u8]) -> Result<bool, serde_json::Value> {
    use serde_json::json;
    let mut components = key.split(|b| *b == b'/').peekable();
    while let Some(component) = components.next() {
        let mut exact = None;
        for entry in tree.iter() {
            let entry = entry.map_err(|_| json!("head"))?;
            let name = entry.filename().as_bytes();
            if ambiguous_component(component, name) {
                return Ok(true);
            }
            if component == name {
                if exact.is_some() {
                    return Ok(true);
                }
                exact = Some(entry.id());
            }
        }
        let id = exact.ok_or_else(|| json!("stale_status"))?;
        if components.peek().is_some() {
            tree = id
                .object()
                .map_err(|_| json!("head"))?
                .try_into_tree()
                .map_err(|_| json!("head"))?;
        }
    }
    Ok(false)
}

/// Compare the clicked HEAD and stage-zero entry while holding the real index lock.
/// Retain every other record; resetting stat avoids claiming that HEAD matches the working file.
pub(super) fn unstage_modified(
    repo: &Repository,
    path: &Path,
    expected_head: gix::ObjectId,
    expected_ref: Option<&str>,
    expected_blob: gix::ObjectId,
    expected_mode: u32,
) -> Result<bool, serde_json::Value> {
    use serde_json::json;
    let config = repo.status_config().map_err(|_| json!("status"))?;
    if !unstage_config_supported(repo, &config)? {
        return Ok(false);
    }
    let mut lock = repo.lock_index().map_err(|_| json!("index_locked"))?;
    repo.check_index_size().map_err(|_| json!("index"))?;
    let folding = config
        .boolean("core.ignoreCase")
        .map_err(|_| json!("status"))?
        .unwrap_or(false)
        || cfg!(windows);
    if folding && expected_ref.is_none() {
        return Ok(false);
    }
    let worktree = repo.work_dir().join(path);
    let index = repo.inner.index_or_empty().map_err(|_| json!("index"))?;
    super::scm_bridge::validate_path(repo, Some(&index), path)?;
    let Ok(worktree_stat) = file_stat(&worktree) else {
        return Ok(false);
    };
    if !ordinary_unstage_index(&index) {
        return Ok(false);
    }
    let key = gix::path::into_bstr(path).map_err(|_| json!("path"))?;
    let key = gix::path::to_unix_separators_on_windows(key);
    if folding && !unique_index_spelling(&index, key.as_ref())? {
        return Ok(false);
    }
    let entry = index
        .entry_by_path(key.as_ref())
        .ok_or_else(|| json!("stale_status"))?;
    if entry
        .flags
        .intersects(Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE | Flags::ASSUME_VALID)
    {
        return Ok(false);
    }
    let head = repo.head().map_err(|_| json!("head"))?;
    if !selected_head_matches(&head, expected_head, expected_ref)
        || !matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
        || entry.id != expected_blob
        || entry.mode.bits() != expected_mode
    {
        return Err(json!("stale_status"));
    }
    let Some((mode, original)) =
        head_blob_for_unstage(repo, expected_head, path, key.as_ref(), folding)?
    else {
        return Ok(false);
    };
    if original == entry.id && mode == entry.mode {
        return Err(json!("stale_status"));
    }
    let error = |_| json!("index");
    let Some(reader) = Reader::open(&repo.index_path(), repo.inner.object_hash()).map_err(error)?
    else {
        return Ok(false);
    };
    let checksum = reader.checksum();
    if index.checksum() != Some(checksum) {
        return Err(json!("stale_status"));
    }
    let Some(extensions) = read_extensions(reader).map_err(error)? else {
        return Ok(false);
    };
    let updates = BTreeMap::from([(
        key.into_owned(),
        Update {
            stat: Stat::default(),
            mode,
            id: original,
        },
    )]);
    if let Err(err) = rewrite(
        repo,
        &mut lock,
        checksum,
        &updates,
        &std::collections::BTreeSet::default(),
        extensions,
    ) {
        if err.kind() == io::ErrorKind::Unsupported {
            return Ok(false);
        }
        return Err(json!("index"));
    }
    if repo.head().map_err(|_| json!("head"))? != head {
        return Err(json!("stale_status"));
    }
    if file_stat(&worktree).ok() != Some(worktree_stat) {
        return Err(json!("stale_status"));
    }
    lock.flush().map_err(error)?;
    lock.commit().map_err(|_| json!("mutation"))?;
    Ok(true)
}
fn selected_head_matches(
    head: &Head,
    expected_id: gix::ObjectId,
    expected_ref: Option<&str>,
) -> bool {
    let target: &[u8] = match head {
        Head::Attached { reference, .. } => reference.as_slice(),
        Head::Detached { .. } => b"HEAD",
        Head::Unborn { .. } => return false,
    };
    head.id() == Some(expected_id) && expected_ref.is_none_or(|name| name.as_bytes() == target)
}

fn supported(
    repo: &Repository,
    index: &gix::index::State,
    paths: &[PathBuf],
    keys: &[BString],
    config: &gix::config::File,
) -> io::Result<bool> {
    if !configuration_allows_streaming(config, false) || !hooks_allow_streaming(repo, config)? {
        return Ok(false);
    }
    if paths.len() > 512
        || !config
            .boolean("core.autocrlf")
            .is_ok_and(|value| value != Some(true))
        || config
            .string("core.autocrlf")
            .is_some_and(|value| value.eq_ignore_ascii_case(b"input"))
    {
        return Ok(false);
    }
    for key in keys {
        let Some(entry) = index.entry_by_path(key.as_ref()) else {
            continue;
        };
        if entry.stage() != Stage::Unconflicted
            || !matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
            || entry
                .flags
                .intersects(Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE | Flags::ASSUME_VALID)
        {
            return Ok(false);
        }
    }
    for path in paths {
        match std::fs::symlink_metadata(repo.work_dir().join(path)) {
            Ok(meta) if meta.is_file() && !meta.is_symlink() => {}
            _ => return Ok(false),
        }
    }
    for entry in index.entries() {
        let key = entry.path(index);
        if key.rsplit(|byte| *byte == b'/').next() == Some(b".gitattributes") {
            let path = gix::path::from_bstr(key).map_err(io::Error::other)?;
            if !std::fs::symlink_metadata(repo.work_dir().join(path))
                .is_ok_and(|meta| meta.is_file() && !meta.is_symlink())
            {
                return Ok(false);
            }
        }
    }
    let mut attributes = repo
        .inner
        .attributes_only(
            index,
            gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
        )
        .map_err(io::Error::other)?;
    let mut outcome = gix::attrs::search::Outcome::default();
    for path in paths {
        attributes
            .at_path(path, None)
            .map_err(io::Error::other)?
            .matching_attributes(&mut outcome);
        // Git's automatic text conversion consults the old indexed blob. The
        // standalone hash plumbing has no such index context.
        if outcome.iter().any(|attribute| {
            matches!(
                attribute.assignment.name.as_str(),
                "text" | "eol" | "crlf" | "working-tree-encoding" | "ident"
            ) && !matches!(
                attribute.assignment.state,
                gix::attrs::StateRef::Unspecified | gix::attrs::StateRef::Unset
            )
        }) {
            return Ok(false);
        }
        outcome.reset();
    }
    Ok(true)
}

fn configuration_allows_streaming(config: &gix::config::File, allow_empty_global: bool) -> bool {
    // Native Git owns durability, monitor and automatic index-format policies.
    // Environment-only configuration is intentionally not interpreted by gix.
    if !environment_allows_streaming(allow_empty_global) {
        return false;
    }
    if config
        .string("core.fsync")
        .is_some_and(|value| value.as_slice() != b"none")
    {
        return false;
    }
    ["core.fsmonitor", "core.splitIndex", "core.untrackedCache"]
        .iter()
        .all(|key| {
            config.string(*key).is_none()
                || config.boolean(*key).is_ok_and(|value| value == Some(false))
        })
}

fn environment_allows_streaming(allow_empty_global: bool) -> bool {
    if std::env::var_os("GIT_CONFIG_GLOBAL").is_some_and(|path| {
        !(allow_empty_global
            && ((cfg!(unix) && path == "/dev/null") || (cfg!(windows) && path == "NUL")))
    }) {
        return false;
    }
    if ["GIT_CONFIG_PARAMETERS", "GIT_CONFIG_SYSTEM"]
        .iter()
        .any(|name| std::env::var_os(name).is_some())
    {
        return false;
    }
    let Some(count) = std::env::var_os("GIT_CONFIG_COUNT") else {
        return true;
    };
    let Some(count) = count
        .to_str()
        .and_then(|count| count.parse::<usize>().ok())
        .filter(|count| *count <= 1024)
    else {
        return false;
    };
    (0..count).all(|index| {
        let Ok(key) = std::env::var(format!("GIT_CONFIG_KEY_{index}")) else {
            return false;
        };
        let key = key.to_ascii_lowercase();
        ![
            "core.",
            "filter.",
            "index.",
            "extensions.",
            "include.",
            "includeif.",
            "hook.",
        ]
        .iter()
        .any(|prefix| key.starts_with(prefix))
    })
}

fn hooks_allow_streaming(repo: &Repository, config: &gix::config::File) -> io::Result<bool> {
    // Configured commands exist independently of core.hooksPath. Keep native
    // handling of multi-valued events, resets and enabled flags.
    if config.sections_by_name("hook").is_some_and(|mut sections| {
        sections.any(|section| {
            section
                .body()
                .values("event")
                .iter()
                .any(|event| event.as_slice() == b"post-index-change")
        })
    }) {
        return Ok(false);
    }
    let hooks = if let Some(path) = config.string("core.hooksPath") {
        // Tilde expansion and inherited platform paths belong to native Git.
        if path.starts_with(b"~") {
            return Ok(false);
        }
        let path = gix::path::from_bstr(path.as_bstr()).map_err(io::Error::other)?;
        if path.is_absolute() {
            path.into_owned()
        } else {
            repo.work_dir().join(path)
        }
    } else {
        repo.inner.common_dir().join("hooks")
    };
    match std::fs::symlink_metadata(hooks.join("post-index-change")) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn file_stat(path: &Path) -> io::Result<(Stat, bool)> {
    let meta = gix::index::fs::Metadata::from_path_no_follow(path)?;
    if !meta.is_file() || meta.is_symlink() {
        return Err(io::Error::other("selected file changed type"));
    }
    Ok((
        Stat::from_fs(&meta).map_err(io::Error::other)?,
        meta.is_executable(),
    ))
}

fn hash_paths(executor: &Executor<'_>, keys: &[BString]) -> io::Result<Vec<gix::hash::ObjectId>> {
    let mut input = Vec::new();
    for key in keys {
        input.push(b'"');
        for byte in key.as_slice() {
            match *byte {
                b'"' | b'\\' => {
                    input.push(b'\\');
                    input.push(*byte);
                }
                32..=126 => input.push(*byte),
                _ => {
                    input.push(b'\\');
                    input.push(b'0' + (*byte >> 6));
                    input.push(b'0' + ((*byte >> 3) & 7));
                    input.push(b'0' + (*byte & 7));
                }
            }
        }
        input.extend_from_slice(b"\"\n");
    }
    let mut child = executor
        .command()
        .args(["hash-object", "-w", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing Git stdin"))?;
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let mut stdin = stdin;
            stdin.write_all(&input)
        });
        let output = child.wait_with_output();
        let written = writer
            .join()
            .map_err(|_| io::Error::other("Git input writer panicked"))?;
        written?;
        output
    })?;
    if !output.status.success() {
        return Err(io::Error::other("Git hashing failed"));
    }
    output
        .stdout
        .lines()
        .map(|line| gix::hash::ObjectId::from_hex(line.trim_ascii()).map_err(io::Error::other))
        .collect()
}

fn rewrite(
    repo: &Repository,
    lock: &mut gix::lock::File,
    checksum: gix::hash::ObjectId,
    updates: &BTreeMap<BString, Update>,
    additions: &std::collections::BTreeSet<BString>,
    extensions: Vec<([u8; 4], Vec<u8>)>,
) -> io::Result<()> {
    let Some(mut reader) = Reader::open(&repo.index_path(), repo.inner.object_hash())? else {
        return Err(io::Error::other("index disappeared"));
    };
    if reader.checksum() != checksum {
        return Err(io::Error::other("index changed while hashing"));
    }
    let blocks = extensions
        .iter()
        .find(|(signature, _)| signature == b"IEOT")
        .map(|(_, data)| ieot_blocks(data))
        .transpose()?;
    let mut out = DigestWriter {
        out: std::io::BufWriter::new(lock),
        hasher: gix::hash::hasher(repo.inner.object_hash()),
        count: 0,
    };
    let ieot = write_entries(&mut reader, &mut out, updates, additions, blocks)?;
    let offset = u32::try_from(out.count).map_err(io::Error::other)?;
    let mut prior = Vec::new();
    let mut eoie = false;
    for (signature, data) in extensions {
        if signature == *b"EOIE" {
            eoie = true;
            continue;
        }
        if signature == *b"IEOT" {
            let size = u32::try_from(ieot.len()).map_err(io::Error::other)?;
            out.write_all(&signature)?;
            out.write_all(&size.to_be_bytes())?;
            out.write_all(&ieot)?;
            prior.push((signature, size));
        } else if signature == *b"TREE" {
            let mut tree =
                gix::index::extension::tree::decode(&data, repo.inner.object_hash(), None)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::Unsupported, "unsupported cache-tree")
                    })?;
            for key in updates.keys() {
                invalidate_tree(&mut tree, key);
            }
            let start = out.count;
            tree.write_to(&mut out)?;
            prior.push((
                signature,
                u32::try_from(out.count - start - 8).map_err(io::Error::other)?,
            ));
        } else {
            let size = u32::try_from(data.len()).map_err(io::Error::other)?;
            out.write_all(&signature)?;
            out.write_all(&size.to_be_bytes())?;
            out.write_all(&data)?;
            prior.push((signature, size));
        }
    }
    if eoie {
        gix::index::extension::end_of_index_entry::write_to(
            &mut out,
            repo.inner.object_hash(),
            offset,
            prior,
        )
        .map_err(io::Error::other)?;
    }
    let checksum = out.hasher.try_finalize().map_err(io::Error::other)?;
    out.out.write_all(checksum.as_bytes())?;
    out.out.flush()
}

fn ieot_blocks(data: &[u8]) -> io::Result<u32> {
    if data.len() < 12 || !(data.len() - 4).is_multiple_of(8) || data[..4] != 1u32.to_be_bytes() {
        return Err(io::Error::other("invalid index offset table"));
    }
    u32::try_from((data.len() - 4) / 8).map_err(io::Error::other)
}

fn write_entries<W: Write>(
    reader: &mut Reader,
    out: &mut DigestWriter<W>,
    updates: &BTreeMap<BString, Update>,
    additions: &std::collections::BTreeSet<BString>,
    blocks: Option<u32>,
) -> io::Result<Vec<u8>> {
    let source_seconds = reader
        .timestamp()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let total = reader
        .entry_count()
        .checked_add(u32::try_from(additions.len()).map_err(io::Error::other)?)
        .ok_or_else(|| io::Error::other("too many index entries"))?;
    out.write_all(b"DIRC")?;
    out.write_all(&reader.version().to_be_bytes())?;
    out.write_all(&total.to_be_bytes())?;
    let block_size = blocks.map_or(u32::MAX, |blocks| total.div_ceil(blocks).max(1));
    let mut offsets = Vec::new();
    let mut emitted = 0u32;
    let mut pending = additions.iter().peekable();
    let mut record = Record::default();
    let mut changed = 0;
    while reader.next_entry(&mut record)? {
        while pending
            .peek()
            .is_some_and(|key| key.as_slice() < record.path())
        {
            let key = pending
                .next()
                .ok_or_else(|| io::Error::other("missing pending entry"))?;
            let raw = added_record(key, &updates[key]);
            emit_entry(out, &raw, block_size, &mut emitted, &mut offsets)?;
            changed += 1;
        }
        if let Some(update) = updates.get(record.path()) {
            update_record(record.bytes_mut(), update);
            changed += 1;
        } else {
            let seconds =
                u32::from_be_bytes(record.bytes()[8..12].try_into().map_err(io::Error::other)?);
            // Advancing the timestamp must not turn an untouched racy stat
            // entry into a trusted cache hit.
            if u64::from(seconds) >= source_seconds {
                record.bytes_mut()[36..40].fill(0);
            }
        }
        emit_entry(out, record.bytes(), block_size, &mut emitted, &mut offsets)?;
    }
    for key in pending {
        emit_entry(
            out,
            &added_record(key, &updates[key]),
            block_size,
            &mut emitted,
            &mut offsets,
        )?;
        changed += 1;
    }
    if changed != updates.len() || emitted != total {
        return Err(io::Error::other("selected index entries changed"));
    }
    let mut data = 1u32.to_be_bytes().to_vec();
    for (offset, count) in offsets {
        data.extend_from_slice(&offset.to_be_bytes());
        data.extend_from_slice(&count.to_be_bytes());
    }
    Ok(data)
}

fn emit_entry<W: Write>(
    out: &mut DigestWriter<W>,
    raw: &[u8],
    block_size: u32,
    emitted: &mut u32,
    offsets: &mut Vec<(u32, u32)>,
) -> io::Result<()> {
    if emitted.is_multiple_of(block_size) {
        offsets.push((u32::try_from(out.count).map_err(io::Error::other)?, 0));
    }
    if let Some((_, count)) = offsets.last_mut() {
        *count += 1;
    }
    out.write_all(raw)?;
    *emitted += 1;
    Ok(())
}

fn added_record(key: &[u8], update: &Update) -> Vec<u8> {
    let fixed = 42 + update.id.as_bytes().len();
    let mut raw = vec![0; (fixed + key.len() + 1).next_multiple_of(8)];
    update_record(&mut raw, update);
    let flags = u16::try_from(key.len().min(0xfff)).unwrap_or(0xfff);
    raw[fixed - 2..fixed].copy_from_slice(&flags.to_be_bytes());
    raw[fixed..fixed + key.len()].copy_from_slice(key);
    raw
}

fn update_record(record: &mut [u8], update: &Update) {
    let stat = update.stat;
    let numbers = [
        stat.ctime.secs,
        stat.ctime.nsecs,
        stat.mtime.secs,
        stat.mtime.nsecs,
        stat.dev,
        stat.ino,
        update.mode.bits(),
        stat.uid,
        stat.gid,
        stat.size,
    ];
    for (target, number) in record[..40].as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        target.copy_from_slice(&number.to_be_bytes());
    }
    record[40..40 + update.id.as_bytes().len()].copy_from_slice(update.id.as_bytes());
}

fn invalidate_tree(tree: &mut gix::index::extension::Tree, key: &[u8]) {
    tree.num_entries = None;
    if let Some(position) = key.iter().position(|byte| *byte == b'/') {
        let (directory, rest) = key.split_at(position);
        if let Ok(child) = tree
            .children
            .binary_search_by(|child| child.name.as_slice().cmp(directory))
        {
            invalidate_tree(&mut tree.children[child], &rest[1..]);
        }
    }
}

struct DigestWriter<W> {
    out: W,
    hasher: gix::hash::Hasher,
    count: u64,
}
impl<W: Write> Write for DigestWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.out.write(bytes)?;
        self.hasher.update(&bytes[..count]);
        self.count += count as u64;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
