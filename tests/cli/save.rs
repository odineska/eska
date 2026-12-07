use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::support::TestDir;
use eska_vcs::vcs::git::native_path;

fn eska(current_dir: &Path, locale: &str, args: &[&str]) -> Output {
    Command::new(crate::vcs_cli())
        .current_dir(current_dir)
        .env_remove("ESKA_LANG")
        .args(["--lang", locale])
        .args(args)
        .output()
        .expect("run eska")
}

fn git(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
        .env("GIT_AUTHOR_NAME", "Eska Test")
        .env("GIT_AUTHOR_EMAIL", "eska@example.invalid")
        .env("GIT_COMMITTER_NAME", "Eska Test")
        .env("GIT_COMMITTER_EMAIL", "eska@example.invalid")
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("run Git fixture command")
}

fn git_ok(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = git(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn project() -> (TestDir, PathBuf) {
    let fixture = TestDir::new();
    let root = fixture.0.join("workspace/Billing");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype = 'configuration'\n",
    )
    .unwrap();
    fs::write(root.join("src/module.bsl"), "base\n").unwrap();
    fs::write(root.join("src/deleted.bsl"), "base\n").unwrap();
    fs::write(root.join(".gitignore"), "src/ignored.bsl\n").unwrap();
    fs::write(fixture.0.join("outside.txt"), "base\n").unwrap();
    git_ok(
        &fixture.0,
        &["init", "--initial-branch=main", "--template="],
    );
    git_ok(&fixture.0, &["config", "user.name", "Eska Test"]);
    git_ok(
        &fixture.0,
        &["config", "user.email", "eska@example.invalid"],
    );
    git_ok(&fixture.0, &["add", "."]);
    git_ok(&fixture.0, &["commit", "-m", "base"]);
    (fixture, root)
}

/// Preview reports exact staged and unstaged states without touching Git or running hooks.
#[cfg(unix)]
#[test]
fn dry_run_matches_the_subsequent_commit_and_is_byte_read_only() {
    for (locale, title, scope, included, deleted, modified, untracked, message_label) in [
        (
            "ru",
            "Предварительный просмотр save",
            "Область: проект",
            "Включено файлов: 3.",
            "- src/deleted.bsl — index: без изменений; рабочее дерево: удалён",
            "- src/module.bsl — index: изменён; рабочее дерево: изменён",
            "- src/new.bsl — index: без изменений; рабочее дерево: не отслеживается",
            "Сообщение commit:",
        ),
        (
            "en",
            "Save preview",
            "Scope: project",
            "Included files: 3.",
            "- src/deleted.bsl — index: unchanged; working tree: deleted",
            "- src/module.bsl — index: modified; working tree: modified",
            "- src/new.bsl — index: unchanged; working tree: untracked",
            "Commit message:",
        ),
    ] {
        let (fixture, root) = project();
        fs::write(fixture.0.join("outside.txt"), "staged outside\n").unwrap();
        git_ok(&fixture.0, &["add", "outside.txt"]);
        fs::write(root.join("src/module.bsl"), "staged project\n").unwrap();
        git_ok(&fixture.0, &["add", "workspace/Billing/src/module.bsl"]);
        fs::write(root.join("src/module.bsl"), "worktree project\n").unwrap();
        fs::remove_file(root.join("src/deleted.bsl")).unwrap();
        fs::write(root.join("src/new.bsl"), "new\n").unwrap();
        fs::write(root.join("src/ignored.bsl"), "ignored\n").unwrap();

        let marker = fixture.0.join("hook-called");
        let hook = fixture.0.join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(
            &hook,
            format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        let index = fixture.0.join(".git/index");
        let head = fixture.0.join(".git/HEAD");
        let branch = fixture.0.join(".git/refs/heads/main");
        let status_before = git_ok(&fixture.0, &["status", "--short"]);
        let index_before = fs::read(&index).unwrap();
        let head_before = fs::read(&head).unwrap();
        let branch_before = fs::read(&branch).unwrap();
        let worktree_before = fs::read(root.join("src/module.bsl")).unwrap();

        let output = eska(
            &root,
            locale,
            &["save", "--dry-run", "-m", "fix: preview scope"],
        );

        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(output.stderr, [] as [u8; 0]);
        let stdout = text(&output.stdout);
        for expected in [title, scope, included, deleted, modified, untracked] {
            assert!(
                stdout.contains(expected),
                "missing `{expected}` in:\n{stdout}"
            );
        }
        assert!(
            stdout.ends_with(&format!("{message_label}\nfix: preview scope\n")),
            "{stdout}"
        );
        assert!(!stdout.contains("outside.txt"), "{stdout}");
        assert!(!stdout.contains("ignored.bsl"), "{stdout}");
        assert!(!marker.exists());
        assert_eq!(fs::read(&index).unwrap(), index_before);
        assert_eq!(fs::read(&head).unwrap(), head_before);
        assert_eq!(fs::read(&branch).unwrap(), branch_before);
        assert_eq!(
            fs::read(root.join("src/module.bsl")).unwrap(),
            worktree_before
        );
        assert_eq!(git_ok(&fixture.0, &["status", "--short"]), status_before);

        fs::remove_file(&hook).unwrap();
        let saved = eska(&root, locale, &["save", "-m", "fix: preview scope"]);
        assert!(saved.status.success(), "{}", text(&saved.stderr));
        assert_eq!(
            git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
            concat!(
                "workspace/Billing/src/deleted.bsl\n",
                "workspace/Billing/src/module.bsl\n",
                "workspace/Billing/src/new.bsl\n"
            )
            .as_bytes()
        );
        assert_eq!(
            git_ok(&fixture.0, &["status", "--short"]),
            b"M  outside.txt\n"
        );
    }
}

/// A generated preview prints the draft and never opens the configured editor.
#[cfg(unix)]
#[test]
fn dry_run_generates_a_draft_without_opening_the_editor() {
    let (fixture, root) = project();
    fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
    let marker = fixture.0.join("editor-called");
    let editor = fixture.0.join("editor.sh");
    fs::write(
        &editor,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
    git_ok(
        &fixture.0,
        &["config", "core.editor", &format!("'{}'", editor.display())],
    );
    let head_before = git_ok(&fixture.0, &["rev-parse", "HEAD"]);

    let output = eska(&root, "en", &["save", "--dry-run"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains("chore: Changes to project files\n\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("- File changed: src/module.bsl."),
        "{stdout}"
    );
    assert!(!marker.exists());
    assert_eq!(git_ok(&fixture.0, &["rev-parse", "HEAD"]), head_before);
}

/// Dry-run keeps project selectors and full workspace scope distinct.
#[test]
fn dry_run_preserves_project_and_workspace_selection() {
    let (fixture, root, report, processing) = workspace();
    fs::write(report.join("Report.xml"), "changed\n").expect("report change");
    fs::write(processing.join("Processing.xml"), "changed\n").expect("processing change");
    fs::write(root.join("README.md"), "changed\n").expect("workspace change");

    let project_output = eska(
        &root,
        "en",
        &[
            "save",
            "--dry-run",
            "-p",
            "sales-report",
            "-m",
            "report only",
        ],
    );
    assert!(
        project_output.status.success(),
        "{}",
        text(&project_output.stderr)
    );
    let project_stdout = text(&project_output.stdout);
    assert!(project_stdout.contains("Scope: project sales-report"));
    assert!(project_stdout.contains("- Report.xml"));
    assert!(!project_stdout.contains("Processing.xml"));
    assert!(!project_stdout.contains("README.md"));

    let workspace_output = eska(
        &report,
        "en",
        &["save", "--dry-run", "--workspace", "-m", "all"],
    );
    assert!(
        workspace_output.status.success(),
        "{}",
        text(&workspace_output.stderr)
    );
    let workspace_stdout = text(&workspace_output.stdout);
    assert!(workspace_stdout.contains("Scope: workspace"));
    for path in [
        "README.md",
        "src/import-orders/Processing.xml",
        "src/sales-report/Report.xml",
    ] {
        assert!(workspace_stdout.contains(path), "{workspace_stdout}");
    }
    assert_eq!(git_ok(&fixture.0, &["log", "-1", "--format=%s"]), b"base\n");
}

/// Preview supports an unborn branch without creating an index or commit.
#[test]
fn dry_run_supports_an_unborn_head_in_both_locales() {
    for (locale, included) in [("ru", "Включено файлов: 2."), ("en", "Included files: 2.")]
    {
        let fixture = TestDir::new();
        fs::create_dir_all(fixture.0.join("src")).unwrap();
        fs::write(
            fixture.0.join("eska.toml"),
            "[project]\ntype = 'configuration'\n",
        )
        .unwrap();
        fs::write(fixture.0.join("src/module.bsl"), "initial\n").unwrap();
        git_ok(
            &fixture.0,
            &["init", "--initial-branch=main", "--template="],
        );
        let head_path = fixture.0.join(".git/HEAD");
        let head_before = fs::read(&head_path).unwrap();

        let output = eska(&fixture.0, locale, &["save", "--dry-run", "-m", "initial"]);

        assert!(output.status.success(), "{}", text(&output.stderr));
        let stdout = text(&output.stdout);
        assert!(stdout.contains(included), "{stdout}");
        assert!(stdout.contains("eska.toml"), "{stdout}");
        assert!(stdout.contains("src/module.bsl"), "{stdout}");
        assert_eq!(fs::read(&head_path).unwrap(), head_before);
        assert!(!fixture.0.join(".git/index").exists());
        assert!(!fixture.0.join(".git/refs/heads/main").exists());
    }
}

fn workspace() -> (TestDir, PathBuf, PathBuf, PathBuf) {
    let fixture = TestDir::new();
    let root = fixture.0.join("tools");
    let report = root.join("src/sales-report");
    let processing = root.join("src/import-orders");
    fs::create_dir_all(&report).expect("report member");
    fs::create_dir_all(&processing).expect("processing member");
    fs::write(
        root.join("eska.toml"),
        "[workspace]\n[workspace.members.app]\nexternal_objects=['src/sales-report', 'src/import-orders']\n",
    )
    .expect("workspace config");
    fs::write(
        report.join("eska.toml"),
        "[project]\nname = 'sales-report'\ntype = 'report'\nsource = '.'\n",
    )
    .expect("report config");
    fs::write(report.join("Report.xml"), "base\n").expect("report source");
    fs::write(
        processing.join("eska.toml"),
        "[project]\nname = 'import-orders'\ntype = 'processing'\nsource = '.'\n",
    )
    .expect("processing config");
    fs::write(processing.join("Processing.xml"), "base\n").expect("processing source");
    fs::write(root.join("README.md"), "base\n").expect("workspace file");
    fs::write(fixture.0.join("outside.txt"), "base\n").expect("repository sibling");
    git_ok(
        &fixture.0,
        &["init", "--initial-branch=main", "--template="],
    );
    git_ok(&fixture.0, &["config", "user.name", "Eska Test"]);
    git_ok(
        &fixture.0,
        &["config", "user.email", "eska@example.invalid"],
    );
    git_ok(&fixture.0, &["add", "."]);
    git_ok(&fixture.0, &["commit", "-m", "base"]);
    (fixture, root, report, processing)
}

#[test]
fn staged_project_and_workspace_save_preserve_the_other_index_entries_and_worktree() {
    for (locale, one, two) in [
        ("ru", "Включено файлов: 1.", "Включено файлов: 2."),
        ("en", "Included files: 1.", "Included files: 2."),
    ] {
        let (fixture, root, report, processing) = workspace();
        let repo = &fixture.0;
        let report_path = "tools/src/sales-report/Report.xml";
        let processing_path = "tools/src/import-orders/Processing.xml";
        let new_path = "tools/New [literal].bsl";
        fs::write(report.join("Report.xml"), "staged report\n").unwrap();
        fs::write(processing.join("Processing.xml"), "staged processing\n").unwrap();
        fs::write(root.join("New [literal].bsl"), "staged addition\n").unwrap();
        fs::write(repo.join("outside.txt"), "staged sibling\n").unwrap();
        git_ok(
            repo,
            &[
                "--literal-pathspecs",
                "add",
                "--",
                processing_path,
                report_path,
                new_path,
                "outside.txt",
            ],
        );
        fs::write(report.join("Report.xml"), "later report edit\n").unwrap();
        fs::remove_file(root.join("New [literal].bsl")).unwrap();
        fs::write(root.join("README.md"), "workspace worktree only\n").unwrap();
        let index = repo.join(".git/index");
        let original = fs::read(&index).unwrap();

        let project = ["--project", "sales-report"];
        let preview = staged_save(&root, locale, &project, true);
        assert!(preview.contains(one) && preview.contains("- Report.xml"));
        assert!(!preview.contains("Processing.xml") && !preview.contains("outside.txt"));
        assert!(!preview.contains("working tree") && !preview.contains("рабочее дерево"));
        assert_eq!(fs::read(&index).unwrap(), original);
        staged_save(&root, locale, &project, false);
        assert_eq!(fs::read(&index).unwrap(), original);
        assert_eq!(
            git_ok(repo, &["show", &format!("HEAD:{report_path}")]),
            b"staged report\n"
        );
        assert_eq!(
            fs::read(report.join("Report.xml")).unwrap(),
            b"later report edit\n"
        );
        assert_eq!(
            git_ok(repo, &["show", &format!("HEAD:{processing_path}")]),
            b"base\n"
        );

        let preview = staged_save(&report, locale, &["--workspace"], true);
        assert!(
            preview.contains(two)
                && preview.contains("New [literal].bsl")
                && preview.contains("Processing.xml")
        );
        assert!(
            !preview.contains("README.md")
                && !preview.contains("outside.txt")
                && !preview.contains("Report.xml")
        );
        staged_save(&report, locale, &["--workspace"], false);
        assert_eq!(fs::read(&index).unwrap(), original);
        assert_eq!(
            git_ok(repo, &["show", &format!("HEAD:{new_path}")]),
            b"staged addition\n"
        );
        assert_eq!(
            git_ok(repo, &["show", &format!("HEAD:{processing_path}")]),
            b"staged processing\n"
        );
        assert!(!root.join("New [literal].bsl").exists());
        assert_eq!(git_ok(repo, &["show", "HEAD:tools/README.md"]), b"base\n");
        assert_eq!(
            git_ok(repo, &["diff", "--cached", "--name-only"]),
            b"outside.txt\n"
        );
        assert_eq!(git_ok(repo, &["show", ":outside.txt"]), b"staged sibling\n");
    }
}

fn staged_save(root: &Path, locale: &str, scope: &[&str], dry_run: bool) -> String {
    let mut args = vec!["save", "--staged", "-m", "save prepared changes"];
    args.extend_from_slice(scope);
    if dry_run {
        args.push("--dry-run");
    }
    let output = eska(root, locale, &args);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(output.stderr, [] as [u8; 0]);
    text(&output.stdout)
}

#[test]
fn staged_save_with_an_empty_selection_refuses_to_stage_the_worktree() {
    for (locale, no_changes) in [
        ("ru", "В выбранной области нет индексированных изменений."),
        ("en", "No staged changes in the selected scope."),
    ] {
        let (fixture, root) = project();
        let repo = &fixture.0;
        fs::write(root.join("src/module.bsl"), "working only\n").unwrap();
        fs::write(repo.join("outside.txt"), "outside staged\n").unwrap();
        git_ok(repo, &["add", "--", "outside.txt"]);
        let head = git_ok(repo, &["rev-parse", "HEAD"]);
        let index = fs::read(repo.join(".git/index")).unwrap();
        for dry_run in [false, true] {
            let mut args = vec!["save", "--staged", "-m", "must not save"];
            if dry_run {
                args.push("--dry-run");
            }
            let output = eska(&root, locale, &args);
            assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
            assert_eq!(output.stdout, [] as [u8; 0]);
            assert!(text(&output.stderr).contains(no_changes));
            assert_eq!(git_ok(repo, &["rev-parse", "HEAD"]), head);
            assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
            assert!(!repo.join(".git/index.lock").exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn staged_save_honors_command_scoped_hooks_configuration() {
    for locale in ["ru", "en"] {
        let (fixture, root) = whole_project();
        let repo = &fixture.0;
        fs::write(root.join("src/module.bsl"), "selected\n").unwrap();
        git_ok(repo, &["add", "src/module.bsl"]);
        fs::write(root.join("src/module.bsl"), "unstaged\n").unwrap();
        let hooks = repo.join("external-hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        fs::write(&hook, "#!/bin/sh\ngit diff --quiet -- src/module.bsl\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        let head = git_ok(repo, &["rev-parse", "HEAD"]);
        let index = fs::read(repo.join(".git/index")).unwrap();
        let output = Command::new(crate::vcs_cli())
            .current_dir(&root)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.hooksPath")
            .env("GIT_CONFIG_VALUE_0", &hooks)
            .args(["--lang", locale, "save", "--staged", "-m", "selected"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
        assert_eq!(git_ok(repo, &["rev-parse", "HEAD"]), head);
        assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    }
}

fn whole_project() -> (TestDir, PathBuf) {
    let fixture = TestDir::new();
    let root = fixture.0.clone();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("eska.toml"),
        "[project]\ntype = 'configuration'\n",
    )
    .unwrap();
    fs::write(root.join("src/module.bsl"), "base\n").unwrap();
    git_ok(&root, &["init", "--initial-branch=main", "--template="]);
    git_ok(&root, &["config", "user.name", "Eska Test"]);
    git_ok(&root, &["config", "user.email", "eska@example.invalid"]);
    git_ok(&root, &["add", "."]);
    git_ok(&root, &["commit", "-m", "base"]);
    (fixture, root)
}

#[test]
fn staged_save_preserves_configured_git_hook_worktree_visibility() {
    for locale in ["ru", "en"] {
        let (_fixture, root) = whole_project();
        if !text(&git_ok(&root, &["help", "--config"])).contains("hook.<friendly-name>.command") {
            return;
        }
        fs::write(root.join("src/module.bsl"), "selected\n").unwrap();
        git_ok(&root, &["add", "src/module.bsl"]);
        fs::write(root.join("src/module.bsl"), "unstaged\n").unwrap();
        let head = git_ok(&root, &["rev-parse", "HEAD"]);
        let index = fs::read(root.join(".git/index")).unwrap();
        let output = Command::new(crate::vcs_cli())
            .current_dir(&root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "hook.reject.event")
            .env("GIT_CONFIG_VALUE_0", "pre-commit")
            .env("GIT_CONFIG_KEY_1", "hook.reject.command")
            .env("GIT_CONFIG_VALUE_1", "git diff --quiet -- src/module.bsl")
            .args(["--lang", locale, "save", "--staged", "-m", "selected"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
        assert_eq!(git_ok(&root, &["rev-parse", "HEAD"]), head);
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    }
}

#[test]
fn staged_tree_commit_matches_native_identity_message_and_reflogs() {
    for (locale, message) in ["ru", "en"].into_iter().flat_map(|locale| {
        [
            "Сохранение #1",
            "Сохранение #1\n\nПервый абзац тела.\nВторая строка абзаца.\n\nВторой абзац.\n# Это строка тела",
            "Сохранение #1\n\nПервый абзац тела.\n\nВторой абзац.\n",
        ].map(move |message| (locale, message))
    }) {
        let (_fixture, root) = whole_project();
        let native = TestDir::new();
        git_ok(
            &root,
            &["clone", "--local", ".", native_path(&native.0).to_str().unwrap()],
        );
        for path in [&root, &native.0] {
            fs::write(path.join("src/module.bsl"), "selected\n").unwrap();
            git_ok(path, &["add", "src/module.bsl"]);
            fs::write(path.join("src/module.bsl"), "unstaged\n").unwrap();
        }
        let identities = |command: &mut Command| {
            command
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
                .env("GIT_AUTHOR_NAME", "Автор User")
                .env("GIT_AUTHOR_EMAIL", "author@example.invalid")
                .env("GIT_COMMITTER_NAME", "Committer User")
                .env("GIT_COMMITTER_EMAIL", "committer@example.invalid")
                .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05-02:00")
                .env("GIT_COMMITTER_DATE", "2026-01-03T04:05:06+03:00");
        };
        let mut porcelain = Command::new("git");
        identities(&mut porcelain);
        let expected = porcelain
            .current_dir(&native.0)
            .args([
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                message,
            ])
            .output()
            .unwrap();
        assert!(expected.status.success(), "{}", text(&expected.stderr));
        let original_index = fs::read(root.join(".git/index")).unwrap();
        let trace = root.join(".git/commit-trace.json");
        let mut common = Command::new(crate::vcs_cli());
        identities(&mut common);
        let actual = common
            .current_dir(&root)
            .env("GIT_TRACE2_EVENT", native_path(&trace).as_os_str())
            .args(["--lang", locale, "save", "--staged", "-m", message])
            .output()
            .unwrap();
        assert!(actual.status.success(), "{}", text(&actual.stderr));
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), original_index);
        assert_eq!(
            git_ok(&root, &["cat-file", "commit", "HEAD"]),
            git_ok(&native.0, &["cat-file", "commit", "HEAD"])
        );
        assert_eq!(
            fs::read(root.join(".git/COMMIT_EDITMSG")).unwrap(),
            fs::read(native.0.join(".git/COMMIT_EDITMSG")).unwrap()
        );
        for log in ["HEAD", "refs/heads/main"] {
            let actual = fs::read(root.join(".git/logs").join(log)).unwrap();
            let expected = fs::read(native.0.join(".git/logs").join(log)).unwrap();
            assert_eq!(
                actual.trim_ascii().rsplit(|byte| *byte == b'\n').next(),
                expected.trim_ascii().rsplit(|byte| *byte == b'\n').next()
            );
        }
        let commands = fs::read_to_string(trace).unwrap();
        assert!(
            commands.lines().any(|line| {
                let event: serde_json::Value = serde_json::from_str(line).unwrap();
                event["event"] == "cmd_name" && event["name"] == "commit-tree"
            }),
            "did not use the prepared-tree path: {commands}"
        );
    }
}

#[cfg(unix)]
#[test]
fn staged_tree_commit_rejects_same_oid_head_switch_without_retrying() {
    let (_fixture, root) = whole_project();
    fs::write(root.join("src/module.bsl"), "selected\n").unwrap();
    git_ok(&root, &["add", "src/module.bsl"]);
    let head = git_ok(&root, &["rev-parse", "HEAD"]);
    let index = fs::read(root.join(".git/index")).unwrap();
    let tools = root.join("test-tools");
    fs::create_dir(&tools).unwrap();
    let real_git = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    assert!(real_git.status.success());
    let wrapper = tools.join("git");
    fs::write(
        &wrapper,
        "#!/bin/sh\nif [ \"$1\" = commit-tree ]; then\n  \"$ESKA_TEST_REAL_GIT\" \"$@\"\n  result=$?\n  if [ \"$result\" = 0 ]; then\n    \"$ESKA_TEST_REAL_GIT\" branch other HEAD\n    \"$ESKA_TEST_REAL_GIT\" symbolic-ref HEAD refs/heads/other\n  fi\n  exit \"$result\"\nfi\nexec \"$ESKA_TEST_REAL_GIT\" \"$@\"\n",
    ).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let mut paths = vec![tools];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let trace = root.join(".git/commit-race.json");
    let output = Command::new(crate::vcs_cli())
        .current_dir(&root)
        .env("PATH", std::env::join_paths(paths).unwrap())
        .env("ESKA_TEST_REAL_GIT", text(&real_git.stdout).trim())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
        .env("GIT_TRACE2_EVENT", native_path(&trace).as_os_str())
        .args(["--lang", "en", "save", "--staged", "-m", "selected"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(git_ok(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_ok(&root, &["rev-parse", "refs/heads/main"]), head);
    assert_eq!(
        git_ok(&root, &["symbolic-ref", "HEAD"]),
        b"refs/heads/other\n"
    );
    assert_eq!(git_ok(&root, &["rev-list", "--all", "--count"]), b"1\n");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    let commands: Vec<serde_json::Value> = fs::read_to_string(trace)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        commands
            .iter()
            .filter(|event| event["event"] == "cmd_name" && event["name"] == "commit-tree")
            .count(),
        1
    );
    assert!(
        !commands
            .iter()
            .any(|event| event["event"] == "cmd_name" && event["name"] == "commit")
    );
}

#[test]
fn staged_tree_commit_falls_back_for_cleanup_and_encoding_configuration() {
    for locale in ["ru", "en"] {
        for (key, value, message, succeeds) in [
            ("commit.cleanup", "strip", "# comment", false),
            ("commit.cleanup", "verbatim", "canonical", true),
            ("i18n.commitEncoding", "ISO-8859-1", "canonical", true),
        ] {
            let (_fixture, root) = whole_project();
            fs::write(root.join("src/module.bsl"), "selected\n").unwrap();
            git_ok(&root, &["add", "src/module.bsl"]);
            git_ok(&root, &["config", key, value]);
            let head = git_ok(&root, &["rev-parse", "HEAD"]);
            let index = fs::read(root.join(".git/index")).unwrap();
            let trace = root.join(".git/fallback-trace.json");
            let output = Command::new(crate::vcs_cli())
                .current_dir(&root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("absent-global-config"))
                .env("GIT_TRACE2_EVENT", native_path(&trace).as_os_str())
                .args(["--lang", locale, "save", "--staged", "-m", message])
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                succeeds,
                "{}",
                text(&output.stderr)
            );
            assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
            if !succeeds {
                assert_eq!(git_ok(&root, &["rev-parse", "HEAD"]), head);
            } else if key == "i18n.commitEncoding" {
                assert!(
                    text(&git_ok(&root, &["cat-file", "commit", "HEAD"]))
                        .contains("encoding ISO-8859-1\n")
                );
            }
            let commands: Vec<serde_json::Value> = fs::read_to_string(trace)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert!(
                commands
                    .iter()
                    .any(|event| event["event"] == "cmd_name" && event["name"] == "commit")
            );
            assert!(
                !commands
                    .iter()
                    .any(|event| event["event"] == "cmd_name" && event["name"] == "commit-tree")
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn rejected_staged_save_exposes_only_the_selected_index_to_hooks() {
    let (fixture, root) = project();
    let repo = &fixture.0;
    let path = "workspace/Billing/src/module.bsl";
    fs::write(root.join("src/module.bsl"), "prepared module\n").unwrap();
    fs::write(repo.join("outside.txt"), "prepared sibling\n").unwrap();
    git_ok(repo, &["add", "--", path, "outside.txt"]);
    fs::write(root.join("src/module.bsl"), "unprepared module\n").unwrap();
    let head = git_ok(repo, &["rev-parse", "HEAD"]);
    let index = fs::read(repo.join(".git/index")).unwrap();
    let hook = repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(
        &hook,
        "#!/bin/sh\ngit diff --cached --name-only > \"$(git rev-parse --git-path selected-paths)\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    let output = eska(&root, "en", &["save", "--staged", "-m", "rejected"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(
        fs::read(repo.join(".git/selected-paths")).unwrap(),
        format!("{path}\n").as_bytes()
    );
    assert_eq!(git_ok(repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read(root.join("src/module.bsl")).unwrap(),
        b"unprepared module\n"
    );
    assert!(!repo.join(".git/index.lock").exists());
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace(['\u{2068}', '\u{2069}'], "")
}

/// `-m` saves all project changes while keeping sibling changes outside the commit.
#[test]
fn saves_project_changes_with_an_explicit_message_in_both_locales() {
    for (locale, expected) in [("ru", "Сохранено файлов"), ("en", "Saved files")] {
        let (fixture, root) = project();
        fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
        fs::write(root.join("src/new.bsl"), "new\n").unwrap();
        fs::create_dir_all(root.join("src/Catalogs")).unwrap();
        fs::write(root.join("src/Catalogs/Broken.xml"), "not xml\n").unwrap();
        fs::write(fixture.0.join("outside.txt"), "outside\n").unwrap();

        let output = eska(&root, locale, &["save", "-m", "project changes"]);

        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(output.stderr, [] as [u8; 0]);
        assert!(text(&output.stdout).contains(expected));
        assert_eq!(
            git_ok(&fixture.0, &["log", "-1", "--format=%s"]),
            b"project changes\n"
        );
        assert_eq!(
            git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
            concat!(
                "workspace/Billing/src/Catalogs/Broken.xml\n",
                "workspace/Billing/src/module.bsl\n",
                "workspace/Billing/src/new.bsl\n"
            )
            .as_bytes()
        );
        assert_eq!(
            git_ok(&fixture.0, &["status", "--short"]),
            b" M outside.txt\n"
        );
    }
}

#[test]
fn save_from_workspace_root_commits_its_full_scope_and_preserves_repository_siblings() {
    for locale in ["ru", "en"] {
        let (fixture, root, report, processing) = workspace();
        fs::write(report.join("Report.xml"), "changed\n").expect("report change");
        fs::write(processing.join("new.bsl"), "new\n").expect("processing change");
        fs::write(root.join("README.md"), "changed\n").expect("workspace change");
        fs::write(fixture.0.join("outside.txt"), "staged outside\n").expect("outside change");
        git_ok(&fixture.0, &["add", "outside.txt"]);

        let output = eska(&root, locale, &["save", "-m", "workspace changes"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(
            git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
            concat!(
                "tools/README.md\n",
                "tools/src/import-orders/new.bsl\n",
                "tools/src/sales-report/Report.xml\n"
            )
            .as_bytes()
        );
        assert_eq!(
            git_ok(&fixture.0, &["status", "--short"]),
            b"M  outside.txt\n"
        );
    }
}

#[test]
fn save_project_selector_commits_only_one_workspace_member() {
    let (fixture, root, report, processing) = workspace();
    fs::write(report.join("Report.xml"), "changed\n").expect("report change");
    fs::write(processing.join("Processing.xml"), "changed\n").expect("processing change");
    fs::write(root.join("README.md"), "changed\n").expect("workspace change");

    let output = eska(
        &root,
        "en",
        &["save", "-p", "sales-report", "-m", "report only"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
        b"tools/src/sales-report/Report.xml\n"
    );
    assert_eq!(
        git_ok(&fixture.0, &["status", "--short"]),
        concat!(
            " M tools/README.md\n",
            " M tools/src/import-orders/Processing.xml\n"
        )
        .as_bytes()
    );
}

#[test]
fn save_from_member_without_selector_remains_project_scoped() {
    let (fixture, root, report, processing) = workspace();
    fs::write(report.join("Report.xml"), "changed\n").expect("report change");
    fs::write(processing.join("Processing.xml"), "changed\n").expect("processing change");
    fs::write(root.join("README.md"), "changed\n").expect("workspace change");

    let output = eska(&report, "en", &["save", "-m", "current member"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
        b"tools/src/sales-report/Report.xml\n"
    );
}

#[test]
fn save_workspace_selector_from_member_and_multiple_project_rejection_are_safe() {
    let (fixture, root, report, processing) = workspace();
    fs::write(report.join("Report.xml"), "changed\n").expect("report change");
    fs::write(processing.join("Processing.xml"), "changed\n").expect("processing change");

    let rejected = eska(
        &root,
        "en",
        &[
            "save",
            "-p",
            "sales-report",
            "-p",
            "import-orders",
            "-m",
            "invalid",
        ],
    );
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(text(&rejected.stderr).contains("Select one project"));
    assert_eq!(git_ok(&fixture.0, &["log", "-1", "--format=%s"]), b"base\n");

    let output = eska(
        &report,
        "en",
        &["save", "--workspace", "-m", "all workspace"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        git_ok(&fixture.0, &["show", "--format=", "--name-only", "HEAD"]),
        concat!(
            "tools/src/import-orders/Processing.xml\n",
            "tools/src/sales-report/Report.xml\n"
        )
        .as_bytes()
    );
}

#[cfg(unix)]
#[test]
fn workspace_generated_draft_names_member_and_workspace_paths() {
    let (fixture, root, report, _processing) = workspace();
    fs::write(report.join("new.bsl"), "new\n").expect("member change");
    fs::write(root.join("README.md"), "changed\n").expect("workspace change");
    let editor = fixture.0.join("editor.sh");
    let captured = fixture.0.join("workspace-draft.txt");
    fs::write(
        &editor,
        format!(
            "#!/bin/sh\ncp \"$1\" '{}'\nprintf 'workspace draft\n' > \"$1\"\n",
            captured.display()
        ),
    )
    .expect("editor");
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).expect("editor permissions");
    git_ok(
        &fixture.0,
        &["config", "core.editor", &format!("'{}'", editor.display())],
    );

    let output = eska(&root, "en", &["save"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let draft = fs::read_to_string(captured).expect("captured draft");
    assert!(
        draft.starts_with("chore: Changes to workspace files\n\n"),
        "{draft}"
    );
    assert!(draft.contains("sales-report/new.bsl"), "{draft}");
    assert!(draft.contains("README.md"), "{draft}");
}

/// Empty and detached states fail with localized diagnostics and no new commit.
#[test]
fn preflight_errors_are_localized() {
    for (locale, no_changes, detached) in [
        (
            "ru",
            "В проекте нет изменений",
            "Нельзя сохранить изменения при detached HEAD",
        ),
        (
            "en",
            "The project has no changes",
            "Changes cannot be saved with a detached HEAD",
        ),
    ] {
        let (fixture, root) = project();
        let initial_head = git_ok(&fixture.0, &["rev-parse", "HEAD"]);
        let clean = eska(&root, locale, &["save", "-m", "unused"]);
        assert_eq!(clean.status.code(), Some(1));
        assert!(text(&clean.stderr).contains(no_changes));
        let clean_preview = eska(&root, locale, &["save", "--dry-run", "-m", "unused"]);
        assert_eq!(clean_preview.status.code(), Some(1));
        assert!(text(&clean_preview.stderr).contains(no_changes));

        git_ok(&fixture.0, &["checkout", "--detach"]);
        fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
        let output = eska(&root, locale, &["save", "-m", "detached"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains(detached));
        let preview = eska(&root, locale, &["save", "--dry-run", "-m", "detached"]);
        assert_eq!(preview.status.code(), Some(1));
        assert!(text(&preview.stderr).contains(detached));
        assert_eq!(git_ok(&fixture.0, &["rev-parse", "HEAD"]), initial_head);
    }
}

/// Unmerged project files are rejected without resolving or staging the conflict.
#[test]
fn conflicts_are_rejected_in_both_locales() {
    for (locale, expected) in [
        ("ru", "конфликтов в файлах проекта"),
        ("en", "project files have conflicts"),
    ] {
        let (fixture, root) = project();
        git_ok(&fixture.0, &["checkout", "-b", "other"]);
        fs::write(root.join("src/module.bsl"), "other\n").unwrap();
        git_ok(&fixture.0, &["add", "."]);
        git_ok(&fixture.0, &["commit", "-m", "other"]);
        git_ok(&fixture.0, &["checkout", "main"]);
        fs::write(root.join("src/module.bsl"), "main\n").unwrap();
        git_ok(&fixture.0, &["add", "."]);
        git_ok(&fixture.0, &["commit", "-m", "main"]);
        let head = git_ok(&fixture.0, &["rev-parse", "HEAD"]);
        let merge = git(&fixture.0, &["merge", "other"]);
        assert!(!merge.status.success());
        let before = git_ok(&fixture.0, &["status", "--short"]);

        let output = eska(&root, locale, &["save", "-m", "conflict"]);

        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains(expected));
        let preview = eska(&root, locale, &["save", "--dry-run", "-m", "conflict"]);
        assert_eq!(preview.status.code(), Some(1));
        assert!(text(&preview.stderr).contains(expected));
        assert_eq!(git_ok(&fixture.0, &["rev-parse", "HEAD"]), head);
        assert_eq!(git_ok(&fixture.0, &["status", "--short"]), before);
    }
}

/// A failed commit restores the exact index that existed before project staging.
#[cfg(unix)]
#[test]
fn failed_commit_restores_existing_staging() {
    let (fixture, root) = project();
    fs::write(fixture.0.join("outside.txt"), "staged outside\n").unwrap();
    git_ok(&fixture.0, &["add", "outside.txt"]);
    fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
    let index = fixture.0.join(".git/index");
    let original_index = fs::read(&index).unwrap();
    let hook = fixture.0.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let original_head = git_ok(&fixture.0, &["rev-parse", "HEAD"]);

    let output = eska(&root, "en", &["save", "-m", "blocked"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("Could not create a commit"));
    assert_eq!(fs::read(index).unwrap(), original_index);
    assert_eq!(git_ok(&fixture.0, &["rev-parse", "HEAD"]), original_head);
    assert_eq!(
        git_ok(&fixture.0, &["status", "--short"]),
        b"M  outside.txt\n M workspace/Billing/src/module.bsl\n"
    );
}

/// Without `-m`, Git's configured editor supplies the commit message.
#[cfg(unix)]
#[test]
fn uses_the_configured_editor_when_message_is_omitted() {
    let (fixture, root) = project();
    fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
    let editor = fixture.0.join("editor.sh");
    let captured = fixture.0.join("generated-message.txt");
    fs::write(
        &editor,
        format!(
            "#!/bin/sh\ncp \"$1\" '{}'\nprintf 'editor message\\n' > \"$1\"\n",
            captured.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
    let editor_command = format!("'{}'", editor.display());
    git_ok(&fixture.0, &["config", "core.editor", &editor_command]);

    let output = eska(&root, "en", &["save"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        git_ok(&fixture.0, &["log", "-1", "--format=%s"]),
        b"editor message\n"
    );
    let draft = fs::read_to_string(captured).expect("captured generated draft");
    assert!(
        draft.starts_with("chore: Changes to project files\n\n"),
        "{draft}"
    );
    assert!(draft.contains("- File changed: src/module.bsl."), "{draft}");
}

/// The editor inherits the caller locale so it can render a UTF-8 generated draft.
#[cfg(unix)]
#[test]
fn generated_draft_editor_inherits_the_caller_locale() {
    let (fixture, root) = project();
    fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
    let editor = fixture.0.join("editor.sh");
    fs::write(
        &editor,
        "#!/bin/sh\n[ \"$LC_ALL\" = \"C.UTF-8\" ] || exit 77\nprintf 'message\n' > \"$1\"\n",
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
    let editor_command = format!("'{}'", editor.display());
    git_ok(&fixture.0, &["config", "core.editor", &editor_command]);

    let output = Command::new(crate::vcs_cli())
        .current_dir(&root)
        .env_remove("ESKA_LANG")
        .env("LC_ALL", "C.UTF-8")
        .args(["--lang", "ru", "save"])
        .output()
        .expect("run eska");

    assert!(output.status.success(), "{}", text(&output.stderr));
}

/// Semantic changes produce a localized Conventional Commit draft before the editor opens.
#[cfg(unix)]
#[test]
fn generated_draft_summarizes_semantic_changes_in_both_locales() {
    for (locale, subject, module, method) in [
        (
            "ru",
            "feat(common-module): Изменения ОбщийМодуль.Обмен",
            "- Изменён модуль: ОбщийМодуль.Обмен.",
            "- Изменена процедура: ОбщийМодуль.Обмен — Выполнить.",
        ),
        (
            "en",
            "feat(common-module): Changes to CommonModule.Обмен",
            "- Module changed: CommonModule.Обмен.",
            "- Procedure changed: CommonModule.Обмен — Выполнить.",
        ),
    ] {
        let (fixture, root) = project();
        let module_path = root.join("src/CommonModules/Обмен/Ext/Module.bsl");
        fs::create_dir_all(module_path.parent().unwrap()).unwrap();
        fs::write(
            root.join("src/CommonModules/Обмен.xml"),
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="11111111-1111-1111-1111-111111111111"><Properties><Name>Обмен</Name></Properties></CommonModule></MetaDataObject>"#,
        )
        .unwrap();
        fs::write(
            &module_path,
            "Процедура Выполнить()\n    Возврат;\nКонецПроцедуры\n",
        )
        .unwrap();
        git_ok(&fixture.0, &["add", "."]);
        git_ok(&fixture.0, &["commit", "-m", "semantic base"]);
        fs::write(
            &module_path,
            "Процедура Выполнить()\n    Сообщить(\"Готово\");\nКонецПроцедуры\n",
        )
        .unwrap();
        let editor = fixture.0.join("editor.sh");
        fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        let editor_command = format!("'{}'", editor.display());
        git_ok(&fixture.0, &["config", "core.editor", &editor_command]);

        let output = eska(&root, locale, &["save"]);

        assert!(output.status.success(), "{}", text(&output.stderr));
        let message = String::from_utf8(git_ok(&fixture.0, &["log", "-1", "--format=%B"])).unwrap();
        for expected in [subject, module, method] {
            assert!(
                message.contains(expected),
                "missing `{expected}` in:\n{message}"
            );
        }
    }
}

/// A reduced semantic draft warns on stderr and keeps diagnostics out of the commit message.
#[cfg(unix)]
#[test]
fn generated_draft_keeps_file_fallback_and_excludes_warning_from_commit() {
    for (locale, warning) in [
        ("ru", "BSL-модуль не удалось надёжно разобрать"),
        ("en", "the BSL module could not be parsed reliably"),
    ] {
        let (fixture, root) = project();
        let module_path = root.join("src/CommonModules/Обмен/Ext/Module.bsl");
        fs::create_dir_all(module_path.parent().expect("module parent")).unwrap();
        fs::write(
            root.join("src/CommonModules/Обмен.xml"),
            r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="11111111-1111-1111-1111-111111111111"><Properties><Name>Обмен</Name></Properties></CommonModule></MetaDataObject>"#,
        )
        .unwrap();
        fs::write(&module_path, "Процедура Выполнить()\nКонецПроцедуры\n").unwrap();
        git_ok(&fixture.0, &["add", "."]);
        git_ok(&fixture.0, &["commit", "-m", "semantic base"]);
        fs::write(&module_path, "Процедура Выполнить()\n").unwrap();

        let captured = fixture.0.join(format!("draft-{locale}.txt"));
        let editor = fixture.0.join(format!("editor-{locale}.sh"));
        fs::write(
            &editor,
            format!(
                "#!/bin/sh\ncp \"$1\" '{}'\nprintf 'fallback commit\\n' > \"$1\"\n",
                captured.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        git_ok(
            &fixture.0,
            &["config", "core.editor", &format!("'{}'", editor.display())],
        );

        let output = eska(&root, locale, &["save"]);

        assert!(output.status.success(), "{}", text(&output.stderr));
        let stderr = text(&output.stderr);
        assert!(stderr.contains(warning), "{stderr}");
        assert!(
            stderr.contains("src/CommonModules/Обмен/Ext/Module.bsl"),
            "{stderr}"
        );
        let draft = fs::read_to_string(captured).expect("captured fallback draft");
        assert!(
            draft.contains("src/CommonModules/Обмен/Ext/Module.bsl"),
            "{draft}"
        );
        assert!(!draft.contains(warning), "{draft}");
        let message = String::from_utf8(git_ok(&fixture.0, &["log", "-1", "--format=%B"]))
            .expect("commit message");
        assert_eq!(message, "fallback commit\n\n");
    }
}

/// A failed generated-draft editor restores staging exactly like an explicit-message failure.
#[cfg(unix)]
#[test]
fn generated_editor_failure_restores_existing_staging() {
    let (fixture, root) = project();
    fs::write(fixture.0.join("outside.txt"), "staged outside\n").unwrap();
    git_ok(&fixture.0, &["add", "outside.txt"]);
    fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
    let index = fixture.0.join(".git/index");
    let original_index = fs::read(&index).unwrap();
    let original_head = git_ok(&fixture.0, &["rev-parse", "HEAD"]);
    let editor = fixture.0.join("editor.sh");
    fs::write(&editor, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
    let editor_command = format!("'{}'", editor.display());
    git_ok(&fixture.0, &["config", "core.editor", &editor_command]);

    let output = eska(&root, "en", &["save"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(text(&output.stderr).contains("Could not create a commit"));
    assert_eq!(fs::read(index).unwrap(), original_index);
    assert_eq!(git_ok(&fixture.0, &["rev-parse", "HEAD"]), original_head);
}

/// Help and empty-message validation are localized CLI behavior.
#[test]
fn help_and_empty_message_are_localized() {
    for (locale, help, dry_run, empty) in [
        (
            "ru",
            "Сохранить текущие изменения проекта",
            "Показать точный план сохранения",
            "Сообщение commit не может быть пустым",
        ),
        (
            "en",
            "Save current project changes",
            "Show the exact save plan",
            "The commit message cannot be empty",
        ),
    ] {
        let help_output = eska(Path::new("."), locale, &["save", "--help"]);
        assert!(help_output.status.success());
        assert!(text(&help_output.stdout).contains(help));
        assert!(text(&help_output.stdout).contains(dry_run));

        let (_fixture, root) = project();
        fs::write(root.join("src/module.bsl"), "changed\n").unwrap();
        let output = eska(&root, locale, &["save", "-m", "   "]);
        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains(empty));
        let preview = eska(&root, locale, &["save", "--dry-run", "-m", "   "]);
        assert_eq!(preview.status.code(), Some(1));
        assert!(text(&preview.stderr).contains(empty));
    }
}
