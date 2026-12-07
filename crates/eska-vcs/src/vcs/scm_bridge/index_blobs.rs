use super::{Reply, repository, validate_path};
use base64::{Engine, engine::general_purpose::STANDARD};
use gix::index::entry::{Flags, Mode, Stage};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_INDEX: usize = 64 * 1024 * 1024;
const MAX_BLOB: u64 = 64 * 1024;

/// Resolve paths and compute the receipt from the very same index bytes.
pub(super) fn read(start: &Path, input: impl Read) -> Reply {
    let mut request = Vec::new();
    input
        .take(131_073)
        .read_to_end(&mut request)
        .map_err(|_| json!("input"))?;
    if request.len() > 131_072 {
        return Err(json!("paths_limit"));
    }
    let paths: Vec<PathBuf> = serde_json::from_slice(&request).map_err(|_| json!("paths"))?;
    if paths.is_empty()
        || paths.len() > 32
        || paths.iter().collect::<HashSet<_>>().len() != paths.len()
    {
        return Err(json!("paths_limit"));
    }
    let repo = repository(start)?;
    let git_dir = repo.work_dir().join(".git");
    let index_path = git_dir.join("index");
    let unsupported = || json!({"handled":false});
    if start.canonicalize().ok().as_deref() != repo.work_dir().canonicalize().ok().as_deref()
        || repo.git_dir() != git_dir
        || repo.index_path() != index_path
        || !fs::symlink_metadata(&git_dir).is_ok_and(|m| m.is_dir())
        || !fs::symlink_metadata(&index_path)
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_INDEX as u64)
    {
        return Ok(unsupported());
    }
    let head = repo.head().map_err(|_| json!("head"))?;
    let (reference, commit) = match &head {
        crate::vcs::repository::Head::Attached { reference, id } => {
            let Ok(name) = std::str::from_utf8(reference) else {
                return Ok(unsupported());
            };
            (Some(name), id)
        }
        crate::vcs::repository::Head::Detached { id } => (None, id),
        crate::vcs::repository::Head::Unborn { .. } => return Ok(unsupported()),
    };
    let mut raw = Vec::new();
    fs::File::open(index_path)
        .and_then(|f| f.take(MAX_INDEX as u64 + 1).read_to_end(&mut raw))
        .map_err(|_| json!("index"))?;
    if raw.len() > MAX_INDEX {
        return Ok(unsupported());
    }
    let (index, _) = gix::index::State::from_bytes(
        &raw,
        std::time::UNIX_EPOCH.into(),
        repo.inner.object_hash(),
        gix::index::decode::Options {
            alloc_limit_bytes: Some(MAX_INDEX),
            ..Default::default()
        },
    )
    .map_err(|_| json!("index"))?;
    if index.is_sparse() || index.link().is_some() {
        return Ok(unsupported());
    }
    let version = super::super::sha256_hex(&raw);
    let mut rows = Vec::with_capacity(paths.len());
    for path in &paths {
        validate_path(&repo, Some(&index), path)?;
        let key = gix::path::into_bstr(path).map_err(|_| json!("path"))?;
        let key = gix::path::to_unix_separators_on_windows(key);
        let Some(e) = index.entry_by_path_and_stage(key.as_ref(), Stage::Unconflicted) else {
            rows.push(Value::Null);
            continue;
        };
        if !matches!(e.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
            || e.flags
                .intersects(Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE | Flags::ASSUME_VALID)
        {
            rows.push(Value::Null);
            continue;
        }
        let header = repo.inner.find_header(e.id).map_err(|_| json!("blob"))?;
        if header.kind() != gix::objs::Kind::Blob || header.size() > MAX_BLOB {
            rows.push(Value::Null);
            continue;
        }
        let blob = repo.inner.find_blob(e.id).map_err(|_| json!("blob"))?;
        rows.push(json!({
            "path": key.to_string(),
            "mode": e.mode.bits(),
            "oid": e.id.to_string(),
            "content": STANDARD.encode(&blob.data)
        }));
    }
    Ok(
        json!({"handled":true,"version":version,"reference":reference,"commit":commit.to_string(),"rows":rows}),
    )
}
