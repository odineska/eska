use std::{ops::ControlFlow, sync::atomic::AtomicBool, thread};

use gix::{
    bstr::BStr,
    dir::{
        EntryRef,
        entry::Status,
        walk::{Action, Delegate, ForDeletionMode},
    },
    status::{Item, index_worktree},
};

use super::StatusItems;

/// Keep small trees on a single walk. Each extra worker opens the root and
/// the ancestors of its range; it must have enough independent work to do.
pub(super) fn workers(entries: usize) -> usize {
    let available = thread::available_parallelism().map_or(1, usize::from);
    // Additional walks pay off on large indexes; leave cores for the
    // simultaneous tracked-file comparison and other SCM work.
    let limit = if available >= 8 && entries >= 65_536 {
        6
    } else {
        4
    };
    available.min(entries / 4096).clamp(1, limit)
}

/// Split the entire pathname space, including names absent from the index.
/// The index only provides balanced split points. Every worker uses Gitoxide's
/// normal ignore, symlink, repository and permission handling on the live tree.
pub(super) fn with_untracked(
    repo: &gix::Repository,
    index: &gix::index::State,
    workers: usize,
    compare: impl FnOnce() -> gix::Result<StatusItems>,
) -> gix::Result<StatusItems> {
    let options = super::untracked_options(repo)?;
    let boundary = |part: usize| {
        (part > 0 && part < workers).then(|| {
            index.entries()[index.entries().len() * part / workers]
                .path(index)
                .as_ref()
        })
    };
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for part in 0..workers {
            let repo = repo.clone();
            let mut range = Range {
                lower: boundary(part),
                upper: boundary(part + 1),
                prefix: Vec::new(),
                entries: Vec::new(),
            };
            handles.push(
                thread::Builder::new()
                    .spawn_scoped(scope, move || -> gix::Result<_> {
                        repo.dirwalk(
                            index,
                            None::<&BStr>,
                            &AtomicBool::new(false),
                            options,
                            &mut range,
                        )?;
                        Ok(range.entries)
                    })
                    .map_err(gix::Error::from_error)?,
            );
        }
        let tracked = compare()?;
        let mut untracked = Vec::new();
        for handle in handles {
            let entries = handle.join().map_err(|_| {
                gix::Error::from_error(std::io::Error::other("directory walk worker panicked"))
            })??;
            untracked.extend(entries);
        }
        Ok(Box::new(tracked.chain(untracked.into_iter().map(Ok))) as StatusItems)
    })
}

struct Range<'a> {
    lower: Option<&'a [u8]>,
    upper: Option<&'a [u8]>,
    prefix: Vec<u8>,
    entries: Vec<Item>,
}

impl Range<'_> {
    fn owns(&self, path: &[u8]) -> bool {
        self.lower.is_none_or(|low| low <= path) && self.upper.is_none_or(|high| path < high)
    }

    fn visits(&mut self, path: &[u8]) -> bool {
        if path.is_empty() || self.owns(path) {
            return true;
        }
        self.prefix.clear();
        self.prefix.extend_from_slice(path);
        self.prefix.push(b'/');
        let prefix = self.prefix.as_slice();
        self.upper.is_none_or(|high| prefix < high)
            && self
                .lower
                .is_none_or(|low| low <= prefix || low.starts_with(prefix))
    }
}

impl Delegate for Range<'_> {
    fn can_recurse(
        &mut self,
        entry: EntryRef<'_>,
        deletion: Option<ForDeletionMode>,
        root_is_repo: bool,
    ) -> bool {
        entry.status.can_recurse(
            entry.disk_kind,
            entry.pathspec_match,
            deletion,
            root_is_repo,
        ) && self.visits(entry.rela_path.as_ref().as_ref())
    }

    fn emit(&mut self, entry: EntryRef<'_>, collapsed_directory_status: Option<Status>) -> Action {
        if entry.status == Status::Untracked
            && entry.disk_kind != Some(gix::dir::entry::Kind::Untrackable)
            && self.owns(entry.rela_path.as_ref().as_ref())
        {
            self.entries.push(Item::IndexWorktree(
                index_worktree::Item::DirectoryContents {
                    entry: entry.to_owned(),
                    collapsed_directory_status,
                },
            ));
        }
        ControlFlow::Continue(())
    }
}
