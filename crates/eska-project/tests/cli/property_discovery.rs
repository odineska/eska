use super::{Path, Value, command, fs, success};
use serde_json::json;
use std::{collections::BTreeSet, io::Write as _, process::Stdio};

#[path = "../../../../tests/fixtures/property-discovery/mod.rs"]
mod sample;
use sample::{files, fixture};

fn inspect(root: &Path, id: &str) -> Value {
    let read = |lang| {
        let output = command(root, lang)
            .args(["metadata", "inspect", "--object", id])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        success(&output)["result"]["editing"].take()
    };
    let editing = read("en");
    assert_eq!(editing, read("ru"));
    assert_eq!(editing["discovery"]["objectId"], id);
    editing
}

fn send(root: &Path, operation: &str, request: &Value, code: i32) -> Value {
    let mut child = command(root, "en")
        .args(["metadata", operation, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(request).unwrap())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{request} -> {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(out.stderr, [] as [u8; 0]);
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["schema_version"], 1);
    reply
}

fn lookup(root: &Path, editing: &Value, request: &Value, source: &Value, key: &Value) -> Value {
    let route = &editing["discovery"]["sources"][source.as_str().unwrap()];
    let mut query = request.clone();
    if route["requiresKey"] == true {
        assert!(key.is_object());
        query["key"] = key.clone();
    }
    let reply = send(root, route["cli"].as_str().unwrap(), &query, 0);
    let choice = &reply["result"]["choices"][0][route["resultMember"].as_str().unwrap()];
    choice.clone()
}

/// The test chooses a field and a candidate. No editor kind, XML or guessed argument name is used.
fn candidate(root: &Path, editing: &Value, field: &Value) -> Value {
    let d = &field["discovery"];
    let routes = &editing["discovery"];
    assert_eq!(d["status"], "previewRequired");
    let mut request = json!({"schemaVersion":routes["schemaVersion"],"objectId":routes["objectId"],"path":field["path"]});
    let mut change = json!({"kind":d["changeKind"]});
    let value = d["values"].as_array().map_or_else(
        || {
            if d["keySource"] == "schema.types" {
                let option = &field["schema"]["types"][0];
                change["key"] = option["key"].clone();
                lookup(
                    root,
                    editing,
                    &request,
                    &option["valueSource"],
                    &change["key"],
                )
            } else {
                let choice = lookup(root, editing, &request, &d["source"], &Value::Null);
                if choice.is_null() {
                    d["clear"][d["input"].as_str().unwrap()].clone()
                } else {
                    choice
                }
            }
        },
        |values| {
            values
                .iter()
                .find(|v| **v != field["value"])
                .unwrap()
                .clone()
        },
    );
    assert!(!value.is_null());
    change[d["input"].as_str().unwrap()] = if d["multiple"] == true {
        json!([value])
    } else {
        value
    };
    request["change"] = change;
    request["snapshot"] = editing["snapshot"].clone();
    if d["contextSnapshotRequired"] == true {
        request["contextSnapshot"] = editing["contextSnapshot"].clone();
    }
    request
}

#[test]
fn discovered_fields_preview_with_exact_paths_and_source_dependencies() {
    let stand = fixture();
    let root = &stand.0;
    let before = files(root);
    let mut covered = BTreeSet::new();
    for (id, names) in [
        ("configuration:Discovery", &["DefaultLanguage"][..]),
        (
            "document:Sale",
            &[
                "NumberPeriodicity",
                "UseStandardCommands",
                "RegisterRecords",
                "Numerator",
            ],
        ),
        ("document:Sale/attribute:Target", &["Type", "FillValue"]),
    ] {
        let editing = inspect(root, id);
        assert_eq!(editing["discovery"]["unlistedFields"], "unsupported");
        let op = editing["discovery"]["preview"]["cli"].as_str().unwrap();
        for field in editing["fields"].as_array().unwrap() {
            if !names.contains(&field["path"][0]["key"]["name"].as_str().unwrap()) {
                continue;
            }
            let request = candidate(root, &editing, field);
            let result = send(root, op, &request, 0);
            assert_eq!(result["result"]["valid"], true);
            if request.get("contextSnapshot").is_some() {
                let mut stale = request.clone();
                stale["contextSnapshot"] = json!("0".repeat(64));
                assert_eq!(
                    send(root, op, &stale, 1)["error"]["kind"],
                    "property_conflict"
                );
                stale.as_object_mut().unwrap().remove("contextSnapshot");
                assert_eq!(
                    send(root, op, &stale, 1)["error"]["kind"],
                    "property_context_required"
                );
            } else {
                assert_eq!(result["result"]["changed"], true);
                covered.insert(field["schema"]["kind"].as_str().unwrap().to_owned());
            }
            let mut stale = request;
            stale["snapshot"] = json!("0".repeat(64));
            assert_eq!(
                send(root, op, &stale, 1)["error"]["kind"],
                "property_conflict"
            );
        }
    }
    assert_eq!(
        covered,
        BTreeSet::from(
            [
                "boolean",
                "enum",
                "reference",
                "dataType",
                "references",
                "types",
                "value"
            ]
            .map(str::to_owned)
        )
    );
    assert_eq!(files(root), before);
}

#[test]
fn readable_fields_do_not_grant_writes_or_expose_an_unknown_property() {
    let stand = fixture();
    let doc = stand.0.join("src/Documents/Sale.xml");
    let permissions = fs::metadata(&doc).unwrap().permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(&doc, locked).unwrap();
    let editing = inspect(&stand.0, "document:Sale");
    fs::set_permissions(&doc, permissions).unwrap();
    assert_eq!(editing["writable"], false);
    let fields = editing["fields"].as_array().unwrap();
    assert_ne!(fields.as_slice(), [] as [Value; 0]);
    assert!(
        fields
            .iter()
            .all(|field| field["discovery"]["status"] == "readOnly"
                && field["path"][0]["key"]["name"] != "UnknownFlag")
    );
    assert!(
        editing["readOnlyProperties"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["key"]["name"] == "UnknownFlag"
                && item["reason"] == "unsupported_domain_or_shape")
    );
}

#[test]
fn type_candidates_are_bound_to_their_exact_path_and_still_require_preview() {
    let stand = fixture();
    let before = files(&stand.0);
    let editing = inspect(&stand.0, "document:Sale/attribute:Target");
    let fields = editing["fields"].as_array().unwrap();
    let items: Vec<_> = fields
        .iter()
        .filter(|f| f["schema"]["kind"] == "dataType")
        .collect();
    assert_eq!(items.len(), 2);
    let sibling = &items[1]["schema"]["key"];
    let routes = &editing["discovery"];
    let mut request = json!({"schemaVersion":routes["schemaVersion"],"objectId":routes["objectId"],"path":items[0]["path"]});
    let choices = send(&stand.0, "types", &request, 0);
    assert!(
        !choices["result"]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["key"] == *sibling)
    );
    request["snapshot"] = editing["snapshot"].clone();
    assert_eq!(
        send(&stand.0, "types", &request, 1)["error"]["kind"],
        "invalid_request"
    );
    let d = &items[0]["discovery"];
    request["change"] = json!({"kind":d["changeKind"]});
    let input = d["input"].as_str().unwrap();
    for key in [
        sibling.clone(),
        json!({"namespace":"urn:unknown","name":"Opaque"}),
    ] {
        request["change"][input] = key;
        assert_eq!(
            send(&stand.0, "check", &request, 1)["error"]["kind"],
            "property_invalid"
        );
    }
    assert_eq!(files(&stand.0), before);
}
