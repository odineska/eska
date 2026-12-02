//! Build a commit tree from the index, retaining complete cached subtrees.
use super::{Error, Head, Operation, Repository};
use crate::vcs::index_stream::{Reader, Record};
use gix::{
    ObjectId,
    bstr::{BStr, BString, ByteSlice},
    objs::tree::EntryKind,
};
use std::{ops::ControlFlow, path::Path};

pub struct PreparedTree {
    pub tree: ObjectId,
    pub files: usize,
    pub parent: ObjectId,
    pub reference: BString,
}

impl Repository {
    pub(crate) fn staged_tree(&self, root: &Path) -> Result<Option<PreparedTree>, Error> {
        if root != self.work_dir() {
            return Ok(None);
        }
        let Head::Attached {
            reference,
            id: parent,
        } = self.head()?
        else {
            return Ok(None);
        };
        let kind = self.inner.object_hash();
        let Some(mut reader) = Reader::open(&self.index_path(), kind).map_err(error)? else {
            return Ok(None);
        };
        let Some(cache) = read_cache(&mut reader, kind)? else {
            return Ok(None);
        };
        let Some(tree) = assemble(&self.inner, reader, cache)? else {
            return Ok(None);
        };
        let old = self
            .inner
            .find_commit(parent)
            .and_then(|commit| commit.tree())
            .map_err(error)?;
        let mut files = FileCount(0);
        if old.id != tree {
            let new = self.inner.find_tree(tree).map_err(error)?;
            gix::diff::tree(
                gix::objs::TreeRefIter::from_bytes(&old.data, kind),
                gix::objs::TreeRefIter::from_bytes(&new.data, kind),
                gix::diff::tree::State::default(),
                &self.inner.objects,
                &mut files,
            )
            .map_err(error)?;
        }
        Ok(Some(PreparedTree {
            tree,
            files: files.0,
            parent,
            reference,
        }))
    }
}

fn error(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error {
    Error::operation(Operation::Status, source)
}

fn read_cache(reader: &mut Reader, kind: gix::hash::Kind) -> Result<Option<TreeCache>, Error> {
    let mut record = Record::default();
    let mut previous = Vec::new();
    while reader.next_entry(&mut record).map_err(error)? {
        let bytes = record.bytes();
        // Conflict stages, extended flags (including intent-to-add/skip-worktree),
        // and nonstandard modes require the full-index preflight.
        if bytes[40 + kind.len_in_bytes()] & 0x70 != 0
            || file_mode(bytes).is_none()
            || record.path() <= previous.as_slice()
        {
            return Ok(None);
        }
        previous.clear();
        previous.extend_from_slice(record.path());
    }
    let mut cache = None;
    while let Some((signature, size)) = reader.next_extension_header().map_err(error)? {
        if !signature[0].is_ascii_uppercase() {
            return Ok(None);
        }
        if signature == *b"TREE" {
            if size > 32 * 1024 * 1024 || cache.is_some() {
                return Ok(None);
            }
            let data = reader.extension_bytes(size).map_err(error)?;
            let Some(parsed) = TreeCache::parse(&data, kind) else {
                return Ok(None);
            };
            cache = Some(parsed);
        } else {
            reader.skip_extension(size).map_err(error)?;
        }
    }
    Ok(cache)
}

fn file_mode(bytes: &[u8]) -> Option<EntryKind> {
    let mode = u32::from_be_bytes(bytes.get(24..28)?.try_into().ok()?);
    match mode {
        0o100_644 => Some(EntryKind::Blob),
        0o100_755 => Some(EntryKind::BlobExecutable),
        0o120_000 => Some(EntryKind::Link),
        0o160_000 => Some(EntryKind::Commit),
        _ => None,
    }
}

struct CachedRange {
    prefix: Vec<u8>,
    count: u32,
    id: ObjectId,
}

struct TreeCache {
    root: Option<(u32, ObjectId)>,
    ranges: Vec<CachedRange>,
}

struct Node<'a> {
    name: &'a [u8],
    children: u32,
    complete: Option<(u32, ObjectId)>,
}

