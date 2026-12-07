//! Autonomous SCM process contract and targeted mutation safety.
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
#[path = "../../../tests/support/mod.rs"]
mod support;
fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
fn bridge(root: &Path, locale: &str, args: &[&str], paths: Option<Value>, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .args(["--lang", locale, "--project-dir"])
        .arg(root)
        .arg("__bridge")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(paths) = paths {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(paths.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn unborn_crud_exact_rename_binary_and_locale_independence() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("a"), b"\0\xffabc").unwrap();
    bridge(
        root,
        "ru",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(["a"])),
        true,
    );
    let blob = bridge(
        root,
        "en",
        &["scm-blob", "--revision", "index", "--", "a"],
        None,
        true,
    );
    assert_eq!(blob["data"]["content"], "AP9hYmM=");
    bridge(root, "ru", &["scm-files", "unstage", "--", "a"], None, true);
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-blob", "--revision", "index", "--", "a"],
            None,
            true
        )["data"]["content"],
        Value::Null
    );
    bridge(root, "en", &["scm-files", "stage", "--", "a"], None, true);
    git(root, &["commit", "-m", "base"]);
    fs::rename(root.join("a"), root.join("b")).unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(["a", "b"])),
        true,
    );
    let status = bridge(root, "en", &["scm-status"], None, true);
    assert_eq!(status, bridge(root, "ru", &["scm-status"], None, true));
    assert_eq!(status["data"]["renames"][0]["from"], "a");
    bridge(root, "en", &["scm-files", "unstage", "--", "b"], None, true);
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-blob", "--revision", "index", "--", "a"],
            None,
            true
        )["data"]["content"],
        "AP9hYmM="
    );
    bridge(root, "en", &["scm-files", "discard", "--", "a"], None, true);
    assert_eq!(fs::read(root.join("a")).unwrap(), b"\0\xffabc");
    bridge(root, "en", &["scm-files", "discard", "--", "b"], None, true);
    assert!(!root.join("b").exists());
}
#[test]
fn tree_blobs_read_the_selected_commit_without_a_usable_index() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    let read = |revision: &str, path: &str, success| {
        bridge(
            root,
            "en",
            &["scm-blob", "--revision", revision, "--", path],
            None,
            success,
        )
    };
    assert!(read("head", "a", true)["data"]["content"].is_null());
    fs::write(root.join("a"), "old").unwrap();
    git(root, &["add", "a"]);
    git(root, &["commit", "-qm", "old"]);
    git(root, &["tag", "-a", "old", "-m", "old"]);
    let oid = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(oid.status.success());
    let oid = String::from_utf8(oid.stdout).unwrap();
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},module", oid.trim()),
        ],
    );
    fs::write(root.join("a"), "new").unwrap();
    git(root, &["add", "a"]);
    git(root, &["commit", "-qm", "new"]);
    fs::write(root.join("a"), "draft").unwrap();
    fs::write(root.join(".git/index"), b"broken index").unwrap();
    for revision in ["head", "HEAD"] {
        assert_eq!(read(revision, "a", true)["data"]["content"], "bmV3");
    }
    for revision in ["refs/tags/old", oid.trim()] {
        assert_eq!(read(revision, "a", true)["data"]["content"], "b2xk");
        assert!(read(revision, "missing", true)["data"]["content"].is_null());
        assert_eq!(read(revision, "../a", false)["error"], "path");
        assert_eq!(read(revision, ".git/HEAD", false)["error"], "path");
    }
    assert_eq!(read("head", "module", false)["error"], "path");
    assert!(read("head", "module/file", true)["data"]["content"].is_null());
    assert_eq!(read("refs/tags/absent", "a", false)["error"], "revision");
    for revision in ["index", "base", "ours", "theirs"] {
        assert_eq!(read(revision, "a", false)["error"], "index");
    }
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), b"broken index");
    assert_eq!(fs::read(root.join("a")).unwrap(), b"draft");
}

#[test]
fn edited_form_rename_uses_index_content_even_with_an_unstaged_replacement() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    let old = "Form[1]/Ext/Form.xml";
    let new = "New form/Ext/Form.xml";
    git(root, &["init"]);
    fs::create_dir_all(root.join("Form[1]/Ext")).unwrap();
    fs::create_dir_all(root.join("New form/Ext")).unwrap();
    let mut text = String::new();
    for i in 1..=100 {
        writeln!(&mut text, "<Field id=\"{i}\"/>").unwrap();
    }
    fs::write(root.join(old), &text).unwrap();
    fs::write(root.join("other.bsl"), b"base").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["mv", old, new]);
    fs::write(root.join(new), text.replacen("Field", "RenamedField", 1)).unwrap();
    git(root, &["add", "--", new]);
    fs::write(root.join(new), b"<different/>").unwrap();
    fs::write(root.join("other.bsl"), b"staged").unwrap();
    git(root, &["add", "--", "other.bsl"]);
    fs::write(root.join("other.bsl"), b"pending").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "unstage", "--", "other.bsl"],
        None,
        true,
    );
    git(root, &["diff", "--cached", "--quiet", "--", "other.bsl"]);
    assert_eq!(fs::read(root.join("other.bsl")).unwrap(), b"pending");
    let index = fs::read(root.join(".git/index")).unwrap();
    let status = bridge(root, "en", &["scm-status"], None, true);
    assert_eq!(
        status["data"]["renames"],
        json!([{ "from": old, "from_encoding": "utf-8", "to": new, "to_encoding": "utf-8", "stage": "index" }])
    );
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    bridge(root, "en", &["scm-files", "unstage", "--", new], None, true);
    git(root, &["diff", "--cached", "--quiet"]);
    assert_eq!(fs::read(root.join(new)).unwrap(), b"<different/>");
}
#[test]
fn batch_stage_and_discard_keep_literal_paths_and_unselected_changes() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::create_dir(root.join("removed")).unwrap();
    for path in [
        "literal[1].bsl",
        "literal1.bsl",
        "removed/deleted.bsl",
        "other.bsl",
    ] {
        fs::write(root.join(path), "base\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("literal[1].bsl"), "selected\n").unwrap();
    fs::write(root.join("literal1.bsl"), "unselected wildcard match\n").unwrap();
    fs::write(root.join("other.bsl"), "unselected\n").unwrap();
    fs::remove_file(root.join("removed/deleted.bsl")).unwrap();
    fs::remove_dir(root.join("removed")).unwrap();
    bridge(
        root,
        "ru",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!([
            "literal[1].bsl",
            "removed/deleted.bsl",
            "literal[1].bsl"
        ])),
        true,
    );
    let staged = Command::new("git")
        .current_dir(root)
        .args(["diff", "--cached", "--name-only", "-z"])
        .output()
        .unwrap();
    assert!(staged.status.success());
    assert_eq!(staged.stdout, b"literal[1].bsl\0removed/deleted.bsl\0");
    fs::write(root.join("literal[1].bsl"), "later unstaged\n").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "literal[1].bsl"],
        None,
        true,
    );
    assert_eq!(
        fs::read(root.join("literal[1].bsl")).unwrap(),
        b"selected\n"
    );
    assert_eq!(
        fs::read(root.join("literal1.bsl")).unwrap(),
        b"unselected wildcard match\n"
    );
    assert_eq!(fs::read(root.join("other.bsl")).unwrap(), b"unselected\n");
    assert!(!root.join("removed/deleted.bsl").exists());
}

#[cfg(unix)]
#[test]
fn stage_preserves_native_non_utf8_paths() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    let path = OsStr::from_bytes(b"raw-\xff.bsl");
    fs::write(root.join(path), "selected\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .args(["--lang", "ru", "--project-dir"])
        .arg(root)
        .args(["__bridge", "scm-files", "stage", "--"])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let staged = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-z"])
        .output()
        .unwrap();
    assert!(staged.status.success());
    assert_eq!(staged.stdout, b"raw-\xff.bsl\0");
}

#[test]
fn stage_accepts_staged_only_paths_and_rejects_clean_paths_before_mutation() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    for path in ["staged", "deleted", "clean", "unstaged"] {
        fs::write(root.join(path), "base\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("staged"), "staged\n").unwrap();
    fs::remove_file(root.join("deleted")).unwrap();
    git(root, &["add", "staged", "deleted"]);
    bridge(
        root,
        "ru",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(["staged"])),
        true,
    );
    fs::write(root.join("unstaged"), "keep unstaged\n").unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let failed = bridge(
        root,
        "en",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(["unstaged", "clean"])),
        false,
    );
    assert_eq!(failed["error"], "stale_status");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(root.join("unstaged")).unwrap(), b"keep unstaged\n");
}

