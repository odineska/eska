//! Materialize only point lookups needed by the ordinary Designer form resolver.

use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

use super::SourceError;

const MAX_FILES: usize = 1024;
const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 48 * 1024 * 1024;

type Read = Box<dyn FnMut(&Path) -> io::Result<Option<Vec<u8>>> + Send>;

pub struct SnapshotFiles {
    _directory: tempfile::TempDir,
    root: PathBuf,
    reads: Mutex<Reads>,
}

struct Reads {
    fetch: Read,
    files: HashSet<PathBuf>,
    bytes: usize,
    budget: ReadBudget,
}

enum ReadBudget {
    Required,
    Optional(usize),
    Exhausted,
}

impl std::fmt::Debug for SnapshotFiles {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SnapshotFiles")
            .finish_non_exhaustive()
    }
}

impl SnapshotFiles {
    pub(crate) fn new(
        fetch: impl FnMut(&Path) -> io::Result<Option<Vec<u8>>> + Send + 'static,
    ) -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("eska-form-review-")
            .tempdir()?;
        let root = directory.path().canonicalize()?;
        Ok(Self {
            _directory: directory,
            root,
            reads: Mutex::new(Reads {
                fetch: Box::new(fetch),
                files: HashSet::new(),
                bytes: 0,
                budget: ReadBudget::Required,
            }),
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Limit additional fetches across every layer of a single synchronous resolution.
    /// Return no result on exhaustion, even if a nested optional lookup handled the error.
    pub(crate) fn with_read_budget<T>(
        &self,
        limit: usize,
        resolve: impl FnOnce() -> T,
    ) -> Result<Option<T>, SourceError> {
        let lock = || {
            self.reads.lock().map_err(|_| SourceError::Io {
                path: PathBuf::new(),
                source: io::Error::other("snapshot reader"),
            })
        };
        {
            let mut reads = lock()?;
            let remaining = MAX_FILES.saturating_sub(reads.files.len());
            reads.budget = ReadBudget::Optional(limit.min(remaining));
        }
        let result = resolve();
        let budget = std::mem::replace(&mut lock()?.budget, ReadBudget::Required);
        Ok((!matches!(budget, ReadBudget::Exhausted)).then_some(result))
    }

    pub(crate) fn hydrate(&self, target: &Path) -> Result<(), SourceError> {
        let relative =
            target
                .strip_prefix(self.root())
                .map_err(|_| SourceError::OutsideSource {
                    path: target.into(),
                })?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(value) if safe_component(value)))
        {
            return Err(SourceError::OutsideSource {
                path: relative.into(),
            });
        }
        let failure = |source| SourceError::Io {
            path: relative.into(),
            source,
        };
        let mut reads = self
            .reads
            .lock()
            .map_err(|_| failure(io::Error::other("snapshot reader")))?;
        if reads.files.contains(relative) {
            return Ok(());
        }
        match &mut reads.budget {
            ReadBudget::Required => {}
            ReadBudget::Optional(0) | ReadBudget::Exhausted => {
                reads.budget = ReadBudget::Exhausted;
                return Err(failure(io::Error::other("optional snapshot input count")));
            }
            ReadBudget::Optional(remaining) => *remaining -= 1,
        }
        if reads.files.len() >= MAX_FILES {
            return Err(failure(io::Error::other("snapshot input count")));
        }
        if let Some(bytes) = (reads.fetch)(relative).map_err(failure)? {
            if bytes.len() > MAX_FILE_BYTES
                || reads.bytes.saturating_add(bytes.len()) > MAX_SNAPSHOT_BYTES
            {
                return Err(SourceError::DescriptorTooLarge {
                    path: relative.into(),
                });
            }
            reads.bytes += bytes.len();
            let parent = target
                .parent()
                .ok_or_else(|| failure(io::Error::other("snapshot path")))?;
            fs::create_dir_all(parent).map_err(failure)?;
            // This process owns the scratch root; no link or checkout is ever copied to it.
            fs::write(target, bytes).map_err(failure)?;
        }
        reads.files.insert(relative.into());
        drop(reads);
        Ok(())
    }
}

fn safe_component(value: &std::ffi::OsStr) -> bool {
    let Some(value) = value.to_str() else {
        return false;
    };
    if value.eq_ignore_ascii_case(".git")
        || value.contains([':', '\\', '\0'])
        || value.ends_with(['.', ' '])
    {
        return false;
    }
    let stem = value
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !(matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_digit()
                    || matches!(suffix, "¹" | "²" | "³")
            })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn optional_fetch_limit_counts_new_paths_even_when_absent() {
        let called = Arc::new(AtomicUsize::new(0));
        let observed = called.clone();
        let files = SnapshotFiles::new(move |_| {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        })
        .unwrap();
        let read = |path: &str| files.hydrate(&files.root().join(path));
        read("required.xml").unwrap();
        let within = files
            .with_read_budget(1, || {
                read("required.xml").unwrap();
                read("first.xml").unwrap();
                read("first.xml").unwrap();
            })
            .unwrap();
        assert_eq!(within, Some(()));
        let exceeded = files
            .with_read_budget(1, || {
                read("second.xml").unwrap();
                assert!(read("third.xml").is_err());
            })
            .unwrap();
        assert_eq!(exceeded, None);
        assert_eq!(called.load(Ordering::SeqCst), 3);
        read("third.xml").unwrap();
        assert_eq!(called.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn only_reads_regular_relative_paths_and_retains_absences() {
        let called = Arc::new(AtomicUsize::new(0));
        let observed = called.clone();
        let files = SnapshotFiles::new(move |path| {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok((path == Path::new("source/object.xml")).then(|| b"original".to_vec()))
        })
        .unwrap();
        let input = files.root().join("source/object.xml");
        for _ in 0..2 {
            files.hydrate(&input).unwrap();
            files.hydrate(&files.root().join("absent.xml")).unwrap();
        }
        assert_eq!(called.load(Ordering::SeqCst), 2);
        assert_eq!(fs::read(input).unwrap(), b"original");
        for bad in [
            "../other.xml",
            ".git/index",
            "aux.svg",
            "test.xml:stream",
            "path/end.",
        ] {
            assert!(files.hydrate(&files.root().join(bad)).is_err(), "{bad}");
        }
        assert_eq!(called.load(Ordering::SeqCst), 2);
    }
}
