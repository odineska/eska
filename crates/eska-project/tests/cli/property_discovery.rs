use super::{Path, Value, command, fs, success};
use serde_json::json;
use std::{collections::BTreeSet, io::Write as _, process::Stdio};

#[path = "../../../../tests/fixtures/property-discovery/mod.rs"]
mod sample;
use sample::{files, fixture};

fn directories(root: &Path) -> BTreeSet<std::path::PathBuf> {
    fn visit(root: &Path, current: &Path, result: &mut BTreeSet<std::path::PathBuf>) {
        for entry in fs::read_dir(current).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                let path = entry.path();
                result.insert(path.strip_prefix(root).unwrap().to_path_buf());
                visit(root, &path, result);
            }
        }
    }
    let mut result = BTreeSet::new();
    visit(root, root, &mut result);
    result
}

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

fn send_locale(root: &Path, lang: &str, operation: &str, request: &Value, code: i32) -> Value {
    let mut child = command(root, lang)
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
    assert!(!out.stdout.contains(&0x1b));
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["schema_version"], 1);
    if code != 0 {
        let mut expected = serde_json::to_vec(&reply).unwrap();
        expected.push(b'\n');
        assert_eq!(out.stdout, expected);
    }
    reply
}

fn send(root: &Path, operation: &str, request: &Value, code: i32) -> Value {
    let reply = send_locale(root, "en-US", operation, request, code);
    if code != 0 {
        assert_eq!(reply, send_locale(root, "ru-RU", operation, request, code));
    }
    reply
}

fn rejected(root: &Path, request: &Value, kind: &str, details: &Value) -> Value {
    let reply = send(root, "check", request, 1);
    assert_eq!(
        reply,
        json!({
            "schema_version": 1, "error": {"kind": kind, "details": details}
        })
    );
    reply
}

fn type_details(request: &Value, reason: &str) -> Value {
    json!({
        "reason": reason, "objectId": request["objectId"], "path": request["path"],
        "schemaVersion": 1, "source": "metadata.property_types", "inputPointer": "/change/key"
    })
}

fn snapshot_details(request: &Value, actual: &Value, include_path: bool) -> Value {
    let mut details = json!({
        "reason": "source_snapshot_mismatch", "objectId": request["objectId"],
        "expectedSnapshot": request["snapshot"], "actualSnapshot": actual
    });
    if include_path {
        details["path"] = request["path"].clone();
    }
    details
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
    let before = (files(root), directories(root));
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
                let conflict = send(root, op, &stale, 1);
                assert_eq!(
                    conflict["error"],
                    json!({"kind":"property_conflict","details":{}})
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
    assert_eq!((files(root), directories(root)), before);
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
    let before = (files(&stand.0), directories(&stand.0));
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
    for (key, reason) in [
        (sibling.clone(), "duplicate_type_key"),
        (
            json!({"namespace":"urn:unknown","name":"Opaque"}),
            "unsupported_type_key",
        ),
    ] {
        request["change"][input] = key;
        let reply = rejected(
            &stand.0,
            &request,
            "property_invalid",
            &type_details(&request, reason),
        );
        let details = &reply["error"]["details"];
        let source = editing["discovery"]["sources"]
            .as_object()
            .unwrap()
            .values()
            .find(|source| source["tool"] == details["source"])
            .unwrap();
        let query = json!({
            "schemaVersion": details["schemaVersion"], "objectId": details["objectId"],
            "path": details["path"]
        });
        let recovered = send(&stand.0, source["cli"].as_str().unwrap(), &query, 0);
        assert_eq!(recovered, choices);
    }
    assert_eq!((files(&stand.0), directories(&stand.0)), before);
}

fn data_type_fields(editing: &Value) -> Vec<&Value> {
    editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|field| field["schema"]["kind"] == "dataType")
        .collect()
}

