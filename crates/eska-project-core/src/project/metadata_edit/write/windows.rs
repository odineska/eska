//! Revalidate both files before repeating a Windows atomic replacement after an access or sharing error.

use super::{EditError, Temporary, compare};
use std::{
    fs::{self, File, Permissions},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileId(u64, u64);

pub(super) fn file_id(file: &File) -> io::Result<FileId> {
    let info = winapi_util::file::information(file)?;
    Ok(FileId(info.volume_serial_number(), info.file_index()))
}

pub(super) struct Expected<'a> {
    pub path: &'a Path,
    pub id: FileId,
    pub bytes: &'a [u8],
    pub permissions: &'a Permissions,
}

impl Expected<'_> {
    fn open_checked(&self, canonical: &Path) -> Result<File, EditError> {
        if self.path.canonicalize().map_err(EditError::Io)? != canonical {
            return Err(EditError::UnsafePath);
        }
        let file = File::open(self.path).map_err(EditError::Io)?;
        if file_id(&file).map_err(EditError::Io)? != self.id {
            return Err(EditError::Conflict);
        }
        let permissions = file.metadata().map_err(EditError::Io)?.permissions();
        if permissions.readonly() {
            return Err(EditError::ReadOnly);
        }
        if permissions != *self.permissions {
            return Err(EditError::Conflict);
        }
        Ok(file)
    }
}

pub(super) fn replace(
    temporary: &Temporary,
    target: &Expected<'_>,
    updated: &[u8],
    checked_path: impl Fn() -> Result<PathBuf, EditError>,
    mut wait: impl FnMut(Duration),
) -> Result<(), EditError> {
    let target_path = target.path.canonicalize().map_err(EditError::Io)?;
    let staged_path = temporary.path.canonicalize().map_err(EditError::Io)?;
    let staged = Expected {
        path: &temporary.path,
        id: temporary.id,
        bytes: updated,
        permissions: target.permissions,
    };
    // Six attempts and at most 248 ms of sleep. Keep the journal and source lease throughout.
    let mut delays = [8, 16, 32, 64, 128].into_iter();
    loop {
        if checked_path()? != target.path {
            return Err(EditError::Conflict);
        }
        // A live destination handle can itself prevent rename, even with FILE_SHARE_DELETE.
        compare(staged.open_checked(&staged_path)?, staged.bytes)?;
        compare(target.open_checked(&target_path)?, target.bytes)?;
        // A reader may continue reading an old file after a path has been rebound.
        drop(staged.open_checked(&staged_path)?);
        drop(target.open_checked(&target_path)?);
        match fs::rename(&temporary.path, target.path) {
            Ok(()) => return Ok(()),
            Err(error) => {
                if matches!(error.raw_os_error(), Some(5 | 32))
                    && target.id.1 != 0
                    && staged.id.1 != 0
                    && let Some(ms) = delays.next()
                {
                    wait(Duration::from_millis(ms));
                    continue;
                }
                return Err(EditError::Io(error));
            }
        }
    }
}

#[cfg(test)]
mod tests;
