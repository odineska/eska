//! Operation-scoped Git snapshots for reading multiple changed files.

use std::{fs, io};

use gix::bstr::BStr;

use super::{
    repository::{Error, Operation, Repository},
    status::FileVersions,
};

/// Retain HEAD and index for one analysis; worktree files remain live reads.
pub struct FileVersionReader<'repo> {
    repository: &'repo Repository,
    head: Option<gix::Tree<'repo>>,
    index: gix::worktree::Index,
}

impl Repository {
    /// Read HEAD, index and regular worktree file contents for one repository-relative path.
    ///
    /// # Errors
    /// Returns a repository error for unreadable Git data or worktree files.
    pub fn file_versions(&self, path: &BStr) -> Result<FileVersions, Error> {
        self.file_version_reader()?.read(path)
    }

    /// Prepare one read-only HEAD/index snapshot without retaining it across operations.
    pub(crate) fn file_version_reader(&self) -> Result<FileVersionReader<'_>, Error> {
        self.check_index_size()?;
        let head = self
            .head()?
            .id()
            .map(|id| {
                self.inner
                    .find_commit(id)
                    .map_err(|source| Error::operation(Operation::Status, source))?
                    .tree()
                    .map_err(|source| Error::operation(Operation::Status, source))
            })
            .transpose()?;
        let index = self
            .inner
            .index_or_empty()
            .map_err(|source| Error::operation(Operation::Status, source))?;
        Ok(FileVersionReader {
            repository: self,
            head,
            index,
        })
    }
    /// Check the object type and size before loading its bytes for the SCM bridge.
    pub(super) fn bounded_scm_blob(&self, id: gix::ObjectId) -> Result<Vec<u8>, Error> {
        self.bounded_blob(id, 32 * 1024 * 1024)
    }

    /// Check the stored object size before allocating bytes for a bounded reader.
    pub(crate) fn bounded_blob(&self, id: gix::ObjectId, limit: u64) -> Result<Vec<u8>, Error> {
        let header = self
            .inner
            .find_header(id)
            .map_err(|source| Error::operation(Operation::Status, source))?;
        if header.size() > limit || header.kind() != gix::objs::Kind::Blob {
            return Err(Error::operation(
                Operation::Status,
                io::Error::other("SCM blob limit or type"),
            ));
        }
        let mut blob = self
            .inner
            .find_blob(id)
            .map_err(|source| Error::operation(Operation::Status, source))?;
        Ok(std::mem::take(&mut blob.data))
    }
}

impl FileVersionReader<'_> {
    /// Point lookups preserve index and HEAD declaration order for missing workspace nodes.
    pub(crate) fn regular_blob_ids(&self, path: &std::path::Path) -> [Option<gix::ObjectId>; 2] {
        let index = gix::path::into_bstr(path).ok().and_then(|p| {
            let p = gix::path::to_unix_separators_on_windows(p);
            let entry = self.index.entry_by_path(p.as_ref())?;
            matches!(
                entry.mode,
                gix::index::entry::Mode::FILE | gix::index::entry::Mode::FILE_EXECUTABLE
            )
            .then_some(entry.id)
        });
        let head = self.head.as_ref().and_then(|tree| {
            let entry = tree.lookup_entry_by_path(path).ok()??;
            entry.mode().is_blob().then(|| entry.object_id())
        });
        [index, head]
    }

    /// Read one file using the retained Git snapshots and its current worktree contents.
    pub(crate) fn read(&self, path: &BStr) -> Result<FileVersions, Error> {
        let head = self.head_blob(path)?;
        let index = self.index_blob(path)?;
        let relative_path = gix::path::from_bstr(path)
            .map_err(|source| Error::operation(Operation::Status, source))?;
        let worktree_path = self.repository.work_dir().join(relative_path);
        let worktree = match fs::symlink_metadata(&worktree_path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                Some(fs::read(&worktree_path).map_err(|source| Error::Io {
                    path: worktree_path.clone(),
                    source,
                })?)
            }
            Ok(_) => None,
            Err(source) if source.kind() == io::ErrorKind::NotFound => None,
            Err(source) => {
                return Err(Error::Io {
                    path: worktree_path,
                    source,
                });
            }
        };
        Ok(FileVersions {
            head,
            index,
            worktree,
        })
    }

    /// Read a blob from the retained HEAD tree; unborn HEAD has no tree.
    fn head_blob(&self, path: &BStr) -> Result<Option<Vec<u8>>, Error> {
        let Some(tree) = &self.head else {
            return Ok(None);
        };
        let relative_path = gix::path::from_bstr(path)
            .map_err(|source| Error::operation(Operation::Status, source))?;
        let Some(entry) = tree
            .lookup_entry_by_path(relative_path.as_ref())
            .map_err(|source| Error::operation(Operation::Status, source))?
        else {
            return Ok(None);
        };
        let mut blob = self
            .repository
            .inner
            .find_blob(entry.object_id())
            .map_err(|source| Error::operation(Operation::Status, source))?;
        Ok(Some(std::mem::take(&mut blob.data)))
    }

    /// Read a stage-zero or ours blob from the retained index.
    fn index_blob(&self, path: &BStr) -> Result<Option<Vec<u8>>, Error> {
        let Some(entry) = self.index.entry_by_path(path) else {
            return Ok(None);
        };
        let mut blob = self
            .repository
            .inner
            .find_blob(entry.id)
            .map_err(|source| Error::operation(Operation::Status, source))?;
        Ok(Some(std::mem::take(&mut blob.data)))
    }
}