#[test]
fn stage_rejects_missing_directory_with_staged_descendant_deletions() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::create_dir(root.join("removed")).unwrap();
    fs::write(root.join("removed/file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("removed/file")).unwrap();
    fs::remove_dir(root.join("removed")).unwrap();
    git(root, &["add", "-A"]);
    let index = fs::read(root.join(".git/index")).unwrap();
    let failed = bridge(
        root,
        "ru",
        &["scm-files", "stage", "--", "removed"],
        None,
        false,
    );
    assert_eq!(failed["error"], "stale_status");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
}

#[test]
fn rejects_recursive_foreign_and_metadata_paths_before_mutation() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("dir/file"), "safe").unwrap();
    for path in ["dir", "../outside", ".git/config", ":(glob)**"] {
        bridge(root, "en", &["scm-files", "stage", "--", path], None, false);
    }
    git(&root.join("dir"), &["init"]);
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "dir/file"],
        None,
        false,
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("dir", root.join("link")).unwrap();
        bridge(
            root,
            "en",
            &["scm-files", "discard", "--", "link/file"],
            None,
            false,
        );
    }
    assert_eq!(fs::read_to_string(root.join("dir/file")).unwrap(), "safe");
}

#[test]
fn conflict_stages_read_without_worktree_and_discard_is_refused() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "file"]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["checkout", "-b", "other"]);
    fs::write(root.join("file"), "theirs\n").unwrap();
    git(root, &["commit", "-am", "theirs"]);
    git(root, &["checkout", "-b", "ours", "HEAD~1"]);
    fs::write(root.join("file"), "ours\n").unwrap();
    git(root, &["commit", "-am", "ours"]);
    let merge = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "merge",
            "other",
        ])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let status = bridge(root, "ru", &["scm-status"], None, true);
    assert_eq!(
        status["data"]["conflicts"],
        json!([{"path":"file","path_encoding":"utf-8","base":true,"ours":true,"theirs":true}])
    );
    let monitored = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .args(["--project-dir"])
        .arg(root)
        .args(["monitor", "--events-stdin", "--format", "json"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(monitored.status.success(), "{monitored:?}");
    let snapshot: Value = serde_json::from_slice(&monitored.stdout).unwrap();
    assert_eq!(snapshot["conflicts"], status["data"]["conflicts"]);
    fs::remove_file(root.join("file")).unwrap();
    for (revision, expected) in [
        ("base", "YmFzZQo="),
        ("ours", "b3Vycwo="),
        ("theirs", "dGhlaXJzCg=="),
    ] {
        assert_eq!(
            bridge(
                root,
                "en",
                &["scm-blob", "--revision", revision, "--", "file"],
                None,
                true
            )["data"]["content"],
            expected
        );
    }
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "file"],
        None,
        false,
    );
    assert!(!root.join("file").exists());
    fs::write(root.join("file"), "resolved\n").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "file"],
        None,
        true,
    );
    let unresolved = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--unmerged"])
        .output()
        .unwrap();
    assert!(unresolved.status.success());
    assert_eq!(unresolved.stdout, b"");
}

#[test]
fn oversized_blob_is_refused_and_discard_preserves_index_and_sibling() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("large"), vec![0; 32 * 1024 * 1024 + 1]).unwrap();
    fs::write(root.join("file"), "staged\n").unwrap();
    fs::write(root.join("sibling"), "keep\n").unwrap();
    git(root, &["add", "."]);
    bridge(
        root,
        "en",
        &["scm-blob", "--revision", "index", "--", "large"],
        None,
        false,
    );
    fs::write(root.join("file"), "unstaged\n").unwrap();
    fs::write(root.join("sibling"), "other change\n").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "file"],
        None,
        true,
    );
    assert_eq!(fs::read_to_string(root.join("file")).unwrap(), "staged\n");
    assert_eq!(
        fs::read_to_string(root.join("sibling")).unwrap(),
        "other change\n"
    );
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-blob", "--revision", "index", "--", "file"],
            None,
            true
        )["data"]["content"],
        "c3RhZ2VkCg=="
    );
}

#[test]
fn rejects_nested_linked_worktree_and_gitlink_without_metadata() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("base"), "base").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["worktree", "add", "--detach", "foreign", "HEAD"]);
    fs::write(root.join("foreign/base"), "foreign dirty").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "foreign/base"],
        None,
        false,
    );
    assert_eq!(
        fs::read_to_string(root.join("foreign/base")).unwrap(),
        "foreign dirty"
    );
    fs::create_dir(root.join("submodule")).unwrap();
    fs::write(root.join("submodule/file"), "keep").unwrap();
    let revision = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let revision = String::from_utf8(revision.stdout).unwrap();
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},submodule", revision.trim()),
        ],
    );
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "submodule/file"],
        None,
        false,
    );
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "submodule"],
        None,
        false,
    );
    assert_eq!(
        fs::read_to_string(root.join("submodule/file")).unwrap(),
        "keep"
    );
}

#[test]
fn repeated_reads_are_stable_and_repeated_discard_fails_closed() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    for operation in ["scm-root", "scm-status"] {
        let first = bridge(root, "en", &[operation], None, true);
        assert_eq!(first, bridge(root, "en", &[operation], None, true));
    }
    fs::write(root.join("file"), "dirty\n").unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "file"],
        None,
        true,
    );
    let repeat = bridge(
        root,
        "en",
        &["scm-files", "discard", "--", "file"],
        None,
        false,
    );
    assert_eq!(repeat["error"], "stale_status");
    assert_eq!(fs::read_to_string(root.join("file")).unwrap(), "base\n");
    let mut snapshot = bridge(root, "en", &["scm-status"], None, true)["data"].clone();
    snapshot.as_object_mut().unwrap().remove("renames");
    snapshot.as_object_mut().unwrap().remove("conflicts");
    assert_eq!(snapshot["schema_version"], 1);
    assert_eq!(snapshot["kind"], "snapshot");
    assert_eq!(snapshot["repository"]["head"], "attached");
    assert_eq!(snapshot["changes"], json!([]));
}

#[test]
fn local_branch_contract_is_sorted_locale_independent_and_manifest_free() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["branch", "topic/ветка"]);
    git(root, &["branch", "alpha"]);
    git(root, &["tag", "tag-only"]);
    git(
        root,
        &["update-ref", "refs/remotes/origin/remote-only", "HEAD"],
    );
    git(root, &["pack-refs", "--all"]);
    let expected = json!({"branches":[
        {"name":"alpha","name_encoding":"utf-8"},
        {"name":"main","name_encoding":"utf-8"},
        {"name":"topic/ветка","name_encoding":"utf-8"}
    ]});
    for locale in ["ru-RU", "en-US"] {
        let discovered = bridge(root, locale, &["scm-root"], None, true);
        assert_eq!(discovered["data"]["branches_available"], true);
        assert_eq!(discovered["data"]["mutations_available"], true);
        let listed = bridge(root, locale, &["scm-branches"], None, true);
        assert_eq!(listed["operation"], "scm_branches");
        assert_eq!(listed["schema_version"], 1);
        assert_eq!(listed["error"], Value::Null);
        assert_eq!(listed["data"], expected);
        git(root, &["checkout", "--detach"]);
        let switched = bridge(
            root,
            locale,
            &["scm-checkout", "--", "topic/ветка"],
            None,
            true,
        );
        assert_eq!(switched["operation"], "scm_checkout");
        assert_eq!(switched["data"], json!({}));
        assert_eq!(switched["error"], Value::Null);
        assert_eq!(
            bridge(root, locale, &["scm-status"], None, true)["data"]["repository"]["branch"],
            "topic/ветка"
        );
        for (name, reason) in [
            ("--force", "branch_invalid"),
            ("-", "branch_invalid"),
            ("@{-1}", "branch_invalid"),
            ("HEAD", "branch_invalid"),
            ("@", "branch_invalid"),
            ("main~1", "branch_invalid"),
            ("origin/remote-only", "branch_not_found"),
            ("tag-only", "branch_not_found"),
            ("absent", "branch_not_found"),
        ] {
            let rejected = bridge(root, locale, &["scm-checkout", "--", name], None, false);
            assert_eq!(rejected["error"], reason, "{name}");
            assert_eq!(rejected["data"], Value::Null);
        }
    }
}

