use super::*;
use std::{io::ErrorKind, process::Command, sync::Barrier, thread};

#[test]
fn two_creators_preserve_the_winner_and_both_journal_blobs() {
    let root = TestDir::new();
    let target = root.0.join("new.xml");
    let barrier = Barrier::new(2);
    let results = thread::scope(|scope| {
        let workers: Vec<_> = [b"first".as_slice(), b"second"]
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| {
                let staging = root.0.join(i.to_string());
                fs::create_dir(&staging).unwrap();
                let candidate = staging.join("0.after");
                fs::write(&candidate, bytes).unwrap();
                let (barrier, target) = (&barrier, &target);
                scope.spawn(move || {
                    barrier.wait();
                    let result = create_from_staged(&candidate, target, &staging);
                    assert_eq!(fs::read(candidate).unwrap(), bytes);
                    assert!(!staging.join("publish.tmp").exists());
                    (result, bytes)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|(r, _)| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|(r, _)| matches!(r, Err(EditError::Conflict)))
            .count(),
        1
    );
    let winner = results.into_iter().find(|(r, _)| r.is_ok()).unwrap().1;
    assert_eq!(fs::read(target).unwrap(), winner);
}

#[test]
fn occupied_readonly_destination_survives_publication() {
    let root = TestDir::new();
    let target = root.0.join("readonly.xml");
    let candidate = root.0.join("0.after");
    fs::write(&target, b"external").unwrap();
    let original = fs::metadata(&target).unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&target, permissions).unwrap();
    fs::write(&candidate, b"proposal").unwrap();
    assert!(create_from_staged(&candidate, &target, &root.0).is_err());
    assert!(fs::metadata(&target).unwrap().permissions().readonly());
    assert_eq!(fs::read(&target).unwrap(), b"external");
    assert_eq!(fs::read(candidate).unwrap(), b"proposal");
    assert!(!root.0.join("publish.tmp").exists());
    fs::set_permissions(target, original).unwrap();
}

#[test]
fn interrupted_after_move_recovers_without_replaying_create() {
    const CHILD_ROOT: &str = "ESKA_TEST_INTERRUPTED_CREATE_ROOT";
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let root = PathBuf::from(root);
        let source = root.join("src");
        let files = ["one.xml", "two.xml"].map(|name| FileChange {
            path: name.into(),
            before: None,
            after: Some(name.as_bytes().to_vec()),
        });
        let guard = Guard::acquire(&root).unwrap();
        AFTER_FIRST_FILE.set(Some(Box::new(|| std::process::exit(73))));
        guard.publish_files(&source, &files, &[]).unwrap();
        panic!("the process should have exited after its first durable move");
    }
    let root = TestDir::new();
    let source = root.0.join("src");
    fs::create_dir(&source).unwrap();
    let name = thread::current().name().unwrap().to_owned();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name])
        .env(CHILD_ROOT, &root.0)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    assert_eq!(fs::read(source.join("one.xml")).unwrap(), b"one.xml");
    assert_eq!(
        fs::metadata(source.join("two.xml")).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let guard = Guard::acquire(&root.0).unwrap();
    let staging = guard.journal_root().join(DIRECTORY);
    assert_eq!(fs::read(staging.join("0.after")).unwrap(), b"one.xml");
    assert!(!staging.join("publish.tmp").exists());
    assert!(matches!(
        guard.check_clear(&source),
        Err(EditError::RecoveryRequired)
    ));
    let recovery = guard.recovery_status(&source).unwrap();
    assert!(recovery.pending && recovery.conflicts.is_empty());
    guard
        .recover(&source, recovery.snapshot.as_deref().unwrap())
        .unwrap();
    assert_eq!(fs::read_dir(&source).unwrap().count(), 0);
    assert!(!staging.exists());
}
