use super::*;
use crate::project::metadata_disk_cache::MAX_BYTES;
use std::path::PathBuf;

fn root() -> tempfile::TempDir {
    tempfile::tempdir_in(std::env::var_os("ESKA_TEST_ROOT").unwrap()).unwrap()
}

fn cache(root: &Path) -> DiskCache {
    DiskCache {
        root: root.to_owned(),
        source: root.join("src"),
        stats: std::cell::Cell::default(),
        index: None,
        pending: Pending::default(),
    }
}

fn fill(cache: &mut DiskCache, source: u8) {
    for number in 0..ENTRIES {
        cache.queue_summary(&number.to_string(), [source; 32], &(source, number));
    }
}

fn packs(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(PREFIX)
        })
        .collect()
}

#[test]
fn full_groups_are_atomic_and_partial_work_is_disposable() {
    let root = root();
    let mut writer = cache(root.path());
    fill(&mut writer, 1);
    let directory = writer.directory(false).unwrap();
    assert_eq!(packs(&directory).len(), 1);
    assert_eq!(writer.stats().writes, ENTRIES as u64);
    writer.queue_summary("unpublished", [2; 32], &42);
    drop(writer);
    let orphan = directory.join(".interrupted.tmp");
    fs::write(&orphan, b"unrelated").unwrap();
    let mut reader = cache(root.path());
    assert_eq!(reader.get_summary::<u32>("unpublished", [2; 32]), None);
    for i in [0, 100, ENTRIES - 1] {
        let found = reader.get_summary::<(u8, usize)>(&i.to_string(), [1; 32]);
        assert_eq!(found, Some((1, i)));
    }
    assert_eq!(reader.get_summary::<u32>("0", [2; 32]), None);
    assert_eq!(reader.get_summary::<u32>("other", [1; 32]), None);
    assert_eq!(reader.stats().failures, 0);
    assert!(reader.stats().bytes_read < writer_size(&directory) / 2);
    assert_eq!(fs::read(orphan).unwrap(), b"unrelated");
}

fn writer_size(directory: &Path) -> u64 {
    fs::metadata(&packs(directory)[0]).unwrap().len()
}

#[test]
fn damaged_payload_does_not_mask_loose_repair_or_other_rows() {
    let root = root();
    let mut writer = cache(root.path());
    fill(&mut writer, 1);
    let directory = writer.directory(false).unwrap();
    let path = &packs(&directory)[0];
    let mut bytes = fs::read(path).unwrap();
    bytes[4 + ENTRIES * ROW] ^= 1;
    fs::write(path, bytes).unwrap();
    let mut reader = cache(root.path());
    assert_eq!(reader.get_summary::<(u8, usize)>("0", [1; 32]), None);
    assert_eq!(reader.stats().failures, 1);
    assert_eq!(
        reader.get_summary::<(u8, usize)>("1", [1; 32]),
        Some((1, 1))
    );
    reader.queue_summary("0", [1; 32], &(1, 0));
    reader.flush();
    assert_eq!(reader.stats().writes, 1);
    assert_eq!(
        cache(root.path()).get_summary::<(u8, usize)>("0", [1; 32]),
        Some((1, 0))
    );
}

#[test]
fn reject_bad_counts_header_extents_and_oversized_files() {
    let root = root();
    let mut writer = cache(root.path());
    fill(&mut writer, 1);
    let directory = writer.directory(false).unwrap();
    let path = &packs(&directory)[0];
    let good = fs::read(path).unwrap();
    for corrupt in [
        vec![],
        u32::MAX.to_le_bytes().to_vec(),
        good[..good.len() - 1].to_vec(),
        {
            let mut bytes = good.clone();
            bytes[4] ^= 1;
            bytes
        },
    ] {
        fs::write(path, corrupt).unwrap();
        let mut reader = cache(root.path());
        assert_eq!(reader.get_summary::<(u8, usize)>("1", [1; 32]), None);
        assert_eq!(reader.stats().failures, 1);
    }
    fs::File::create(path)
        .unwrap()
        .set_len(MAX_FILE + 1)
        .unwrap();
    let mut reader = cache(root.path());
    assert_eq!(reader.get_summary::<u8>("1", [1; 32]), None);
    assert_eq!(reader.stats().bytes_read, 0);
    let single = directory.join(format!("{}.json", hex(reader.key("old"))));
    fs::File::create(single)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert_eq!(reader.get::<u8>("old", [1; 32]), None);
    assert_eq!(reader.stats().bytes_read, 0);
    for length in [0, u32::MAX] {
        let mut table = good[4..4 + ROW * 2].to_vec();
        table[ROW * 2 - 4..].copy_from_slice(&length.to_le_bytes());
        let mut index = Index::default();
        assert!(index.insert("invalid", &table, 0).is_err());
        assert!(index.entries.is_empty());
    }
}