#[test]
fn branch_checkout_preserves_conflicting_tracked_staged_untracked_and_ignored_files() {
    for locale in ["ru-RU", "en-US"] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init", "-b", "main"]);
        fs::write(root.join("file"), "base\n").unwrap();
        fs::write(root.join(".gitignore"), "ignored\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        git(root, &["checkout", "-b", "target"]);
        for path in ["file", "untracked", "ignored"] {
            fs::write(root.join(path), "target\n").unwrap();
            git(root, &["add", "-f", "--", path]);
        }
        git(root, &["commit", "-m", "target"]);
        git(root, &["checkout", "main"]);
        for (path, staged) in [
            ("file", false),
            ("file", true),
            ("untracked", false),
            ("ignored", false),
        ] {
            fs::write(root.join(path), "keep my work\n").unwrap();
            if staged {
                git(root, &["add", "file"]);
            }
            let head = fs::read(root.join(".git/HEAD")).unwrap();
            let rejected = bridge(root, locale, &["scm-checkout", "--", "target"], None, false);
            assert_eq!(
                rejected["error"],
                if path == "ignored" {
                    "checkout_failed"
                } else {
                    "dirty"
                }
            );
            assert_eq!(
                fs::read_to_string(root.join(path)).unwrap(),
                "keep my work\n"
            );
            assert_eq!(fs::read(root.join(".git/HEAD")).unwrap(), head);
            // Git may refresh stat entries while refusing checkout; staged content
            // must remain unchanged even if that non-semantic refresh occurs.
            if staged {
                let blob = bridge(
                    root,
                    locale,
                    &["scm-blob", "--revision", "index", "--", "file"],
                    None,
                    true,
                );
                assert_eq!(blob["data"]["content"], "a2VlcCBteSB3b3JrCg==");
                git(root, &["restore", "--staged", "file"]);
            } else {
                assert_eq!(
                    bridge(
                        root,
                        locale,
                        &["scm-blob", "--revision", "index", "--", "file"],
                        None,
                        true
                    )["data"]["content"],
                    "YmFzZQo="
                );
            }
            if path == "file" {
                git(root, &["restore", "file"]);
            } else {
                fs::remove_file(root.join(path)).unwrap();
            }
        }
        let foreign = root.join("other-worktree");
        git(root, &["worktree", "add", "other-worktree", "target"]);
        let rejected = bridge(root, locale, &["scm-checkout", "--", "target"], None, false);
        assert_eq!(rejected["error"], "checkout_failed");
        assert_eq!(fs::read_to_string(root.join("file")).unwrap(), "base\n");
        assert_eq!(
            fs::read_to_string(foreign.join("file")).unwrap(),
            "target\n"
        );
    }
}

#[test]
fn branches_capability_is_false_without_git_and_reads_remain_available() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    let empty_path = root.join("empty-path");
    fs::create_dir(&empty_path).unwrap();
    for locale in ["ru-RU", "en-US"] {
        for (operation, success) in [
            ("scm-root", true),
            ("scm-status", true),
            ("scm-history", true),
            ("scm-branches", false),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
                .env("PATH", &empty_path)
                .args(["--lang", locale, "--project-dir"])
                .arg(root)
                .args(["__bridge", operation])
                .output()
                .unwrap();
            assert_eq!(output.status.success(), success, "{output:?}");
            assert!(output.stderr.is_empty(), "{output:?}");
            let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
            if operation == "scm-root" {
                assert_eq!(reply["data"]["safe_switch_available"], true);
                assert_eq!(reply["data"]["clean_switch_available"], true);
                assert_eq!(reply["data"]["history_available"], true);
                assert_eq!(reply["data"]["branches_available"], false);
                assert_eq!(reply["data"]["mutations_available"], false);
            } else if !success {
                assert_eq!(reply["error"], "git_unavailable");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn branch_listing_preserves_non_utf8_names() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    let head = fs::read(root.join(".git/refs/heads/main")).unwrap();
    fs::write(
        root.join(".git/refs/heads")
            .join(OsStr::from_bytes(b"raw-\xff")),
        head,
    )
    .unwrap();
    for locale in ["ru-RU", "en-US"] {
        assert_eq!(
            bridge(root, locale, &["scm-branches"], None, true)["data"]["branches"],
            json!([
                {"name":"main","name_encoding":"utf-8"},
                {"name":"%72%61%77%2D%FF","name_encoding":"percent"}
            ])
        );
    }
}

#[test]
fn branch_picker_creates_from_exact_refs_and_preserves_existing_names() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    git(root, &["commit", "--allow-empty", "-m", "base"]);
    git(root, &["tag", "v1"]);
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/repository",
        ],
    );
    git(root, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    for locale in ["ru", "en"] {
        let refs = bridge(root, locale, &["scm-refs"], None, true);
        assert!(
            refs["data"]["refs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reference| reference["kind"] == "tag" && reference["name"] == "v1")
        );
        let branch = format!("created-{locale}");
        bridge(
            root,
            locale,
            &[
                "scm-switch",
                "--kind",
                "tag",
                "--branch",
                &branch,
                "--",
                "v1",
            ],
            None,
            true,
        );
        assert_eq!(
            bridge(root, locale, &["scm-status"], None, true)["data"]["repository"]["branch"],
            branch
        );
        assert_eq!(
            bridge(
                root,
                locale,
                &[
                    "scm-switch",
                    "--kind",
                    "head",
                    "--branch",
                    &branch,
                    "--",
                    "HEAD"
                ],
                None,
                false
            )["error"],
            "branch_exists"
        );
        assert_eq!(
            bridge(
                root,
                locale,
                &[
                    "scm-switch",
                    "--kind",
                    "head",
                    "--branch",
                    "bad..name",
                    "--",
                    "HEAD"
                ],
                None,
                false
            )["error"],
            "branch_invalid"
        );
        bridge(
            root,
            locale,
            &["scm-switch", "--kind", "tag", "--", "v1"],
            None,
            true,
        );
        assert!(
            bridge(root, locale, &["scm-status"], None, true)["data"]["repository"]["branch"]
                .is_null()
        );
    }
    bridge(
        root,
        "en",
        &["scm-switch", "--kind", "remote", "--", "origin/topic"],
        None,
        true,
    );
}

#[test]
fn branch_picker_supports_unborn_and_rejects_missing_refs_and_occupied_branches() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    bridge(
        root,
        "en",
        &[
            "scm-switch",
            "--kind",
            "head",
            "--branch",
            "topic",
            "--",
            "HEAD",
        ],
        None,
        true,
    );
    git(root, &["commit", "--allow-empty", "-m", "base"]);
    let commit = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let commit = std::str::from_utf8(&commit.stdout).unwrap().trim();
    bridge(
        root,
        "ru",
        &[
            "scm-switch",
            "--kind",
            "commit",
            "--branch",
            "from-commit",
            "--",
            commit,
        ],
        None,
        true,
    );
    bridge(
        root,
        "ru",
        &["scm-switch", "--kind", "commit", "--", commit],
        None,
        true,
    );
    for (kind, target) in [
        ("local", "missing"),
        ("local", "--detach"),
        ("commit", "HEAD~1"),
        ("commit", "0000000"),
        ("head", "other"),
    ] {
        bridge(
            root,
            "en",
            &["scm-switch", "--kind", kind, "--", target],
            None,
            false,
        );
    }
    git(root, &["worktree", "add", "linked", "from-commit"]);
    bridge(
        root,
        "ru",
        &["scm-switch", "--kind", "local", "--", "from-commit"],
        None,
        false,
    );
}

#[test]
fn branch_picker_commit_prefix_does_not_resolve_hexadecimal_refs() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    git(root, &["commit", "--allow-empty", "-m", "base"]);
    let commit = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let commit = std::str::from_utf8(&commit.stdout).unwrap().trim();
    git(
        root,
        &[
            "-c",
            "advice.detachedHead=false",
            "commit",
            "--allow-empty",
            "-m",
            "other",
        ],
    );
    git(root, &["branch", &commit[..7]]);
    bridge(
        root,
        "en",
        &["scm-switch", "--kind", "commit", "--", &commit[..7]],
        None,
        true,
    );
    let actual = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(
        std::str::from_utf8(&actual.stdout).unwrap().trim(),
        commit,
        "a hexadecimal ref must not shadow an object prefix"
    );
}

/// Every picker action rejects a dirty source before changing HEAD or shelves.
#[test]
fn branch_picker_refuses_dirty_create_remote_tag_and_detached_transitions() {
    for selection in [
        vec!["--kind", "head", "--branch", "created", "--", "HEAD"],
        vec!["--kind", "remote", "--", "origin/remote-topic"],
        vec!["--kind", "tag", "--", "v1"],
        vec!["--kind", "local", "--detached", "--", "topic"],
    ] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init", "--initial-branch=main"]);
        fs::write(root.join("file"), b"base").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        git(root, &["branch", "topic"]);
        git(root, &["tag", "v1"]);
        git(root, &["remote", "add", "origin", "."]);
        git(
            root,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        );
        git(
            root,
            &["update-ref", "refs/remotes/origin/remote-topic", "HEAD"],
        );
        fs::write(root.join("file"), b"staged\r\n").unwrap();
        git(root, &["add", "file"]);
        fs::write(root.join("file"), b"unstaged\r\n").unwrap();
        fs::write(root.join("new"), b"untracked").unwrap();
        let index = fs::read(root.join(".git/index")).unwrap();
        let mut args = vec!["scm-switch"];
        args.extend(selection);
        let head = fs::read(root.join(".git/HEAD")).unwrap();
        assert_eq!(bridge(root, "ru", &args, None, false)["error"], "dirty");
        assert_eq!(fs::read(root.join(".git/HEAD")).unwrap(), head);
        assert!(!root.join(".git/eska-shelves").exists());
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(root.join("file")).unwrap(), b"unstaged\r\n");
        assert_eq!(fs::read(root.join("new")).unwrap(), b"untracked");
    }
}

