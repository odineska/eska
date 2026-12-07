use gix::{
    ObjectId,
    hash::Kind,
    index::entry::{Flags, Mode, Stage},
};

/// Git's index is sorted by the bytes of the whole path. The slash sorting a
/// directory among its siblings is also the ordering used by a Git tree.
pub(super) fn index_tree(
    index: &gix::index::State,
    kind: Kind,
) -> Option<(ObjectId, gix::odb::memory::Storage)> {
    let mut memory = gix::odb::memory::Storage::default();
    let mut hash = |bytes: &[u8]| {
        let id = gix::objs::compute_hash(kind, gix::objs::Kind::Tree, bytes).ok()?;
        memory
            .entry(id)
            .or_insert_with(|| (gix::objs::Kind::Tree, bytes.to_owned()));
        Some(id)
    };
    let mut previous: &[u8] = b"";
    let mut prefixes: Vec<&[u8]> = vec![b""];
    let mut buffers = vec![Vec::new()];

    for entry in index.entries() {
        if entry.stage() != Stage::Unconflicted
            || entry
                .flags
                .intersects(Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE)
            || entry.id.is_null()
        {
            return None;
        }
        let mode: &[u8] = match entry.mode {
            Mode::FILE => b"100644 ",
            Mode::FILE_EXECUTABLE => b"100755 ",
            Mode::SYMLINK => b"120000 ",
            _ => return None,
        };
        let path: &[u8] = entry.path(index).as_ref();
        if path <= previous {
            return None;
        }
        previous = path;
        while !path.starts_with(prefixes.last()?) {
            close_directory(&mut prefixes, &mut buffers, &mut hash)?;
        }
        let prefix_len = prefixes.last()?.len();
        let mut start = prefix_len;
        for (end, &byte) in path.iter().enumerate().skip(prefix_len) {
            if byte == b'/' {
                if end == start {
                    return None;
                }
                start = end + 1;
                prefixes.push(&path[..start]);
                if buffers.len() < prefixes.len() {
                    buffers.push(Vec::new());
                }
            }
        }
        if path.len() == start {
            return None;
        }
        append(
            &mut buffers[prefixes.len() - 1],
            mode,
            &path[start..],
            entry.id,
        );
    }
    while prefixes.len() > 1 {
        close_directory(&mut prefixes, &mut buffers, &mut hash)?;
    }
    Some((hash(&buffers[0])?, memory))
}

fn close_directory(
    prefixes: &mut Vec<&[u8]>,
    buffers: &mut [Vec<u8>],
    hash: &mut impl FnMut(&[u8]) -> Option<ObjectId>,
) -> Option<()> {
    let prefix = prefixes.pop()?;
    let depth = prefixes.len();
    let id = hash(&buffers[depth])?;
    buffers[depth].clear();
    let name = &prefix[prefixes.last()?.len()..prefix.len() - 1];
    append(&mut buffers[depth - 1], b"40000 ", name, id);
    Some(())
}

fn append(buf: &mut Vec<u8>, mode: &[u8], name: &[u8], id: ObjectId) {
    buf.extend_from_slice(mode);
    buf.extend_from_slice(name);
    buf.push(0);
    buf.extend_from_slice(id.as_slice());
}
