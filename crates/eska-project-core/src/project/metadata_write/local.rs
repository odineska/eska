//! Destination-local candidates remain owned by the durable structural journal.

use super::{EditError, Journal, MAX_FILE_BYTES, StoredFile, data, digest, fs, io, read};
use std::path::{Path, PathBuf};

pub(super) fn path(
    journal: &Journal,
    staging: &Path,
    file: &StoredFile,
) -> Result<PathBuf, EditError> {
    let mut identity = staging.as_os_str().as_encoded_bytes().to_vec();
    identity.push(0);
    identity.extend_from_slice(file.path.as_os_str().as_encoded_bytes());
    let relative = file
        .path
        .parent()
        .ok_or(EditError::UnsafePath)?
        .join(format!(".eska-publish-{}.tmp", digest(&identity)));
    io::planned_path(&journal.source, &relative)
}

/// Refuse an occupied name before the ready marker gives recovery ownership of it.
pub(super) fn preflight(journal: &Journal, staging: &Path) -> Result<(), EditError> {
    for file in replacements(journal) {
        if path(journal, staging, file)?
            .try_exists()
            .map_err(EditError::Io)?
        {
            return Err(EditError::Conflict);
        }
    }
    Ok(())
}

/// A killed write may leave any prefix; unrelated bytes must survive for manual review.
pub(super) fn conflicts(journal: &Journal, staging: &Path) -> Result<Vec<PathBuf>, EditError> {
    let mut conflicts = Vec::new();
    for (index, file) in journal
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.before.is_some() && file.after.is_some())
    {
        let temporary = path(journal, staging, file)?;
        if !temporary.try_exists().map_err(EditError::Io)? {
            continue;
        }
        let actual = read(&temporary, MAX_FILE_BYTES)?;
        let before = data(staging, index, "before", file.before.as_deref())?;
        let after = data(staging, index, "after", file.after.as_deref())?;
        if !before.starts_with(&actual) && !after.starts_with(&actual) {
            conflicts.push(
                temporary
                    .strip_prefix(&journal.source)
                    .map_err(|_| EditError::UnsafePath)?
                    .to_owned(),
            );
        }
    }
    Ok(conflicts)
}

pub(super) fn cleanup(journal: &Journal, staging: &Path) -> Result<(), EditError> {
    if !conflicts(journal, staging)?.is_empty() {
        return Err(EditError::Conflict);
    }
    for file in replacements(journal) {
        let temporary = path(journal, staging, file)?;
        if temporary.try_exists().map_err(EditError::Io)? {
            fs::remove_file(temporary).map_err(EditError::Io)?;
        }
    }
    Ok(())
}

fn replacements(journal: &Journal) -> impl Iterator<Item = &StoredFile> {
    journal
        .files
        .iter()
        .filter(|file| file.before.is_some() && file.after.is_some())
}