#[test]
fn history_reads_merge_multi_tip_refs_and_snapshot_paging() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    let empty = bridge(root, "en", &["scm-history"], None, true);
    assert_eq!(empty["data"]["head"]["unborn"], true);
    assert_eq!(empty["data"]["commits"], json!([]));
    git(root, &["commit", "--allow-empty", "-m", "base"]);
    git(root, &["checkout", "-b", "side"]);
    git(root, &["commit", "--allow-empty", "-m", "side"]);
    git(root, &["tag", "-a", "release", "-m", "release"]);
    git(root, &["update-ref", "refs/remotes/origin/side", "HEAD"]);
    git(root, &["checkout", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "main"]);
    git(root, &["merge", "--no-ff", "side", "-m", "merge"]);
    git(root, &["checkout", "-b", "other", "HEAD~1"]);
    git(root, &["commit", "--allow-empty", "-m", "other"]);
    git(root, &["checkout", "main"]);
    let all = bridge(root, "en", &["scm-history"], None, true);
    assert_eq!(all, bridge(root, "ru", &["scm-history"], None, true));
    let commits = all["data"]["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 5);
    let merge = commits.iter().find(|c| c["subject"] == "merge").unwrap();
    assert_eq!(merge["parents"].as_array().unwrap().len(), 2);
    let side = commits.iter().find(|c| c["subject"] == "side").unwrap();
    for kind in ["local", "remote", "tag"] {
        assert!(
            side["refs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["kind"] == kind)
        );
    }
    let mut paged = Vec::new();
    let mut cursor = None::<String>;
    loop {
        let mut args = vec!["scm-history", "--limit", "1"];
        if let Some(cursor) = cursor.as_deref() {
            args.extend(["--cursor", cursor]);
        }
        let page = bridge(root, "en", &args, None, true);
        paged.extend(page["data"]["commits"].as_array().unwrap().clone());
        cursor = page["data"]["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(&paged, commits);
    let first = bridge(root, "en", &["scm-history", "--limit", "1"], None, true);
    let cursor = first["data"]["next_cursor"].as_str().unwrap();
    git(root, &["checkout", "--detach"]);
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-history", "--cursor", cursor],
            None,
            false
        )["error"],
        "stale_cursor"
    );
    assert_eq!(
        bridge(root, "en", &["scm-history"], None, true)["data"]["head"]["detached"],
        true
    );
    assert_eq!(
        bridge(root, "en", &["scm-history", "--limit", "0"], None, false)["error"],
        "input"
    );
    assert_eq!(
        bridge(root, "en", &["scm-history", "--cursor", "bad"], None, false)["error"],
        "input"
    );
}

#[test]
fn selected_commit_message_preserves_the_body_and_trailers() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    let body = "Первый абзац.\n\n    Вложенная строка.\n\nRefs: #42";
    git(
        root,
        &[
            "commit",
            "--allow-empty",
            "--cleanup=verbatim",
            "-m",
            "Заголовок",
            "-m",
            body,
        ],
    );
    let history = bridge(root, "en", &["scm-history"], None, true);
    let commit = &history["data"]["commits"][0];
    assert_eq!(commit["subject"], "Заголовок");
    assert!(commit.get("message").is_none());
    assert_eq!(
        bridge(root, "en", &["scm-root"], None, true)["data"]["history_message_available"],
        true
    );
    let args = ["scm-commit-message", commit["id"].as_str().unwrap()];
    let message = bridge(root, "en", &args, None, true);
    assert_eq!(message, bridge(root, "ru", &args, None, true));
    assert_eq!(
        message["data"],
        json!({"message":format!("Заголовок\n\n{body}\n"),"message_encoding":"utf-8","git_encoding":null})
    );
    assert_eq!(
        bridge(root, "en", &["scm-commit-message", "HEAD"], None, false)["error"],
        "input"
    );
    let tree = Command::new("git")
        .current_dir(root)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(tree.status.success());
    let tree = std::str::from_utf8(&tree.stdout).unwrap();
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-commit-message", tree.trim()],
            None,
            false
        )["error"],
        "history"
    );
}

#[test]
fn history_respects_shallow_boundary_and_reports_broken_ancestry() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "main"]);
    git(root, &["commit", "--allow-empty", "-m", "base"]);
    git(root, &["commit", "--allow-empty", "-m", "tip"]);
    let tip = bridge(root, "en", &["scm-history"], None, true)["data"]["commits"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    fs::write(root.join(".git/shallow"), format!("{tip}\n")).unwrap();
    let shallow = bridge(root, "en", &["scm-history"], None, true);
    assert_eq!(shallow["data"]["commits"].as_array().unwrap().len(), 1);
    assert_eq!(shallow["data"]["commits"][0]["parents"], json!([]));
    fs::remove_file(root.join(".git/shallow")).unwrap();
    let full = bridge(root, "en", &["scm-history"], None, true);
    let parent = full["data"]["commits"][1]["id"].as_str().unwrap();
    fs::remove_file(
        root.join(".git/objects")
            .join(&parent[..2])
            .join(&parent[2..]),
    )
    .unwrap();
    assert_eq!(
        bridge(root, "en", &["scm-history"], None, false)["error"],
        "history"
    );
}

#[test]
fn tracked_stage_keeps_git_conversion_stat_cache_and_locking() {
    for locale in ["ru", "en"] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init"]);
        git(root, &["config", "core.autocrlf", "true"]);
        fs::write(root.join(".gitattributes"), "file text\n").unwrap();
        fs::write(root.join("file"), "base\r\n").unwrap();
        fs::write(root.join("deleted"), "base\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        fs::write(root.join("file"), "updated\r\n").unwrap();
        fs::remove_file(root.join("deleted")).unwrap();
        let index = fs::read(root.join(".git/index")).unwrap();
        fs::write(root.join(".git/index.lock"), "external lock").unwrap();
        let rejected = bridge(
            root,
            locale,
            &["scm-files", "stage", "--paths-stdin"],
            Some(json!(["file", "deleted"])),
            false,
        );
        assert_eq!(rejected["error"], "mutation");
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        fs::remove_file(root.join(".git/index.lock")).unwrap();
        bridge(
            root,
            locale,
            &["scm-files", "stage", "--paths-stdin"],
            Some(json!(["file", "deleted"])),
            true,
        );
        let blob = Command::new("git")
            .current_dir(root)
            .args(["show", ":file"])
            .output()
            .unwrap();
        assert!(blob.status.success());
        assert_eq!(blob.stdout, b"updated\n");
        let index = fs::read(root.join(".git/index")).unwrap();
        git(root, &["update-index", "--refresh"]);
        assert_eq!(
            fs::read(root.join(".git/index")).unwrap(),
            index,
            "stage must fill the stat cache, avoiding refresh on the next commit"
        );
        let deleted = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "--", "deleted"])
            .output()
            .unwrap();
        assert_eq!(deleted.stdout, b"");
    }
}

#[test]
fn tracked_stage_preflight_uses_missing_indexed_attributes() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/.gitattributes"), "file text eol=crlf\n").unwrap();
    fs::write(root.join("nested/file"), "base\r\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("nested/.gitattributes")).unwrap();
    // Force a stat mismatch without a Git-visible content difference.
    fs::write(root.join("nested/file"), "base\r\n").unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let rejected = bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "nested/file"],
        None,
        false,
    );
    assert_eq!(rejected["error"], "stale_status");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    fs::write(root.join("nested/file"), "updated\r\n").unwrap();
    bridge(
        root,
        "ru",
        &["scm-files", "stage", "--", "nested/file"],
        None,
        true,
    );
    let blob = Command::new("git")
        .current_dir(root)
        .args(["show", ":nested/file"])
        .output()
        .unwrap();
    assert!(blob.status.success());
    assert_eq!(blob.stdout, b"updated\n");
}

