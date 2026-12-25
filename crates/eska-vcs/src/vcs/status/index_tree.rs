use gix::{
    ObjectId,
    hash::Kind,
    index::entry::{Flags, Mode, Stage},
    odb::memory::Storage,
};

pub(super) enum Comparison {
    MatchesHead,
    Different { id: ObjectId, memory: Storage },
}

/// Only a staged difference needs an overlay. Rebuild it from the same immutable
/// entries so the matching case retains only the buffers for each depth.
pub(super) fn compare(index: &gix::index::State, kind: Kind, head: ObjectId) -> Option<Comparison> {
    if build(index, kind, |_, _| {})? == head {
        return Some(Comparison::MatchesHead);
    }
    let mut memory = Storage::default();
    let id = build(index, kind, |id, bytes| {
        memory
            .entry(id)
            .or_insert_with(|| (gix::objs::Kind::Tree, bytes.to_owned()));
    })?;
    Some(Comparison::Different { id, memory })
}

/// Git's index is sorted by the bytes of the whole path. The slash sorting a
/// directory among its siblings is also the ordering used by a Git tree.
fn build(
    index: &gix::index::State,
    kind: Kind,
    mut record: impl FnMut(ObjectId, &[u8]),
) -> Option<ObjectId> {
    let mut hash = |bytes: &[u8]| {
        let id = gix::objs::compute_hash(kind, gix::objs::Kind::Tree, bytes).ok()?;
        record(id, bytes);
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
    hash(&buffers[0])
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

#[cfg(test)]
mod tests {
    use super::*;
    use gix::{
        index::{State, entry::Stat},
        objs::{Tree, Write, find::Never, tree::Editor},
        odb::memory::Proxy,
    };

    const KIND: Kind = Kind::Sha1;

    fn index_and_reference(entries: &[(&str, Mode)]) -> (State, ObjectId, Storage) {
        let mut index = State::new(KIND);
        let mut editor = Editor::new(Tree::empty(), &Never, KIND);
        let blob = ObjectId::empty_blob(KIND);
        for &(path, mode) in entries {
            index.dangerously_push_entry(Stat::default(), blob, Flags::empty(), mode, path.into());
            let kind = mode.to_tree_entry_mode().unwrap().kind();
            editor.upsert(path.split('/'), kind, blob).unwrap();
        }
        let mut objects = Proxy::new(Never, KIND);
        let root = editor.write(|tree| objects.write(tree)).unwrap();
        (index, root, objects.take_object_memory().unwrap())
    }

    #[test]
    fn matching_root_and_full_overlay_agree_with_gitoxide() {
        let (index, head, expected) = index_and_reference(&[
            ("a.txt", Mode::FILE),
            ("a/deep/run", Mode::FILE_EXECUTABLE),
            ("a/link", Mode::SYMLINK),
            ("a0", Mode::FILE),
            ("b/deep/run", Mode::FILE_EXECUTABLE),
        ]);
        assert!(matches!(
            compare(&index, KIND, head),
            Some(Comparison::MatchesHead)
        ));
        let Some(Comparison::Different { id, memory }) =
            compare(&index, KIND, ObjectId::empty_tree(KIND))
        else {
            panic!("expected the complete staged tree");
        };
        assert_eq!(id, head);
        assert_eq!(memory, expected);
    }

    #[test]
    fn staged_mode_path_and_type_changes_with_the_same_blob_require_a_diff() {
        let (_, head, _) = index_and_reference(&[("dir/file", Mode::FILE)]);
        for change in [
            ("dir/file", Mode::FILE_EXECUTABLE),
            ("dir/renamed", Mode::FILE),
            ("dir", Mode::FILE),
            ("dir/file", Mode::SYMLINK),
        ] {
            let (index, expected, trees) = index_and_reference(&[change]);
            let Some(Comparison::Different { id, memory }) = compare(&index, KIND, head) else {
                panic!("missed staged change {change:?}");
            };
            assert_eq!(id, expected);
            assert_eq!(memory, trees);
        }
    }

    #[test]
    fn unsupported_entries_require_the_ordinary_status_iterator() {
        let (mut index, head, _) = index_and_reference(&[("a", Mode::FILE), ("b", Mode::FILE)]);
        let blob = ObjectId::empty_blob(KIND);
        for (flags, mode, id) in [
            (Stage::Ours.into(), Mode::FILE, blob),
            (Flags::INTENT_TO_ADD, Mode::FILE, blob),
            (Flags::SKIP_WORKTREE, Mode::FILE, blob),
            (Flags::empty(), Mode::COMMIT, blob),
            (Flags::empty(), Mode::FILE, ObjectId::null(KIND)),
        ] {
            let entry = &mut index.entries_mut()[1];
            entry.flags = flags;
            entry.mode = mode;
            entry.id = id;
            assert!(compare(&index, KIND, head).is_none());
        }
    }

    #[test]
    fn stale_tree_matching_head_cannot_hide_a_staged_blob() {
        let (mut index, head, _) = index_and_reference(&[("file", Mode::FILE)]);
        index.entries_mut()[0].id =
            gix::objs::compute_hash(KIND, gix::objs::Kind::Blob, b"new").unwrap();
        let mut bytes = Vec::new();
        index
            .write_to(&mut bytes, gix::index::write::Options::default())
            .unwrap();
        gix::index::extension::Tree {
            name: b"".as_slice().into(),
            id: head,
            num_entries: Some(1),
            children: Vec::new(),
        }
        .write_to(&mut bytes)
        .unwrap();
        let mut checksum = gix::hash::hasher(KIND);
        checksum.update(&bytes);
        bytes.extend_from_slice(checksum.try_finalize().unwrap().as_slice());
        let (decoded, _) = State::from_bytes(
            &bytes,
            index.timestamp(),
            KIND,
            gix::index::decode::Options::default(),
        )
        .unwrap();
        assert_eq!(decoded.tree().unwrap().id, head);
        assert!(matches!(
            compare(&decoded, KIND, head),
            Some(Comparison::Different { .. })
        ));
    }
}