#[test]
fn byte_budget_and_directory_limit_bound_work() {
    let root = root();
    let mut writer = cache(root.path());
    let large = "x".repeat(DATA / 2);
    for number in 0..12 {
        writer.queue_summary(&number.to_string(), [0; 32], &number);
    }
    writer.queue_summary("first", [0; 32], &large);
    writer.queue_summary("second", [0; 32], &large);
    assert_eq!(writer.stats().writes, 13);
    assert!(writer.pending.bytes <= DATA);
    writer.flush();
    assert_eq!(writer.get_summary::<String>("first", [0; 32]), Some(large));
    writer.index.as_mut().unwrap().files = PACKS;
    fill(&mut writer, 1);
    assert_eq!(writer.stats().failures, 1);
    assert_eq!(writer.stats().writes, 14);
    assert_eq!(writer.pending.bytes, 0);
}

#[test]
fn simultaneous_versions_and_loose_legacy_entries_are_independent() {
    let root = root();
    let mut reader = cache(root.path());
    reader.put("legacy", [0; 32], &5);
    std::thread::scope(|s| {
        for source in [1, 2, 1, 2] {
            let root = root.path();
            s.spawn(move || fill(&mut cache(root), source));
        }
    });
    assert_eq!(packs(&reader.directory(false).unwrap()).len(), 2);
    assert_eq!(reader.get_summary::<u8>("legacy", [0; 32]), Some(5));
    for source in [1, 2] {
        assert_eq!(
            reader.get_summary::<(u8, usize)>("44", [source; 32]),
            Some((source, 44))
        );
    }
    assert_eq!(reader.stats().failures, 0);
}

#[cfg(unix)]
#[test]
fn symlinks_ignore_conflicts_and_read_only_storage_are_non_destructive() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = root();
    let mut writer = cache(root.path());
    fill(&mut writer, 1);
    let directory = writer.directory(false).unwrap();
    let path = &packs(&directory)[0];
    let other = root.path().join("outside");
    fs::rename(path, &other).unwrap();
    symlink(&other, path).unwrap();
    let mut reader = cache(root.path());
    assert_eq!(reader.get_summary::<(u8, usize)>("1", [1; 32]), None);
    fill(&mut reader, 1);
    assert!(path.is_symlink());
    assert_eq!(reader.stats().writes, 0);
    fs::remove_file(path).unwrap();
    fs::rename(other, path).unwrap();
    let ignore = directory.join(".gitignore");
    fs::write(&ignore, b"user rules").unwrap();
    fill(&mut reader, 2);
    assert_eq!(fs::read(&ignore).unwrap(), b"user rules");
    assert_eq!(reader.stats().writes, 0);
    fs::write(&ignore, b"*\n").unwrap();
    let original = fs::metadata(&directory).unwrap().permissions();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
    let mut readonly = cache(root.path());
    assert_eq!(
        readonly.get_summary::<(u8, usize)>("1", [1; 32]),
        Some((1, 1))
    );
    // Privileged test processes can still write through mode bits.
    if tempfile::tempfile_in(&directory).is_err() {
        fill(&mut readonly, 2);
        assert!(readonly.stats().failures > 0);
        assert_eq!(readonly.stats().writes, 0);
    }
    fs::set_permissions(&directory, original).unwrap();
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
}