#[cfg(unix)]
#[test]
fn tracked_stage_matches_git_for_filters_symlinks_modes_and_literal_names() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    git(root, &["config", "filter.upper.clean", "tr a-z A-Z"]);
    git(root, &["config", "filter.upper.smudge", "cat"]);
    fs::write(root.join(".gitattributes"), "filtered filter=upper\n").unwrap();
    for path in ["filtered", "line\nbreak", ":(glob)*", "executable"] {
        fs::write(root.join(path), "base\n").unwrap();
    }
    symlink("before", root.join("link")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    for path in ["filtered", "line\nbreak", ":(glob)*", "executable"] {
        fs::write(root.join(path), "updated\n").unwrap();
    }
    fs::set_permissions(root.join("executable"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(root.join("link")).unwrap();
    symlink("after", root.join("link")).unwrap();
    let initial = fs::read(root.join(".git/index")).unwrap();
    git(root, &["add", "--all"]);
    let expected = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--stage", "-z"])
        .output()
        .unwrap();
    fs::write(root.join(".git/index"), initial).unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(["filtered", "line\nbreak", ":(glob)*", "executable"])),
        true,
    );
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "link"],
        None,
        true,
    );
    let actual = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--stage", "-z"])
        .output()
        .unwrap();
    assert!(actual.status.success());
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
fn tracked_stage_preserves_extended_and_fallback_index_layouts() {
    for layout in ["extended", "v4", "split"] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init"]);
        fs::write(root.join("file"), "base\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        fs::write(root.join("intent"), "keep intent\n").unwrap();
        git(root, &["add", "--intent-to-add", "intent"]);
        match layout {
            "extended" => git(root, &["update-index", "--index-version=3"]),
            "v4" => git(root, &["update-index", "--index-version=4"]),
            _ => git(root, &["update-index", "--split-index"]),
        }
        fs::write(root.join("file"), "updated\n").unwrap();
        bridge(
            root,
            "en",
            &["scm-files", "stage", "--", "file"],
            None,
            true,
        );
        let staged = bridge(
            root,
            "ru",
            &["scm-blob", "--revision", "index", "--", "file"],
            None,
            true,
        );
        assert_eq!(staged["data"]["content"], "dXBkYXRlZAo=");
        let intent = Command::new("git")
            .current_dir(root)
            .args(["diff", "--name-only", "--", "intent"])
            .output()
            .unwrap();
        assert!(intent.status.success());
        assert_eq!(intent.stdout, b"intent\n");
    }
}

#[test]
fn tracked_stage_rejects_index_checksum_corruption_before_mutation() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("file"), "updated\n").unwrap();
    let mut index = fs::read(root.join(".git/index")).unwrap();
    let last = index.len() - 1;
    index[last] ^= 1;
    fs::write(root.join(".git/index"), &index).unwrap();
    let rejected = bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "file"],
        None,
        false,
    );
    assert_eq!(rejected["error"], "index");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert!(!root.join(".git/index.lock").exists());
}

#[test]
fn tracked_stream_stage_preserves_stats_and_cached_sibling_trees() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    for directory in ["selected", "sibling"] {
        fs::create_dir(root.join(directory)).unwrap();
        fs::write(root.join(directory).join("file"), "base\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(root.join(directory).join("file"))
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_234_567),
                ),
            )
            .unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    // Include both index layout accelerators; entry offsets remain unchanged.
    git(root, &["config", "index.threads", "2"]);
    git(root, &["update-index", "--force-write-index"]);
    let baseline = fs::read(root.join(".git/index")).unwrap();
    let baseline_repo = gix::open(root).unwrap();
    let baseline_index = baseline_repo.index().unwrap();
    let sibling = baseline_index
        .tree()
        .unwrap()
        .children
        .iter()
        .find(|tree| tree.name.as_slice() == b"sibling")
        .unwrap()
        .clone();
    fs::write(root.join("selected/file"), "updated\n").unwrap();
    git(root, &["add", "selected/file"]);
    let expected = Command::new("git")
        .current_dir(root)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(expected.status.success());
    fs::write(root.join(".git/index"), baseline).unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "selected/file"],
        None,
        true,
    );
    let index = gix::open(root).unwrap().index().unwrap();
    let tree = index.tree().unwrap();
    assert_eq!(tree.num_entries, None);
    assert_eq!(
        tree.children
            .iter()
            .find(|tree| tree.name.as_slice() == b"sibling"),
        Some(&sibling)
    );
    assert_eq!(
        tree.children
            .iter()
            .find(|tree| tree.name.as_slice() == b"selected")
            .unwrap()
            .num_entries,
        None
    );
    let stats = index
        .entries()
        .iter()
        .map(|entry| (entry.path(&index).to_owned(), entry.stat))
        .collect::<Vec<_>>();
    git(root, &["update-index", "--refresh"]);
    let refreshed = gix::open(root).unwrap().index().unwrap();
    assert_eq!(
        refreshed
            .entries()
            .iter()
            .map(|entry| (entry.path(&refreshed).to_owned(), entry.stat))
            .collect::<Vec<_>>(),
        stats
    );
    let actual = Command::new("git")
        .current_dir(root)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(actual.status.success());
    assert_eq!(actual.stdout, expected.stdout);
}

#[cfg(unix)]
#[test]
fn tracked_stream_stage_rejects_filter_worktree_race_and_releases_lock() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    git(root, &["config", "filter.mutate.clean", "cat"]);
    fs::write(root.join(".gitattributes"), "file filter=mutate\n").unwrap();
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("file"), "updated\n").unwrap();
    fs::write(
        root.join(".git/mutate-filter"),
        "cat\nprintf changed > file\n",
    )
    .unwrap();
    git(
        root,
        &["config", "filter.mutate.clean", "sh .git/mutate-filter"],
    );
    let index = fs::read(root.join(".git/index")).unwrap();
    let rejected = bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "file"],
        None,
        false,
    );
    assert_eq!(rejected["error"], "mutation");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert!(!root.join(".git/index.lock").exists());
}

#[cfg(unix)]
#[test]
fn tracked_stage_preserves_post_index_change_hook() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("file"), "updated\n").unwrap();
    let hook = root.join(".git/hooks/post-index-change");
    fs::write(&hook, "#!/bin/sh\nprintf hook > .git/index-hook-result\n").unwrap();
    fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    bridge(
        root,
        "ru",
        &["scm-files", "stage", "--", "file"],
        None,
        true,
    );
    assert_eq!(
        fs::read(root.join(".git/index-hook-result")).unwrap(),
        b"hook"
    );
}

#[test]
fn new_stage_checks_ignored_leaves_before_mutating_the_batch() {
    for locale in ["ru", "en"] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init"]);
        fs::write(root.join(".gitignore"), "*.tmp\n!allowed.tmp\n").unwrap();
        fs::write(root.join("base"), "base\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        for path in ["blocked.tmp", "allowed.tmp", "local-ignored"] {
            fs::write(root.join(path), "new\n").unwrap();
        }
        fs::write(root.join(".git/info/exclude"), "local-ignored\n").unwrap();
        let index = fs::read(root.join(".git/index")).unwrap();
        for blocked in ["blocked.tmp", "local-ignored"] {
            let rejected = bridge(
                root,
                locale,
                &["scm-files", "stage", "--paths-stdin"],
                Some(json!(["allowed.tmp", blocked])),
                false,
            );
            assert_eq!(rejected["error"], "stale_status");
            assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        }
        bridge(
            root,
            locale,
            &["scm-files", "stage", "--", "allowed.tmp"],
            None,
            true,
        );
        let staged = bridge(
            root,
            locale,
            &["scm-blob", "--revision", "index", "--", "allowed.tmp"],
            None,
            true,
        );
        assert_eq!(staged["data"]["content"], "bmV3Cg==");
    }
}

