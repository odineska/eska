//! Exercise the real Tools adapter and project writer on isolated synthetic trees.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use eska_project_core::project::metadata_edit::snapshot_bytes;
use serde_json::{Value, json};

use super::{call, invoke_bytes, support::TestDir};

#[derive(Debug, Eq, PartialEq)]
enum Entry {
    Directory,
    File { bytes: Vec<u8>, sha256: String },
    Link(PathBuf),
}

/// Include empty directories and hidden files. Never traverse a link into another tree.
fn tree(root: &Path) -> BTreeMap<PathBuf, Entry> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(directory).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            let kind = item.file_type().unwrap();
            let entry = if kind.is_symlink() {
                Entry::Link(fs::read_link(&path).unwrap())
            } else if kind.is_dir() {
                pending.push(path.clone());
                Entry::Directory
            } else {
                assert!(kind.is_file());
                let bytes = fs::read(&path).unwrap();
                Entry::File {
                    sha256: snapshot_bytes(&bytes),
                    bytes,
                }
            };
            entries.insert(path, entry);
        }
    }
    entries
}

fn encoded(path: &Path) -> Value {
    let (value, encoding) = eska_presentation::encoding::json_path(path.as_os_str());
    json!({"encoding":encoding,"value":value})
}

fn new(parent: &Path, lang: &str, input: &Value, success: bool) -> Value {
    call(
        parent,
        &["call", "project.new", "--allow-write", "--lang", lang],
        Some(input),
        success,
    )
}

fn refused(root: &Path, parent: &Path, input: &Value, kind: &str) -> Value {
    let before = tree(root);
    let en = new(parent, "en-US", input, false);
    assert_eq!(tree(root), before);
    assert_eq!(en["error"]["kind"], kind);
    assert!(en.get("result").is_none());
    assert_eq!(new(parent, "ru-RU", input, false), en);
    assert_eq!(tree(root), before);
    en
}

fn enrollment(root: &Path, parent: &Path, workspace: &Path, member: &Path) {
    let reply = refused(
        root,
        parent,
        &json!({"name":"demo"}),
        "workspace_enrollment_required",
    );
    assert_eq!(
        reply,
        json!({
            "schema_version":1,"error":{"kind":"workspace_enrollment_required","details":{
                "workspaceRoot":encoded(workspace),
                "requestedDestination":encoded(&parent.join("demo")),
                "memberDestination":encoded(member)
            }}
        })
    );
}

#[test]
fn standalone_only_writes_the_named_child_and_respects_git_boundaries() {
    let dir = TestDir::new();
    for lang in ["en-US", "ru-RU"] {
        let parent = dir.0.join(lang);
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join(".gitignore"), "# private\n").unwrap();
        if lang == "ru-RU" {
            fs::write(dir.0.join("eska.toml"), "[workspace]\nmembers={}\n").unwrap();
            fs::write(parent.join(".git"), "gitdir: separate\n").unwrap();
        }
        let before = tree(&dir.0);
        let child = parent.join("Демо-1");
        let input = json!({"name":"Демо-1","platformVersion":"8.3.27"});
        assert_eq!(
            new(&parent, lang, &input, true),
            json!({
                "schema_version":1,"result":{"project_type":"configuration",
                    "root":encoded(&child),"source":encoded(&child.join("src"))}
            })
        );
        let manifest = fs::read_to_string(child.join("eska.toml")).unwrap();
        assert!(manifest.contains("8.3.27"));
        assert!(child.join("src/.gitkeep").is_file());
        assert!(child.join(".gitignore").is_file());
        assert!(!child.join(".git").exists());
        let mut after = tree(&dir.0);
        after.retain(|path, _| !path.starts_with(&child));
        assert_eq!(after, before);
        refused(&dir.0, &parent, &input, "destination_exists");
    }
}