#[test]
fn type_diagnostics_preserve_refusals_and_do_not_echo_untrusted_input() {
    let stand = fixture();
    let before = (files(&stand.0), directories(&stand.0));
    let editing = inspect(&stand.0, "document:Sale/attribute:Target");
    let items = data_type_fields(&editing);
    for (index, field) in items.iter().enumerate() {
        let mut request = json!({
            "schemaVersion": 1, "objectId": editing["discovery"]["objectId"],
            "snapshot": editing["snapshot"], "path": field["path"],
            "change": {"kind": "dataType", "key": field["schema"]["key"]}
        });
        for lang in ["en-US", "ru-RU"] {
            let reply = send_locale(&stand.0, lang, "check", &request, 0);
            assert_eq!(reply["result"]["valid"], true);
            assert_eq!(reply["result"]["changed"], false);
            assert!(reply.get("error").is_none());
        }
        request["change"]["key"] = items[1 - index]["schema"]["key"].clone();
        rejected(
            &stand.0,
            &request,
            "property_invalid",
            &type_details(&request, "duplicate_type_key"),
        );
        for key in [
            json!({"namespace": "http://www.w3.org/2001/XMLSchema", "name": "notAType"}),
            json!({"namespace": "SECRET_NAMESPACE\ncredential", "name": "boolean"}),
            json!({"namespace": "urn:unknown", "name": format!("SECRET_NAME\n{}", "x".repeat(4096))}),
        ] {
            request["change"]["key"] = key;
            let reply = rejected(
                &stand.0,
                &request,
                "property_invalid",
                &type_details(&request, "unsupported_type_key"),
            );
            assert!(!reply.to_string().contains("SECRET_"));
        }
        // CFG validation precedes the source snapshot check and must keep its original error.
        for stale in [false, true] {
            request["snapshot"] = if stale {
                json!("0".repeat(64))
            } else {
                editing["snapshot"].clone()
            };
            request["change"]["key"] = json!({
                "namespace": "http://v8.1c.ru/8.1/data/enterprise/current-config", "name": "UnknownFamily.Target"
            });
            rejected(&stand.0, &request, "property_invalid", &json!({}));
            request["change"]["key"]["name"] = json!("CatalogRef.Missing");
            rejected(
                &stand.0,
                &request,
                "unknown_object",
                &json!({"objectId": "catalog:Missing"}),
            );
            for name in [
                "CatalogRef.SECRET_\n<xml>".into(),
                format!("CatalogRef.SECRET_{}", "a".repeat(4096)),
            ] {
                request["change"]["key"]["name"] = json!(name);
                rejected(&stand.0, &request, "unknown_object", &json!({}));
            }
        }
        request["objectId"] = json!("document:Missing");
        request["change"]["key"] = json!({"namespace": "urn:unknown", "name": "Opaque"});
        rejected(
            &stand.0,
            &request,
            "unknown_object",
            &json!({"objectId":"document:Missing"}),
        );
        request["objectId"] = editing["discovery"]["objectId"].clone();
        request["snapshot"] = editing["snapshot"].clone();
        request["change"]["key"] = json!({"namespace": "urn:unknown", "name": "Opaque"});
        request["path"][1]["occurrence"] = json!(99);
        rejected(&stand.0, &request, "property_unsupported", &json!({}));
        request["path"] = field["path"].clone();
        request["path"].as_array_mut().unwrap().pop();
        rejected(&stand.0, &request, "property_invalid", &json!({}));
        request["path"] = field["path"].clone();
        request["objectId"] = json!("document:Sale");
        rejected(&stand.0, &request, "property_unsupported", &json!({}));
        let document = inspect(&stand.0, "document:Sale");
        let comment = document["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"][0]["key"]["name"] == "Comment")
            .unwrap();
        request["path"] = comment["path"].clone();
        rejected(&stand.0, &request, "property_invalid", &json!({}));
        request["change"]["key"]
            .as_object_mut()
            .unwrap()
            .remove("name");
        rejected(&stand.0, &request, "invalid_request", &json!({}));
    }
    assert_eq!((files(&stand.0), directories(&stand.0)), before);
}