#[test]
fn new_stage_merges_entries_and_rebuilds_index_accelerators() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    for directory in ["source/Alpha", "source/Middle", "source/Zulu"] {
        fs::create_dir_all(root.join(directory)).unwrap();
        fs::write(root.join(directory).join("file"), "base\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    git(root, &["config", "index.threads", "2"]);
    git(root, &["update-index", "--force-write-index"]);
    let baseline = fs::read(root.join(".git/index")).unwrap();
    let selected = [
        "A-new/file",
        "source/Middle/another",
        "source/Middle/zzz",
        "zz-new/file",
        "source/Alpha/file",
    ];
    for path in selected {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, "updated\n").unwrap();
    }
    git(root, &["add", "--all"]);
    let expected = Command::new("git")
        .current_dir(root)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(expected.status.success());
    fs::write(root.join(".git/index"), baseline).unwrap();
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--paths-stdin"],
        Some(json!(selected)),
        true,
    );
    let index = gix::open(root).unwrap().index().unwrap();
    index.verify_entries().unwrap();
    assert_eq!(index.entries().len(), 7);
    let tree = index.tree().unwrap();
    let source = tree
        .children
        .iter()
        .find(|tree| tree.name.as_slice() == b"source")
        .unwrap();
    assert_eq!(
        source
            .children
            .iter()
            .find(|tree| tree.name.as_slice() == b"Zulu")
            .unwrap()
            .num_entries,
        Some(1)
    );
    let actual = Command::new("git")
        .current_dir(root)
        .arg("write-tree")
        .output()
        .unwrap();
    assert!(actual.status.success());
    assert_eq!(actual.stdout, expected.stdout);
    // A real subsequent commit consumes the rewritten index and all new trees.
    git(root, &["commit", "-m", "new leaves"]);
    let committed = Command::new("git")
        .current_dir(root)
        .args(["show", "-s", "--format=%T", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(committed.stdout, expected.stdout);
}

#[test]
fn tracked_stage_preserves_configured_post_index_change_hook() {
    let supported = Command::new("git")
        .args(["help", "--config"])
        .output()
        .unwrap();
    if !supported
        .stdout
        .windows(b"hook.<friendly-name>.event".len())
        .any(|window| window == b"hook.<friendly-name>.event")
    {
        return;
    }
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("file"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("file"), "updated\n").unwrap();
    git(root, &["config", "hook.audit.event", "post-index-change"]);
    git(
        root,
        &[
            "config",
            "hook.audit.command",
            "printf configured > .git/configured-hook-result",
        ],
    );
    bridge(
        root,
        "en",
        &["scm-files", "stage", "--", "file"],
        None,
        true,
    );
    assert_eq!(
        fs::read(root.join(".git/configured-hook-result")).unwrap(),
        b"configured"
    );
}

#[test]
fn stage_keeps_exact_ancestors_when_lexical_neighbors_intervene() {
    for locale in ["ru", "en"] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init"]);
        for path in ["foo", "foo.bar", "unchanged", "sentinel"] {
            fs::write(root.join(path), "base\n").unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        fs::write(root.join("sentinel"), "keep staged\n").unwrap();
        git(root, &["add", "sentinel"]);
        let baseline = fs::read(root.join(".git/index")).unwrap();
        fs::remove_file(root.join("foo")).unwrap();
        fs::create_dir(root.join("foo")).unwrap();
        fs::write(root.join("foo/file"), "new leaf\n").unwrap();
        fs::write(root.join("foo.bar"), "neighbor\n").unwrap();
        let rejected = bridge(
            root,
            locale,
            &["scm-files", "stage", "--paths-stdin"],
            Some(json!(["foo.bar", "foo/file", "unchanged"])),
            false,
        );
        assert_eq!(rejected["error"], "stale_status");
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), baseline);
        git(root, &["add", "--all", "--", "foo.bar", "foo/file"]);
        let expected = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "--stage", "-z"])
            .output()
            .unwrap();
        assert!(expected.status.success());
        fs::write(root.join(".git/index"), baseline).unwrap();
        bridge(
            root,
            locale,
            &["scm-files", "stage", "--paths-stdin"],
            Some(json!(["foo.bar", "foo/file"])),
            true,
        );
        let actual = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "--stage", "-z"])
            .output()
            .unwrap();
        assert!(actual.status.success());
        assert_eq!(actual.stdout, expected.stdout);
        let index = gix::open(root).unwrap().index().unwrap();
        index.verify_entries().unwrap();
        assert!(index.entry_by_path(gix::bstr::BStr::new(b"foo")).is_none());
        assert!(
            index
                .entry_by_path(gix::bstr::BStr::new(b"foo/file"))
                .is_some()
        );
        let tree = Command::new("git")
            .current_dir(root)
            .arg("write-tree")
            .output()
            .unwrap();
        assert!(tree.status.success(), "{tree:?}");
    }
}

#[test]
fn large_status_checks_the_actual_index_and_preserves_nested_drafts() {
    use eska_vcs::vcs::{repository::Repository, status::Change};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    for n in 0..8192 {
        fs::write(nested.join(format!("row-{n:04}")), b"base").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let status = || Repository::discover(root).unwrap().status().unwrap();
    assert_eq!(status().entries.len(), 0);
    let repo = gix::open(root).unwrap();
    let mut index = repo.open_index().unwrap();
    let head = repo.head_tree_id().unwrap();
    assert_eq!(index.tree().unwrap().id, head.detach());
    index.entries_mut()[0].id = repo.write_blob(b"staged").unwrap().detach();
    let mut bytes = Vec::new();
    // Model a writer that kept the old TREE extension and updated the checksum.
    index
        .write_to(
            &mut bytes,
            gix::index::write::Options {
                extensions: gix::index::write::Extensions::AllUnconditionally,
                ..gix::index::write::Options::default()
            },
        )
        .unwrap();
    fs::write(repo.index_path(), &bytes).unwrap();
    fs::write(nested.join("row-0000"), b"unstaged working copy").unwrap();
    fs::write(nested.join("new"), b"untracked").unwrap();
    let result = status();
    assert_eq!(result.entries.len(), 2);
    assert_eq!(result.entries[0].path.as_slice(), b"nested/new");
    assert_eq!(result.entries[0].worktree, Some(Change::Untracked));
    assert_eq!(result.entries[1].path.as_slice(), b"nested/row-0000");
    assert_eq!(result.entries[1].index, Some(Change::Modified));
    assert_eq!(result.entries[1].worktree, Some(Change::Modified));
    assert_eq!(fs::read(repo.index_path()).unwrap(), bytes);
    assert_eq!(
        fs::read(nested.join("row-0000")).unwrap(),
        b"unstaged working copy"
    );
}

fn large_index_fixture() -> (support::TestDir, String) {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    // Populate a large index without creating thousands of files on disk.
    fs::write(root.join("seed"), b"seed").unwrap();
    fs::write(root.join(".gitignore"), b"ignored-dir/\n*.ignore\n").unwrap();
    git(root, &["add", "."]);
    let oid = Command::new("git")
        .args(["rev-parse", ":seed"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(oid.status.success());
    let oid = std::str::from_utf8(&oid.stdout).unwrap().trim();
    let mut command = Command::new("git")
        .args(["update-index", "--index-info"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut input = command.stdin.take().unwrap();
        for n in 0..8192 {
            writeln!(input, "100644 {oid}\tparts/row-{n:04}/file").unwrap();
        }
    }
    assert!(command.wait().unwrap().success());
    (fixture, oid.to_owned())
}

#[test]
fn large_worktree_walk_reports_untracked_across_index_boundaries() {
    use eska_vcs::vcs::{repository::Repository, status::Change};
    let (fixture, _) = large_index_fixture();
    let root = &fixture.0;
    for name in [
        "0/new",
        "parts/row-0001/extra",
        "parts/row-4096/new/nested",
        "parts.extra/file",
        "parts0/file",
        "zzz/file",
        "ignored-dir/nested",
        "parts/row-4000/x.ignore",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"local").unwrap();
    }
    #[cfg(unix)]
    rustix::fs::mkfifoat(rustix::fs::CWD, root.join("ipc"), rustix::fs::Mode::RUSR).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("zzz", root.join("link")).unwrap();
    let before = fs::read(root.join(".git/index")).unwrap();
    let status = Repository::discover(root).unwrap().status().unwrap();
    assert_eq!(
        status
            .entries
            .iter()
            .filter(|entry| entry.index == Some(Change::Added))
            .count(),
        8194
    );
    let mut expected = vec![
        "0/new",
        "parts.extra/file",
        "parts/row-0001/extra",
        "parts/row-4096/new/nested",
        "parts0/file",
        "zzz/file",
    ];
    if cfg!(unix) {
        expected.push("link");
    }
    expected.sort_unstable();
    let actual: Vec<_> = status
        .entries
        .iter()
        .filter(|e| e.worktree == Some(Change::Untracked))
        .map(|e| std::str::from_utf8(e.path.as_slice()).unwrap())
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        status
            .entries
            .iter()
            .filter(|e| e.worktree == Some(Change::Deleted))
            .count(),
        8192
    );
    assert_eq!(before, fs::read(root.join(".git/index")).unwrap());
}

#[test]
fn large_staged_tree_matches_git_without_writing_objects() {
    use eska_vcs::vcs::{repository::Repository, status::Change};
    let (fixture, oid) = large_index_fixture();
    let root = &fixture.0;
    git(root, &["commit", "-qm", "large index"]);
    // Both directions of file/directory replacement, a staged symlink and an
    // executable bit change must retain native staged classifications.
    git(
        root,
        &["rm", "--cached", "--", "seed", "parts/row-0000/file"],
    );
    for (mode, name) in [
        ("100644", "seed/child"),
        ("100644", "parts/row-0000"),
        ("120000", "parts/row-1000/file"),
        ("100755", "parts/row-5000/file"),
    ] {
        git(
            root,
            &["update-index", "--add", "--cacheinfo", mode, &oid, name],
        );
    }
    let read_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let native = read_git(&[
        "diff-index",
        "--cached",
        "--no-renames",
        "--name-status",
        "-z",
        "HEAD",
        "--",
    ]);
    let fields: Vec<_> = native
        .strip_suffix(&[0])
        .unwrap()
        .split(|&b| b == 0)
        .collect();
    let expected: Vec<_> = fields
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let change = match pair[0] {
                b"A" => Change::Added,
                b"D" => Change::Deleted,
                b"M" => Change::Modified,
                b"T" => Change::TypeChanged,
                other => panic!("unexpected Git status {other:?}"),
            };
            (pair[1], change)
        })
        .collect();
    assert_eq!(expected.len(), 6);
    let before = fs::read(root.join(".git/index")).unwrap();
    let objects = read_git(&["count-objects", "-v"]);
    let status = Repository::discover(root).unwrap().status().unwrap();
    let staged: Vec<_> = status
        .entries
        .iter()
        .filter_map(|e| e.index.map(|change| (e.path.as_slice(), change)))
        .collect();
    assert_eq!(staged, expected);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    assert_eq!(read_git(&["count-objects", "-v"]), objects);
}