#[test]
fn workspace_root_descendant_member_and_even_matching_destination_refuse_enrollment() {
    let dir = TestDir::new();
    let root = &dir.0;
    let scratch = root.join("scratch/deep");
    let member = root.join("src/demo");
    fs::create_dir_all(&scratch).unwrap();
    fs::write(scratch.join("mine.bin"), [0, 255, 13, 10]).unwrap();
    fs::write(
        root.join("eska.toml"),
        "# keep\r\n[workspace]\r\nmembers={}\r\n",
    )
    .unwrap();
    enrollment(root, root, root, &member);
    fs::write(root.join(".gitignore"), "# keep\r\n!mine.bin\r\n").unwrap();
    enrollment(root, &scratch, root, &member);
    let before = tree(root);
    let mut relative = Command::new(env!("CARGO_BIN_EXE_eska"));
    relative.current_dir(root).args([
        "--project-dir",
        "scratch",
        "tools",
        "call",
        "project.new",
        "--allow-write",
    ]);
    let reply = invoke_bytes(&mut relative, Some(br#"{"name":"demo"}"#), false);
    assert_eq!(tree(root), before);
    let details = &reply["error"]["details"];
    assert_eq!(
        details["requestedDestination"],
        encoded(&Path::new("scratch").join("demo"))
    );
    assert_eq!(details["memberDestination"], encoded(&member));
    let base = root.join("src/base");
    fs::create_dir_all(base.join("src")).unwrap();
    fs::write(
        base.join("eska.toml"),
        "[project]\nname='base'\ntype='configuration'\n",
    )
    .unwrap();
    fs::write(
        root.join("eska.toml"),
        "[workspace.members.base]\nconfiguration='src/base'\n",
    )
    .unwrap();
    enrollment(root, &base.join("src"), root, &member);
    enrollment(root, &root.join("src"), root, &member);
    fs::create_dir(&member).unwrap();
    let exists = refused(
        root,
        &scratch,
        &json!({"name":"demo"}),
        "destination_exists",
    );
    assert_eq!(exists["error"]["details"]["path"], encoded(&member));
}

#[test]
fn invalid_input_and_failed_discovery_never_fall_back_to_creation() {
    let dir = TestDir::new();
    let parent = dir.0.join("parent");
    fs::create_dir(&parent).unwrap();
    for name in ["../escape", "/absolute", r"sub\child", "--help", ".", ".."] {
        refused(&dir.0, &parent, &json!({"name":name}), "invalid_field");
    }
    refused(
        &dir.0,
        &parent,
        &json!({"name":"demo","allowWorkspace":true}),
        "unknown_field",
    );
    refused(
        &dir.0,
        &parent,
        &json!({"name":"demo","platformVersion":"bad"}),
        "platform_version",
    );
    fs::write(parent.join("demo"), b"keep").unwrap();
    refused(
        &dir.0,
        &parent,
        &json!({"name":"demo"}),
        "destination_exists",
    );
    fs::write(dir.0.join("eska.toml"), "[workspace]\nmembers={}\n").unwrap();
    // Unlike a standalone directory, a member must have a portable lowercase name.
    refused(&dir.0, &parent, &json!({"name":"Demo"}), "member_name");
    fs::write(dir.0.join("eska.toml"), "[workspace\n").unwrap();
    refused(
        &dir.0,
        &parent,
        &json!({"name":"demo"}),
        "project_discovery",
    );
}

#[cfg(unix)]
#[test]
fn resolved_member_parent_and_symlink_collisions_use_core_preflight() {
    use std::{
        ffi::OsStr,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };

    let dir = TestDir::new();
    let root = &dir.0;
    let workspace = root.join(OsStr::from_bytes(b"workspace-\xff"));
    let inside = workspace.join("internal");
    let outside = root.join("outside");
    let alias = root.join("alias");
    fs::create_dir_all(&inside).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(workspace.join("eska.toml"), "[workspace]\n").unwrap();
    symlink(&workspace, &alias).unwrap();
    let src = workspace.join("src");
    symlink(&inside, &src).unwrap();
    enrollment(root, &alias, &workspace, &inside.join("demo"));
    symlink(&outside, workspace.join(".gitignore")).unwrap();
    refused(
        root,
        &alias,
        &json!({"name":"demo"}),
        "workspace_enrollment",
    );
    fs::remove_file(&src).unwrap();
    symlink(&outside, &src).unwrap();
    let input = json!({"name":"demo"});
    refused(root, &alias, &input, "invalid_destination");
    symlink(root.join("absent"), outside.join("demo")).unwrap();
    refused(root, &outside, &input, "destination_exists");
    refused(root, root, &json!({"name":"alias"}), "destination_exists");
}

#[test]
fn discovery_explains_the_refusal_without_an_enrollment_option_or_retry() {
    let list = call(Path::new("."), &["list"], None, true);
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "project.new")
        .unwrap();
    assert_eq!(tool["effect"], "write");
    assert_eq!(tool["requiresAllowWrite"], true);
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        tool["inputSchema"]["properties"].as_object().unwrap().len(),
        2
    );
    let contract: Value =
        serde_json::from_str(include_str!("../fixtures/project-new.json")).unwrap();
    for (key, expected) in contract.as_object().unwrap() {
        assert_eq!(&tool[key], expected, "{key}");
    }
    assert_eq!(tool["outcomes"]["automaticRetry"], false);
}

