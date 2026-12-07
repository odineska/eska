use std::{fs, process::Command};

use crate::{
    backend::project::{discovery, save},
    vcs::support::{git, repository},
};

#[test]
fn staged_tree_matches_git_across_directory_replacements_and_shared_prefixes() {
    let fixture = repository();
    let root = &fixture.0;
    git(root, &["config", "user.name", "ESKA Test"]);
    git(root, &["config", "user.email", "eska@example.invalid"]);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    for name in [
        "a",
        "a.b",
        "b/file",
        "same/deep/file",
        "same/second/file",
        "gone/file",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("a")).unwrap();
    fs::create_dir(root.join("a")).unwrap();
    fs::write(root.join("a/file"), "new nested file").unwrap();
    fs::remove_file(root.join("b/file")).unwrap();
    fs::remove_dir(root.join("b")).unwrap();
    fs::write(root.join("b"), "new leaf").unwrap();
    fs::remove_file(root.join("gone/file")).unwrap();
    fs::write(root.join("same/deep/file"), "selected").unwrap();
    fs::write(root.join("я"), "").unwrap();
    git(root, &["add", "-A"]);
    fs::write(root.join("same/deep/file"), "unstaged").unwrap();

    let real_index = root.join(".git/index");
    let before = fs::read(&real_index).unwrap();
    // write-tree populates TREE. Keep the real index in its post-add state.
    let oracle = ".git/oracle-index";
    fs::write(root.join(oracle), &before).unwrap();
    let expected = Command::new("git")
        .current_dir(root)
        .env("GIT_INDEX_FILE", oracle)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(
        expected.status.success(),
        "git write-tree: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let changes = git(
        root,
        &["diff", "--cached", "--no-renames", "--name-only", "-z"],
    );
    let project = discovery::discover(root).unwrap();
    let count = changes.split_inclusive(|&b| b == 0).count();
    let saved = save::execute_staged(&project, "selected").unwrap();
    assert_eq!(saved.files, count);
    assert_eq!(git(root, &["rev-parse", "HEAD^{tree}"]), expected.stdout);
    assert_eq!(fs::read(real_index).unwrap(), before);
    assert_eq!(fs::read(root.join("same/deep/file")).unwrap(), b"unstaged");
}