#[test]
fn switch_preserves_untracked_drafts_when_git_display_hides_them() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "source"]);
    fs::write(root.join("seed"), b"tracked").unwrap();
    git(root, &["add", "seed"]);
    git(root, &["commit", "-qm", "source"]);
    git(root, &["branch", "target"]);
    git(root, &["config", "status.showUntrackedFiles", "no"]);
    fs::create_dir(root.join("nested")).unwrap();
    let draft = root.join("nested/draft");
    fs::write(&draft, b"draft bytes").unwrap();
    let switch = |target: &str, preview: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_eska-vcs"));
        cmd.arg("--project-dir")
            .arg(root)
            .args(["switch", "--format", "json"]);
        if preview {
            cmd.arg("--dry-run");
        }
        let out = cmd.args(["--", target]).current_dir(root).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let before = fs::read(root.join(".git/index")).unwrap();
    for preview in [true, false] {
        assert_eq!(switch("target", preview)["error"]["code"], "dirty");
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
        assert_eq!(fs::read(&draft).unwrap(), b"draft bytes");
        assert!(!root.join(".git/eska-shelves").exists());
    }
}

#[cfg(unix)]
#[test]
fn switch_rejects_incomplete_directory_scans_for_small_and_large_indexes() {
    use std::os::unix::fs::PermissionsExt;
    for size in [1, 4100] {
        let fixture = support::TestDir::new();
        let root = &fixture.0;
        git(root, &["init", "-b", "source"]);
        let tracked = root.join("tracked");
        fs::create_dir(&tracked).unwrap();
        for n in 0..size {
            fs::write(tracked.join(n.to_string()), b"base").unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "base"]);
        git(root, &["branch", "target"]);
        git(root, &["config", "status.showUntrackedFiles", "no"]);
        let index = fs::read(root.join(".git/index")).unwrap();
        for dir in [root.join("new"), tracked] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("draft"), b"keep").unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
            let readable = fs::read_dir(&dir).is_ok();
            let result = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
                .current_dir(root)
                .args(["switch", "--format", "json", "target"])
                .output()
                .unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            let error: Value = serde_json::from_slice(&result.stdout).unwrap();
            // A privileged runner can enumerate the directory and sees the actual draft.
            assert_eq!(
                error["error"]["code"],
                if readable { "dirty" } else { "repository" }
            );
            assert_eq!(
                fs::read(root.join(".git/HEAD")).unwrap(),
                b"ref: refs/heads/source\n"
            );
            assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
            assert_eq!(fs::read(dir.join("draft")).unwrap(), b"keep");
            fs::remove_file(dir.join("draft")).unwrap();
        }
    }
}

#[test]
fn switch_refuses_held_manual_session_without_touching_source_or_shelf() {
    use eska_vcs::vcs::{repository::Repository, shelves::Session};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "source"]);
    fs::write(root.join("file"), b"committed").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "source"]);
    git(root, &["branch", "target"]);
    fs::write(root.join("draft"), b"archived").unwrap();
    let repo = Repository::discover(root).unwrap();
    let session = Session::acquire(&repo).unwrap();
    let saved = session.capture().unwrap();
    let shelf_dir = root.join(".git/eska-shelves").join(&saved.id);
    let image = || {
        let files: std::collections::BTreeMap<_, _> = fs::read_dir(&shelf_dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect();
        (
            files,
            [
                ".git/HEAD",
                ".git/index",
                "file",
                &format!(".git/refs/eska/shelves/{}", saved.id),
            ]
            .map(|path| fs::read(root.join(path)).unwrap()),
        )
    };
    let before = image();
    assert_eq!(
        bridge(root, "en", &["scm-checkout", "--", "target"], None, false)["error"],
        "locked"
    );
    let result = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .current_dir(root)
        .args(["--lang", "en", "switch", "target", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["error"]["code"],
        "locked"
    );
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("Another operation")
    );
    assert_eq!(image(), before);
    assert!(!root.join("draft").exists());
    drop(session);
    bridge(root, "en", &["scm-checkout", "--", "target"], None, true);
    assert!(shelf_dir.join("ready").is_file());
}

