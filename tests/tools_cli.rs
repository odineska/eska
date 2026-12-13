use serde_json::{Value, json};
use std::{
    io::Write as _,
    process::{Command, Stdio},
};

fn call(root: &std::path::Path, args: &[&str], input: Option<&Value>, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska"))
        .args(["--project-dir"])
        .arg(root)
        .arg("tools")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(input).unwrap())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    value
}

#[test]
fn discovery_and_schema_rejections_do_not_need_a_backend_or_project() {
    let root = std::path::Path::new("not-a-project");
    let list = call(root, &["list"], None, true);
    let list_ru = call(root, &["list", "--lang", "ru"], None, true);
    assert_eq!(list, list_ru);
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(
        tools
            .iter()
            .any(|tool| tool["name"] == "metadata.create_apply"
                && tool["requiresAllowWrite"] == true)
    );
    let blocked = call(root, &["call", "metadata.create_apply"], None, false);
    assert_eq!(blocked["error"]["kind"], "write_flag_required");
    let unknown = call(root, &["call", "system.run"], None, false);
    assert_eq!(unknown["error"]["kind"], "unknown_tool");
    let missing = call(root, &["call", "metadata.inspect"], Some(&json!({})), false);
    assert_eq!(missing["error"]["details"]["field"], "objectId");
    let unknown_field = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"argv": ["--help"]})),
        false,
    );
    assert_eq!(unknown_field["error"]["kind"], "unknown_field");
    let invalid_limit = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"limit":501})),
        false,
    );
    assert_eq!(invalid_limit["error"]["kind"], "invalid_field");
}

mod support;

#[test]
fn tools_create_root_and_catalog_then_inspect_using_discovered_id() {
    let dir = support::TestDir::new();
    let source = dir.0.join("src");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    let schema = call(
        &dir.0,
        &["call", "metadata.object_schema"],
        Some(&json!({})),
        true,
    );
    assert!(schema["result"]["requestSchemas"]["create"].is_object());
    for (kind, name, path) in [
        ("Configuration", "Demo", source.join("Configuration.xml")),
        ("Catalog", "Клиенты", source.join("Catalogs/Клиенты.xml")),
    ] {
        let request = json!({"request":{"schemaVersion":1,"request":{"operation":"create","kind":kind,"name":name}}});
        let plan = call(
            &dir.0,
            &["call", "metadata.create_preview"],
            Some(&request),
            true,
        );
        assert_eq!(plan["result"]["valid"], true);
        assert!(!path.exists());
        let apply = json!({"plan":plan});
        assert_eq!(
            call(
                &dir.0,
                &["call", "metadata.create_apply"],
                Some(&apply),
                false
            )["error"]["kind"],
            "write_flag_required"
        );
        assert!(!path.exists());
        call(
            &dir.0,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&apply),
            true,
        );
        let before = std::fs::read(&path).unwrap();
        assert!(
            call(
                &dir.0,
                &["call", "metadata.create_apply", "--allow-write"],
                Some(&apply),
                false
            )["error"]["kind"]
                .is_string()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    let list = call(
        &dir.0,
        &["call", "metadata.list"],
        Some(&json!({"kind":"catalog"})),
        true,
    );
    let id = list["result"]["objects"][0]["id"]["objectId"].clone();
    assert_eq!(id, "catalog:Клиенты");
    let inspect = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":id})),
        true,
    );
    assert_eq!(inspect["result"]["object"]["name"], "Клиенты");
}
