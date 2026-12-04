//! Same-directory replacement, with a final comparison against the expected source bytes.

use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{EditError, EditPlan};

#[cfg(windows)]
mod windows;

/// A temporary file belongs to this write alone, including on every failure path.
struct Temporary {
    path: PathBuf,
    #[cfg(windows)]
    id: windows::FileId,
}

impl Temporary {
    fn owned(path: PathBuf, file: fs::File) -> Result<(Self, fs::File), EditError> {
        #[cfg(windows)]
        let id = windows::file_id(&file).map_err(EditError::Io)?;
        Ok((
            Self {
                path,
                #[cfg(windows)]
                id,
            },
            file,
        ))
    }
}

impl Drop for Temporary {
    /// Never remove the destination or another operation's temporary file.
    fn drop(&mut self) {
        #[cfg(windows)]
        if fs::File::open(&self.path)
            .and_then(|file| windows::file_id(&file))
            .ok()
            != Some(self.id)
        {
            return;
        }
        let _ = fs::remove_file(&self.path);
    }
}

impl EditPlan {
    /// Publish after rechecking containment, source bytes and file permissions.
    ///
    /// The final compare detects prior external writes, but is not an OS-level
    /// compare-and-swap against an unrelated writer racing the following rename.
    ///
    /// # Errors
    /// Returns a conflict, unsafe path, read-only source or filesystem error. No
    /// delete-then-rename fallback is used when replacement is unavailable.
    pub fn publish(&self, root: &Path, relative: &Path) -> Result<(), EditError> {
        publish_bytes(
            root,
            relative,
            self.original.as_bytes(),
            self.updated.as_bytes(),
            None,
        )
    }
}

/// A structural journal owns the temporary file too, making process termination recoverable.
pub fn publish_snapshot_in(
    root: &Path,
    relative: &Path,
    original: &str,
    updated: &str,
    staging: &Path,
) -> Result<(), EditError> {
    publish_binary_in(
        root,
        relative,
        original.as_bytes(),
        updated.as_bytes(),
        staging,
    )
}

/// Binary resources and textual metadata share the same exact-byte replacement boundary.
pub fn publish_binary_in(
    root: &Path,
    relative: &Path,
    original: &[u8],
    updated: &[u8],
    staging: &Path,
) -> Result<(), EditError> {
    publish_binary_at(
        root,
        relative,
        original,
        updated,
        &staging.join("publish.tmp"),
    )
}

/// Use a journal-owned temporary name on the destination filesystem.
pub fn publish_binary_at(
    root: &Path,
    relative: &Path,
    original: &[u8],
    updated: &[u8],
    temporary: &Path,
) -> Result<(), EditError> {
    publish_bytes(root, relative, original, updated, Some(temporary))
}

/// Both scalar and structural writes use the same permission and exact-byte replacement checks.
fn publish_bytes(
    root: &Path,
    relative: &Path,
    original: &[u8],
    updated: &[u8],
    staging: Option<&Path>,
) -> Result<(), EditError> {
    let path = checked_path(root, relative)?;
    let permissions = fs::metadata(&path).map_err(EditError::Io)?.permissions();
    if permissions.readonly() {
        return Err(EditError::ReadOnly);
    }
    let original_file = fs::File::open(&path).map_err(EditError::Io)?;
    #[cfg(windows)]
    let target_id = windows::file_id(&original_file).map_err(EditError::Io)?;
    compare(original_file, original)?;
    if original == updated {
        return Ok(());
    }
    let parent = path.parent().ok_or(EditError::UnsafePath)?;
    let (temporary, mut file) = if let Some(path) = staging {
        let path = path.to_owned();
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(EditError::Io)?;
        Temporary::owned(path, file)?
    } else {
        temporary(parent)?
    };
    file.write_all(updated).map_err(EditError::Io)?;
    file.set_permissions(permissions.clone())
        .map_err(EditError::Io)?;
    file.sync_all().map_err(EditError::Io)?;
    drop(file);
    #[cfg(windows)]
    return windows::replace(
        &temporary,
        &windows::Expected {
            path: &path,
            id: target_id,
            bytes: original,
            permissions: &permissions,
        },
        updated,
        || checked_path(root, relative),
        std::thread::sleep,
    );
    #[cfg(not(windows))]
    {
        if checked_path(root, relative)? != path {
            return Err(EditError::Conflict);
        }
        compare(fs::File::open(&path).map_err(EditError::Io)?, original)?;
        if fs::metadata(&path).map_err(EditError::Io)?.permissions() != permissions {
            return Err(EditError::Conflict);
        }
        fs::rename(&temporary.path, &path).map_err(EditError::Io)
    }
}

/// Reject aliases so an edit cannot replace a symlink or traverse outside the configured source.
fn checked_path(root: &Path, relative: &Path) -> Result<PathBuf, EditError> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(EditError::UnsafePath);
    }
    let mut path = root.canonicalize().map_err(EditError::Io)?;
    if path != root {
        return Err(EditError::UnsafePath);
    }
    for component in relative.components() {
        path.push(component);
        if fs::symlink_metadata(&path)
            .map_err(EditError::Io)?
            .file_type()
            .is_symlink()
        {
            return Err(EditError::UnsafePath);
        }
    }
    if !fs::metadata(&path).map_err(EditError::Io)?.is_file() {
        return Err(EditError::UnsafePath);
    }
    Ok(path)
}

/// Bound rereads even if an external process grows the file between metadata and open.
fn compare(file: fs::File, expected: &[u8]) -> Result<(), EditError> {
    let mut actual = Vec::new();
    file.take(expected.len() as u64 + 1)
        .read_to_end(&mut actual)
        .map_err(EditError::Io)?;
    if actual != expected {
        return Err(EditError::Conflict);
    }
    Ok(())
}

/// Use exclusive creation; collisions never overwrite another operation's staging file.
fn temporary(parent: &Path) -> Result<(Temporary, fs::File), EditError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| EditError::UnsafePath)?
        .as_nanos();
    for attempt in 0..32 {
        let path = parent.join(format!(
            ".eska-properties-{}-{stamp}-{attempt}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Temporary::owned(path, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(EditError::Io(error)),
        }
    }
    Err(EditError::Io(std::io::Error::from(
        std::io::ErrorKind::AlreadyExists,
    )))
}
