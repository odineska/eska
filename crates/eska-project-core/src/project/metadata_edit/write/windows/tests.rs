use super::*;
use std::{cell::Cell, fs::OpenOptions, io::Write, os::windows::fs::OpenOptionsExt};

#[derive(Clone, Copy)]
enum DuringBlock {
    Release,
    ReplaceWithSameBytes,
    Write,
    ReadOnly,
    KeepOpen,
}

fn blocked(action: DuringBlock) {
    let base = std::env::var_os("ESKA_TEST_ROOT").unwrap();
    let stand = tempfile::tempdir_in(base).unwrap();
    let root = stand.path().canonicalize().unwrap();
    let path = root.join("Descriptor.xml");
    let sibling = root.join("Other.xml");
    fs::write(&path, b"before").unwrap();
    fs::write(&sibling, b"neighbor").unwrap();
    let mut hold = Some(
        OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap(),
    );
    let id = file_id(hold.as_ref().unwrap()).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    let original_path = root.clone();
    let relative = Path::new("Descriptor.xml");
    let (temporary, mut writer) = super::super::temporary(&root).unwrap();
    writer.write_all(b"after").unwrap();
    writer.sync_all().unwrap();
    drop(writer);
    let count = Cell::new(0);
    let result = replace(
        &temporary,
        &Expected {
            path: &path,
            id,
            bytes: b"before",
            permissions: &permissions,
        },
        b"after",
        || super::super::checked_path(&original_path, relative),
        |_| {
            count.set(count.get() + 1);
            if matches!(action, DuringBlock::KeepOpen) {
                return;
            }
            assert_eq!(count.get(), 1);
            drop(hold.take());
            match action {
                DuringBlock::Release | DuringBlock::KeepOpen => (),
                DuringBlock::ReplaceWithSameBytes => {
                    let other = root.join("editor-save.tmp");
                    fs::write(&other, b"before").unwrap();
                    fs::rename(other, &path).unwrap();
                }
                DuringBlock::Write => fs::write(&path, b"external").unwrap(),
                DuringBlock::ReadOnly => {
                    let mut mode = permissions.clone();
                    mode.set_readonly(true);
                    fs::set_permissions(&path, mode).unwrap();
                }
            }
        },
    );
    drop(temporary);
    drop(hold);
    match action {
        DuringBlock::Release => {
            result.unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"after");
            let final_id = file_id(&File::open(&path).unwrap()).unwrap();
            super::super::publish_bytes(&root, relative, b"after", b"after", None).unwrap();
            assert!(file_id(&File::open(&path).unwrap()).unwrap() == final_id);
        }
        DuringBlock::ReplaceWithSameBytes => {
            assert!(matches!(result, Err(EditError::Conflict)));
            assert!(file_id(&File::open(&path).unwrap()).unwrap() != id);
            assert_eq!(fs::read(&path).unwrap(), b"before");
        }
        DuringBlock::Write => {
            assert!(matches!(result, Err(EditError::Conflict)));
            assert_eq!(fs::read(&path).unwrap(), b"external");
        }
        DuringBlock::ReadOnly => {
            assert!(matches!(result, Err(EditError::ReadOnly)));
            assert!(fs::metadata(&path).unwrap().permissions().readonly());
            assert_eq!(fs::read(&path).unwrap(), b"before");
            fs::set_permissions(&path, permissions).unwrap();
        }
        DuringBlock::KeepOpen => {
            assert!(
                matches!(result, Err(EditError::Io(ref e)) if matches!(e.raw_os_error(), Some(5 | 32)))
            );
            assert_eq!(count.get(), 5);
            assert_eq!(fs::read(&path).unwrap(), b"before");
        }
    }
    assert!(count.get() > 0);
    assert_eq!(fs::read(sibling).unwrap(), b"neighbor");
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[test]
fn reader_releases_after_first_refusal() {
    blocked(DuringBlock::Release);
}
#[test]
fn concurrent_save_replaces_file_without_changing_bytes() {
    blocked(DuringBlock::ReplaceWithSameBytes);
}
#[test]
fn concurrent_edit_preserves_its_bytes() {
    blocked(DuringBlock::Write);
}
#[test]
fn concurrent_readonly_remains_effective() {
    blocked(DuringBlock::ReadOnly);
}
#[test]
fn permanent_lock_returns_native_error() {
    blocked(DuringBlock::KeepOpen);
}