#[test]
fn source_snapshot_diagnostics_only_copy_safe_addresses_and_digest_tokens() {
    let stand = fixture();
    let before = (files(&stand.0), directories(&stand.0));
    let editing = inspect(&stand.0, "document:Sale/attribute:Target");
    let items = data_type_fields(&editing);
    for field in items {
        let mut request = json!({
            "schemaVersion": 1, "objectId": editing["discovery"]["objectId"],
            "snapshot": "0".repeat(64), "path": field["path"],
            "change": {"kind": "dataType", "key": {"namespace": "urn:unknown", "name": "SECRET_KEY"}}
        });
        rejected(
            &stand.0,
            &request,
            "property_conflict",
            &snapshot_details(&request, &editing["snapshot"], true),
        );
        for snapshot in [
            json!("SECRET_SNAPSHOT\ncredential"),
            json!("SECRET_LONG".repeat(4096)),
            json!("A".repeat(64)),
            json!("0".repeat(63)),
            json!("0".repeat(65)),
        ] {
            request["snapshot"] = snapshot;
            rejected(&stand.0, &request, "property_conflict", &json!({}));
        }
        request["snapshot"] = json!("0".repeat(64));
        for path in [
            json!([]),
            json!([{"key":{"namespace":"SECRET_NAMESPACE","name":"SECRET_FIELD"},"occurrence":0}]),
            json!([{"key":{"namespace":"http://v8.1c.ru/8.3/MDClasses","name":"Type"},"occurrence":0},
                {"key":{"namespace":"http://v8.1c.ru/8.1/data/core","name":"Type"},"occurrence":99}]),
        ] {
            request["path"] = path;
            let reply = rejected(
                &stand.0,
                &request,
                "property_conflict",
                &snapshot_details(&request, &editing["snapshot"], false),
            );
            assert!(!reply.to_string().contains("SECRET_"));
        }
    }
    assert_eq!((files(&stand.0), directories(&stand.0)), before);
}

#[test]
fn rejected_apply_uses_the_same_diagnostics_without_changing_sources() {
    // Each refusal owns its fixture; only the normal empty write lock may be created.
    for reason in [
        "unsupported_type_key",
        "duplicate_type_key",
        "source_snapshot_mismatch",
    ] {
        for lang in ["en-US", "ru-RU"] {
            let stand = fixture();
            let before = files(&stand.0);
            let before_directories = directories(&stand.0);
            let editing = inspect(&stand.0, "document:Sale/attribute:Target");
            let items = data_type_fields(&editing);
            let mut request = json!({
                "schemaVersion": 1, "objectId": editing["discovery"]["objectId"],
                "snapshot": editing["snapshot"], "path": items[0]["path"],
                "change": {"kind": "dataType", "key": {"namespace": "urn:unknown", "name": "SECRET_KEY"}}
            });
            let (kind, details) = if reason == "source_snapshot_mismatch" {
                request["snapshot"] = json!("0".repeat(64));
                (
                    "property_conflict",
                    snapshot_details(&request, &editing["snapshot"], true),
                )
            } else {
                if reason == "duplicate_type_key" {
                    request["change"]["key"] = items[1]["schema"]["key"].clone();
                }
                ("property_invalid", type_details(&request, reason))
            };
            let reply = send_locale(&stand.0, lang, "apply", &request, 1);
            assert_eq!(
                reply,
                json!({"schema_version":1,"error":{"kind":kind,"details":details}})
            );
            let after = files(&stand.0);
            for (path, bytes) in &after {
                if path == Path::new(".eska/metadata/write.lock") {
                    assert_eq!(bytes.as_slice(), b"");
                }
            }
            let sources: Vec<_> = after
                .into_iter()
                .filter(|(path, _)| path != Path::new(".eska/metadata/write.lock"))
                .collect();
            assert_eq!(sources, before);
            let mut expected_directories = before_directories;
            expected_directories.insert(".eska".into());
            expected_directories.insert(".eska/metadata".into());
            assert_eq!(directories(&stand.0), expected_directories);
        }
    }
}