impl<'a> Node<'a> {
    fn read(input: &mut &'a [u8], kind: gix::hash::Kind) -> Option<Self> {
        let (name, rest) = input.split_once_str(b"\0")?;
        let (counts, rest) = rest.split_once_str(b"\n")?;
        let (entries, children) = counts.split_once_str(b" ")?;
        let children = children.to_str().ok()?.parse().ok()?;
        let (complete, rest) = if entries == b"-1" {
            (None, rest)
        } else {
            let count = entries.to_str().ok()?.parse::<u32>().ok()?;
            let (id, tail) = rest.split_at_checked(kind.len_in_bytes())?;
            (Some((count, ObjectId::from_bytes_or_panic(id))), tail)
        };
        *input = rest;
        Some(Node {
            name,
            children,
            complete,
        })
    }
}

impl TreeCache {
    /// TREE is stored in preorder. Below a valid directory only consume node
    /// headers; allocating a Tree for every descendant defeats the cache.
    fn parse(mut input: &[u8], kind: gix::hash::Kind) -> Option<Self> {
        let root = Node::read(&mut input, kind)?;
        if !root.name.is_empty() {
            return None;
        }
        let mut ranges = Vec::new();
        let mut path = Vec::new();
        let mut parents = vec![(root.children, 0usize)];
        let mut skip = if root.complete.is_some() {
            root.children
        } else {
            0
        };
        if skip > 0 {
            parents.clear();
        }
        while skip != 0 || !parents.is_empty() {
            if skip != 0 {
                let node = Node::read(&mut input, kind)?;
                skip = (skip - 1).checked_add(node.children)?;
                continue;
            }
            let (remaining, prefix_len) = parents.last_mut()?;
            if *remaining == 0 {
                parents.pop();
                continue;
            }
            *remaining -= 1;
            path.truncate(*prefix_len);
            let node = Node::read(&mut input, kind)?;
            if node.name.is_empty() || node.name.contains(&b'/') {
                return None;
            }
            path.extend_from_slice(node.name);
            path.push(b'/');
            if let Some((count, id)) = node.complete {
                if count != 0 {
                    ranges.push(CachedRange {
                        prefix: path.clone(),
                        count,
                        id,
                    });
                }
                skip = node.children;
            } else {
                parents.push((node.children, path.len()));
            }
        }
        if !input.is_empty() {
            return None;
        }
        ranges.sort_unstable_by(|a, b| a.prefix.cmp(&b.prefix));
        Some(Self {
            root: root.complete,
            ranges,
        })
    }
}

fn assemble(
    repo: &gix::Repository,
    mut reader: Reader,
    cache: TreeCache,
) -> Result<Option<ObjectId>, Error> {
    if let Some((count, tree)) = cache.root {
        return Ok((count == reader.entry_count()).then_some(tree));
    }
    let mut ranges = cache.ranges.into_iter().peekable();
    reader.rewind_entries().map_err(error)?;
    let mut record = Record::default();
    let mut editor = repo.empty_tree().edit().map_err(error)?;
    while reader.next_entry(&mut record).map_err(error)? {
        let path = record.path();
        if let Some(range) = ranges.next_if(|range| range.prefix.as_slice() <= path) {
            if !path.starts_with(&range.prefix) || range.prefix.is_empty() {
                return Ok(None);
            }
            let name = &range.prefix[..range.prefix.len() - 1];
            editor
                .upsert(name.as_bstr(), EntryKind::Tree, range.id)
                .map_err(error)?;
            for _ in 1..range.count {
                if !reader.next_entry(&mut record).map_err(error)?
                    || !record.path().starts_with(&range.prefix)
                {
                    return Ok(None);
                }
            }
        } else {
            let bytes = record.bytes();
            let Some(entry_kind) = file_mode(bytes) else {
                return Ok(None);
            };
            let id =
                ObjectId::from_bytes_or_panic(&bytes[40..40 + repo.object_hash().len_in_bytes()]);
            editor
                .upsert(path.as_bstr(), entry_kind, id)
                .map_err(error)?;
        }
    }
    if ranges.next().is_some() {
        return Ok(None);
    }
    Ok(Some(editor.write().map_err(error)?.detach()))
}

// Counting leaves doesn't require building or retaining any paths.
struct FileCount(usize);

impl gix::diff::tree::Visit for FileCount {
    fn pop_front_tracked_path_and_set_current(&mut self) {}
    fn push_back_tracked_path_component(&mut self, _: &BStr) {}
    fn push_path_component(&mut self, _: &BStr) {}
    fn pop_path_component(&mut self) {}
    fn visit(&mut self, change: gix::diff::tree::visit::Change) -> ControlFlow<()> {
        self.0 += usize::from(!change.entry_mode().is_tree());
        ControlFlow::Continue(())
    }
}