#[test]
fn ambiguous_name_is_rejected_before_dispatch() {
    let dir = TestDir::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .current_dir(&dir.0)
        .env("ESKA_PROJECT_BINARY", dir.0.join("missing"))
        .args(["tools", "call", "project.new", "--allow-write"]);
    let reply = invoke_bytes(&mut command, Some(br#"{"name":"one","name":"two"}"#), false);
    assert_eq!(reply["error"]["kind"], "invalid_json");
    assert!(tree(&dir.0).is_empty());
}

#[cfg(unix)]
#[test]
fn incompatible_or_invalid_backend_does_not_trigger_an_unguarded_retry() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new();
    let stub = dir.0.join("component");
    fs::write(
        &stub,
        r#"#!/bin/sh
printf '%s\n' "$@" >> argv
printf '%s' "$REPLY_JSON"
echo 'private component diagnostic' >&2
exit "$STATUS"
"#,
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    for (status, body) in [
        ("2", ""),
        ("0", r#"{"schema_version":1,"result":{}}"#),
        (
            "1",
            r#"{"schema_version":1,"kind":"project","status":"error","error":{"code":"io","code":"member_name","data":{}}}"#,
        ),
        (
            "0",
            r#"{"schema_version":1,"kind":"project","status":"error","error":{"code":"io","data":{}}}"#,
        ),
        (
            "1",
            r#"{"schema_version":1,"kind":"project","status":"error","error":{"code":"workspace_enrollment_required","data":{}}}"#,
        ),
    ] {
        fs::write(dir.0.join("argv"), []).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .env("ESKA_PROJECT_BINARY", &stub)
            .env("STATUS", status)
            .env("REPLY_JSON", body)
            .args([
                "--project-dir",
                ".",
                "tools",
                "call",
                "project.new",
                "--allow-write",
            ]);
        let reply = invoke_bytes(&mut command, Some(br#"{"name":"demo"}"#), false);
        assert_eq!(
            reply,
            json!({"schema_version":1,"error":{
                "kind":"invalid_backend_response","details":{"writeOutcomeUnknown":true}
            }})
        );
        let argv = fs::read_to_string(dir.0.join("argv")).unwrap();
        assert_eq!(
            argv.lines().collect::<Vec<_>>(),
            [
                "--project-dir=.",
                "new",
                "--type=configuration",
                "--standalone-only",
                "--format=json",
                "demo"
            ]
        );
    }
}
