use super::*;
use std::{cell::RefCell, fs::OpenOptions, os::windows::fs::OpenOptionsExt, rc::Rc};

fn open_without_share_delete(path: &Path) -> fs::File {
    OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(path)
        .unwrap()
}

fn apply_with_blocked_owner(edit_first: bool) {
    let stand = Stand::new();
    let root = stand.source();
    let config = root.join("Configuration.xml");
    let before = fs::read(&config).unwrap();
    let sibling = root.join("unrelated.txt");
    fs::write(&sibling, b"before").unwrap();
    let mut workspace = stand.workspace();
    let project = workspace.project_mut(&ProjectScope::Standalone).unwrap();
    let request = create_request(MetadataKind::Catalog, "BlockedCatalog", None);
    let plan = project.preview_object(&request).unwrap();
    let first = &plan.files[0];
    assert!(first.before.is_none());
    assert!(
        plan.files
            .iter()
            .skip(1)
            .any(|file| root.join(&file.path) == config)
    );
    let published = root.join(&first.path);
    let first_path = published.clone();
    let expected_first = first.after.clone().unwrap();
    let held = Rc::new(RefCell::new(None));
    let blocker = Rc::clone(&held);
    let locked_path = config.clone();
    let edited = sibling.clone();
    crate::project::metadata_write::AFTER_FIRST_FILE.set(Some(Box::new(move || {
        assert_eq!(fs::read(&first_path).unwrap(), expected_first);
        *blocker.borrow_mut() = Some(open_without_share_delete(&locked_path));
        if edit_first {
            fs::write(first_path, b"external version of published descriptor").unwrap();
        }
        fs::write(edited, b"external").unwrap();
    })));
    let result = project.apply_object(&plan.prepared);
    if edit_first {
        assert!(matches!(
            result,
            Err(ObjectError::Edit(EditError::RecoveryRequired))
        ));
    } else {
        assert!(
            matches!(result, Err(ObjectError::Edit(EditError::Io(ref e))) if matches!(e.raw_os_error(), Some(5 | 32)))
        );
    }
    assert!(held.borrow_mut().take().is_some());
    if edit_first {
        let owner = project.project();
        let state = || {
            Guard::acquire(owner.root())
                .unwrap()
                .recovery_status(owner.source())
                .unwrap()
        };
        let recover = |token: &str| crate::project::metadata_write::recover_project(owner, token);
        let status = state();
        assert!(status.pending);
        assert_eq!(status.conflicts, vec![first.path.clone()]);
        assert!(matches!(
            recover(status.snapshot.as_deref().unwrap()),
            Err(EditError::Conflict)
        ));
        assert_eq!(
            fs::read(&published).unwrap(),
            b"external version of published descriptor"
        );
        // Explicit fixture reconciliation retains the user's copy and puts the new path back
        // into a state recognized by the journal. Recovery itself never discards the edit.
        let retained = stand.0.join("retained-editor-draft.xml");
        fs::rename(&published, &retained).unwrap();
        let reconciled = state();
        assert!(reconciled.pending && reconciled.conflicts.is_empty());
        assert!(matches!(
            recover("wrong-snapshot"),
            Err(EditError::Conflict)
        ));
        recover(reconciled.snapshot.as_deref().unwrap()).unwrap();
        assert_eq!(
            fs::read(retained).unwrap(),
            b"external version of published descriptor"
        );
        assert!(!state().pending);
    }
    drop(workspace);
    let mut reopened = stand.workspace();
    let project = reopened.project_mut(&ProjectScope::Standalone).unwrap();
    assert!(
        project
            .reveal_declared_object(plan.object_id.as_ref().unwrap())
            .is_err()
    );
    assert_eq!(fs::read(config).unwrap(), before);
    for file in plan.files.iter().filter(|file| file.before.is_none()) {
        assert!(!root.join(&file.path).exists(), "{:?}", file.path);
    }
    for directory in plan.directories.iter().filter(|dir| !dir.before) {
        assert!(!root.join(&directory.path).exists());
    }
    assert_eq!(fs::read(sibling).unwrap(), b"external");
    assert!(!stand.0.join(".eska/metadata/objects").exists());
}

#[test]
fn locked_owner_after_first_created_file_rolls_back_real_object_plan() {
    apply_with_blocked_owner(false);
}

#[test]
fn locked_owner_with_an_external_edit_requires_snapshot_bound_recovery() {
    apply_with_blocked_owner(true);
}