#[cfg(unix)]
#[test]
fn failing_post_checkout_hook_keeps_destination_and_reports_git_error() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "source"]);
    fs::write(root.join("form"), b"A").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "source"]);
    git(root, &["switch", "-c", "target"]);
    fs::write(root.join("form"), b"B").unwrap();
    git(root, &["commit", "-am", "target"]);
    git(root, &["switch", "source"]);
    git(root, &["config", "core.hooksPath", ".git/hooks"]);
    let hooks = root.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(
        &hook,
        r#"#!/bin/sh
"$TRIAL_VCS" shelve --format json > .git/hook-lock.json
echo 'post-checkout fixture failed' >&2
exit 23
"#,
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .current_dir(root)
        .env("TRIAL_VCS", env!("CARGO_BIN_EXE_eska-vcs"))
        .args(["--lang", "en", "switch", "target", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["error"]["code"],
        "command-after-switch"
    );
    let diagnostic = String::from_utf8(result.stderr).unwrap();
    assert!(
        diagnostic.contains("target") && diagnostic.contains("post-checkout fixture failed"),
        "{diagnostic}"
    );
    let lock: Value =
        serde_json::from_slice(&fs::read(root.join(".git/hook-lock.json")).unwrap()).unwrap();
    assert_eq!(lock["error"]["code"], "locked");
    assert_eq!(
        fs::read(root.join(".git/HEAD")).unwrap(),
        b"ref: refs/heads/target\n"
    );
    assert_eq!(fs::read(root.join("form")).unwrap(), b"B");
    assert!(!root.join(".git/eska-shelves").exists());
}

// Place the writer exactly after ESKA's preflight, at entry to its Git child.
// Only the synthetic child's PATH is changed.
#[cfg(unix)]
#[test]
fn switch_reports_late_writes_without_rollback_or_shelf_mutation() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = support::TestDir::new();
    let root = fixture.0.join("repository");
    let bin = fixture.0.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    git(&root, &["init", "-b", "source"]);
    fs::write(root.join("affected"), b"old").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "source"]);
    git(&root, &["switch", "-c", "target"]);
    fs::write(root.join("affected"), b"new").unwrap();
    git(&root, &["commit", "-am", "target"]);
    git(&root, &["switch", "source"]);
    let driver = bin.join("git");
    fs::write(
        &driver,
        r#"#!/bin/sh
if [ "$1" = switch ]; then
    printf 'late' > "$TRIAL_PATH"
    if [ "$TRIAL_STAGE" = yes ]; then "$TRIAL_GIT" add -- "$TRIAL_PATH" || exit 1; fi
fi
exec "$TRIAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o700)).unwrap();
    let paths = std::env::var_os("PATH").unwrap();
    let git_bin = std::env::split_paths(&paths)
        .map(|p| p.join("git"))
        .find(|p| p.is_file())
        .unwrap();
    let path =
        std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&paths))).unwrap();
    for (file, stage, code, branch) in [
        ("affected", "no", "command", "source"),
        ("loose", "no", "switch-needs-review", "target"),
        ("loose", "yes", "switch-needs-review", "target"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
            .current_dir(&root)
            .env("PATH", &path)
            .env("TRIAL_GIT", &git_bin)
            .env("TRIAL_PATH", file)
            .env("TRIAL_STAGE", stage)
            .args(["switch", "--format", "json", "--", "target"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["error"]["code"], code, "{output:?}");
        assert_eq!(fs::read(root.join(file)).unwrap(), b"late");
        assert_eq!(
            fs::read_to_string(root.join(".git/HEAD")).unwrap().trim(),
            format!("ref: refs/heads/{branch}")
        );
        assert!(!root.join(".git/eska-shelves").exists());
        if stage == "yes" {
            assert_eq!(
                Command::new(&git_bin)
                    .current_dir(&root)
                    .args(["show", ":loose"])
                    .output()
                    .unwrap()
                    .stdout,
                b"late"
            );
            git(&root, &["restore", "--staged", "loose"]);
        }
        if file == "affected" {
            git(&root, &["restore", "affected"]);
        } else {
            fs::remove_file(root.join(file)).unwrap();
        }
        git(&root, &["switch", "source"]);
    }
}

fn stage_folded_file_and_neighbor(root: &Path) {
    git(root, &["init"]);
    git(root, &["config", "core.ignoreCase", "true"]);
    fs::write(root.join("file"), b"original\n").unwrap();
    git(root, &["add", "file"]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(root.join("file"), b"staged\n").unwrap();
    fs::write(root.join("neighbor"), b"keep\n").unwrap();
    git(root, &["add", "file", "neighbor"]);
}

fn guarded_unstage_reply(root: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_eska-vcs"))
        .args(["--project-dir"])
        .arg(root)
        .arg("__bridge")
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_SYSTEM")
        .output()
        .unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    serde_json::from_slice::<Value>(&output.stdout).unwrap()
}

#[test]
fn guarded_unstage_compares_the_clicked_blob_and_preserves_other_paths() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    stage_folded_file_and_neighbor(root);
    let snap = bridge(root, "en", &["scm-status"], None, true);
    let head = snap["data"]["repository"]["commit"].as_str().unwrap();
    let position = snap["data"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v["path"] == "file")
        .unwrap();
    let row = snap["data"]["index_entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["change_index"] == position)
        .unwrap();
    let id = row["id"].as_str().unwrap();
    let mode = row["mode"].to_string();
    let head_ref = snap["data"]["index_head_ref"].as_str().unwrap();
    let args = [
        "scm-unstage-modified",
        "--exact-path",
        "--head",
        head,
        "--head-ref",
        head_ref,
        "--blob",
        id,
        "--mode",
        &mode,
        "--",
        "file",
    ];
    let guarded = |success| guarded_unstage_reply(root, &args, success);
    fs::write(root.join("file"), b"working\n").unwrap();
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    git(root, &["branch", "same-object", head]);
    git(root, &["symbolic-ref", "HEAD", "refs/heads/same-object"]);
    assert_eq!(guarded(false)["error"], "stale_status");
    assert_eq!(fs::read(&index).unwrap(), before);
    git(root, &["update-ref", "--no-deref", "HEAD", head]);
    assert_eq!(guarded(false)["error"], "stale_status");
    assert_eq!(fs::read(&index).unwrap(), before);
    git(root, &["symbolic-ref", "HEAD", head_ref]);
    git(root, &["config", "core.sparseCheckout", "true"]);
    assert_eq!(guarded(true)["data"]["applied"], false);
    assert_eq!(fs::read(&index).unwrap(), before);
    git(root, &["config", "--unset", "core.sparseCheckout"]);
    git(
        root,
        &[
            "-c",
            "core.ignoreCase=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{id},FILE"),
        ],
    );
    let collision = fs::read(&index).unwrap();
    assert_eq!(guarded(true)["data"]["applied"], false);
    assert_eq!(fs::read(&index).unwrap(), collision);
    git(
        root,
        &[
            "-c",
            "core.ignoreCase=false",
            "update-index",
            "--force-remove",
            "--",
            "FILE",
        ],
    );
    let lock = root.join(".git/index.lock");
    fs::write(&lock, b"occupied").unwrap();
    assert_eq!(guarded(false)["error"], "index_locked");
    fs::remove_file(lock).unwrap();
    git(root, &["add", "file"]);
    let newer = fs::read(&index).unwrap();
    assert_eq!(guarded(false)["error"], "stale_status");
    assert_eq!(fs::read(&index).unwrap(), newer);
    fs::write(root.join("file"), b"staged\n").unwrap();
    git(root, &["add", "file"]);
    fs::write(root.join("file"), b"draft\n").unwrap();
    assert_eq!(guarded(true)["data"]["applied"], true);
    git(root, &["diff", "--cached", "--quiet", "HEAD", "--", "file"]);
    let neighbor = Command::new("git")
        .current_dir(root)
        .args(["show", ":neighbor"])
        .output()
        .unwrap();
    assert!(neighbor.status.success());
    assert_eq!(neighbor.stdout, b"keep\n");
    assert_eq!(fs::read(root.join("file")).unwrap(), b"draft\n");
}

#[test]
fn delayed_unstage_rejects_mode_path_and_new_commit_before_replacing_the_index() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init", "-b", "source"]);
    git(root, &["config", "core.ignoreCase", "false"]);
    let path = root.join("file");
    fs::write(&path, b"base").unwrap();
    git(root, &["add", "--", "file"]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(&path, b"stage").unwrap();
    git(root, &["add", "--", "file"]);
    fs::write(&path, b"draft").unwrap();
    let snap = bridge(root, "en", &["scm-status"], None, true);
    let data = &snap["data"];
    let row = &data["index_entries"][0];
    let mode = row["mode"].to_string();
    let args = [
        "scm-unstage-modified",
        "--head",
        data["repository"]["commit"].as_str().unwrap(),
        "--head-ref",
        data["index_head_ref"].as_str().unwrap(),
        "--blob",
        row["id"].as_str().unwrap(),
        "--mode",
        &mode,
        "--",
        "file",
    ];
    let reject = || {
        let index = root.join(".git/index");
        let before = fs::read(&index).unwrap();
        assert_eq!(
            bridge(root, "en", &args, None, false)["error"],
            "stale_status"
        );
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(&path).unwrap(), b"draft");
    };
    git(root, &["update-index", "--chmod=+x", "--", "file"]);
    reject();
    git(root, &["update-index", "--chmod=-x", "--", "file"]);
    git(root, &["mv", "--", "file", "moved"]);
    fs::write(&path, b"draft").unwrap();
    reject();
    fs::remove_file(&path).unwrap();
    git(root, &["mv", "--", "moved", "file"]);
    git(
        root,
        &["commit", "--allow-empty", "--only", "-qm", "new HEAD"],
    );
    reject();
}

#[test]
fn sparse_status_preserves_index_and_reports_visible_and_staged_changes() {
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    for dir in ["visible", "hidden/deep"] {
        fs::create_dir_all(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("a"), b"base").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    git(
        root,
        &["sparse-checkout", "init", "--cone", "--sparse-index"],
    );
    git(root, &["sparse-checkout", "set", "visible"]);
    let repo = gix::open(root).unwrap();
    assert!(repo.open_index().unwrap().is_sparse());
    let original = fs::read(repo.index_path()).unwrap();
    let snap = || bridge(root, "en", &["scm-status"], None, true)["data"]["changes"].clone();
    assert_eq!(snap(), json!([]));
    assert_eq!(fs::read(repo.index_path()).unwrap(), original);
    fs::write(root.join("visible/a"), b"staged").unwrap();
    git(root, &["add", "visible/a"]);
    fs::write(root.join("visible/a"), b"working").unwrap();
    fs::write(root.join("visible/new"), b"untracked").unwrap();
    let original = fs::read(repo.index_path()).unwrap();
    let entries = snap();
    let entries = entries.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (
            &entries[0]["path"],
            &entries[0]["index"],
            &entries[0]["worktree"]
        ),
        (&json!("visible/a"), &json!("modified"), &json!("modified"))
    );
    assert_eq!(entries[1]["path"], "visible/new");
    assert_eq!(entries[1]["worktree"], "untracked");
    assert_eq!(fs::read(repo.index_path()).unwrap(), original);
    assert!(!root.join("hidden").exists());
    fs::create_dir_all(root.join("hidden/deep")).unwrap();
    fs::write(root.join("hidden/deep/draft"), b"draft").unwrap();
    assert_eq!(snap()[0]["path"], "hidden/deep/draft");
    fs::write(root.join("hidden/deep/a"), b"materialized").unwrap();
    let live = snap();
    assert_eq!(live[0]["path"], "hidden/deep/a");
    assert_eq!(live[0]["worktree"], "modified");
    assert_eq!(fs::read(repo.index_path()).unwrap(), original);
}
#[test]
fn bulk_index_blobs_bind_version_mode_path_and_binary_content() {
    use sha2::{Digest, Sha256};
    let fixture = support::TestDir::new();
    let root = &fixture.0;
    git(root, &["init"]);
    fs::write(root.join("a"), b"base").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(root.join("a"), [0, 255]).unwrap();
    fs::write(root.join("big"), vec![7; 65537]).unwrap();
    git(root, &["add", "."]);
    let raw = fs::read(root.join(".git/index")).unwrap();
    let read = || {
        bridge(
            root,
            "en",
            &["scm-index-blobs"],
            Some(json!(["a", "big", "absent"])),
            true,
        )["data"]
            .clone()
    };
    let packet = read();
    assert_eq!(packet["handled"], true);
    let digest = Sha256::digest(&raw).to_vec();
    let signature = packet["version"].as_str().unwrap();
    let got = (0..signature.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&signature[n..n + 2], 16).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(got, digest);
    let row = &packet["rows"][0];
    assert_eq!(row["path"], "a");
    assert_eq!(row["mode"], 0o100_644);
    assert_eq!(row["content"], "AP8=");
    let oid = Command::new("git")
        .args(["rev-parse", ":a"])
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(row["oid"], std::str::from_utf8(&oid.stdout).unwrap().trim());
    assert!(packet["rows"][1].is_null() && packet["rows"][2].is_null());
    assert_eq!(raw, fs::read(root.join(".git/index")).unwrap());
    fs::write(root.join("a"), b"new").unwrap();
    git(root, &["add", "a"]);
    assert_ne!(read()["version"], packet["version"]);
    assert_eq!(
        bridge(
            root,
            "en",
            &["scm-index-blobs"],
            Some(json!(["../a"])),
            false
        )["error"],
        "path"
    );
}
