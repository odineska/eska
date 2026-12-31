use super::{Client, Value, json};

#[path = "../../../../tests/fixtures/property-discovery/mod.rs"]
mod sample;
use sample::{files, fixture};

const OBJECT: &str = "document:Sale/attribute:Target";

fn without_context(mut editing: Value) -> Value {
    let document = editing.as_object_mut().unwrap();
    for key in ["sessionId", "projectId", "generation", "eventSequence"] {
        document.remove(key);
    }
    editing
}

/// Remove only additive discovery and per-session identities before comparing the complete old payload.
fn legacy_payload(editing: Value) -> Value {
    let mut editing = without_context(editing);
    let document = editing.as_object_mut().unwrap();
    document.remove("requestSchemas");
    document.remove("discovery");
    for field in editing["fields"].as_array_mut().unwrap() {
        field.as_object_mut().unwrap().remove("discovery");
        if let Some(types) = field["schema"]
            .get_mut("types")
            .and_then(Value::as_array_mut)
        {
            for choice in types {
                choice.as_object_mut().unwrap().remove("valueSource");
            }
        }
    }
    editing
}

fn assert_discovery(editing: &Value, allow_edits: bool) {
    assert_eq!(editing["discovery"]["objectId"], OBJECT);
    assert_eq!(
        editing["discovery"]["rpcContext"],
        json!(["sessionId", "projectId", "generation"])
    );
    for name in ["change", "choices", "types"] {
        let schema = &editing["requestSchemas"][name];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["properties"]["schemaVersion"]["const"], 1);
        assert!(schema["properties"]["objectId"].is_object());
        assert!(schema["properties"]["path"].is_object());
    }
    for field in editing["fields"].as_array().unwrap() {
        let discovery = &field["discovery"];
        assert_eq!(
            discovery["status"],
            if allow_edits {
                "previewRequired"
            } else {
                "readOnly"
            }
        );
        assert!(discovery["changeKind"].is_string());
        assert!(discovery["input"].is_string());
        assert!(discovery["multiple"].is_boolean());
        assert_eq!(discovery["contextSnapshotRequired"], false);
        if matches!(field["schema"]["kind"].as_str(), Some("dataType" | "types")) {
            assert_eq!(discovery["source"], "types");
        }
    }
}

/// Form the change solely from live discovery; the client has no editor-kind-to-argument table.
fn preview_types(client: &mut Client, args: &Value, editing: &Value, allow_edits: bool) {
    let mut type_edits = 0;
    for field in editing["fields"].as_array().unwrap() {
        let discovery = &field["discovery"];
        if discovery["source"] != "types" {
            continue;
        }
        type_edits += 1;
        let mut request = args.clone();
        request["objectId"] = editing["discovery"]["objectId"].clone();
        request["path"] = field["path"].clone();
        let route = &editing["discovery"]["sources"][discovery["source"].as_str().unwrap()];
        assert_eq!(route["rpc"], "metadata/propertyTypeChoices");
        let choices = client.request(route["rpc"].as_str().unwrap(), &request);
        let member = route["resultMember"].as_str().unwrap();
        let selected = &choices[editing["discovery"]["resultList"].as_str().unwrap()][0];
        assert!(selected[member].is_object());
        let mut change = json!({"kind":discovery["changeKind"]});
        let input = discovery["input"].as_str().unwrap();
        change[input] = if discovery["multiple"].as_bool().unwrap() {
            json!([selected[member]])
        } else {
            selected[member].clone()
        };
        request["snapshot"] = editing["snapshot"].clone();
        request["change"] = change;
        assert!(request.get("schemaVersion").is_none());
        let preview_method = &editing["discovery"]["preview"]["rpc"];
        assert_eq!(preview_method, "metadata/previewProperty");
        let preview = client.request(preview_method.as_str().unwrap(), &request);
        assert_eq!(preview["valid"], true);
        assert_eq!(preview["changed"], true);
        assert_ne!(
            preview["changes"].as_array().unwrap().as_slice(),
            [] as [Value; 0]
        );
        if !allow_edits {
            let rejected = client.response("metadata/updateProperty", &request);
            assert_eq!(rejected["error"]["data"]["kind"], "property_read_only");
        }
    }
    assert_eq!(
        type_edits, 3,
        "both occurrences and the type list must work"
    );
}

/// New clients can discover type edits; API 1.133 and object writability keep their old meanings.
#[test]
fn property_discovery_is_additive_and_builds_read_only_rpc_previews() {
    let stand = fixture();
    let original = files(&stand.0);
    let mut locale_payloads = Vec::new();
    for locale in ["ru", "en"] {
        let mut machine_payloads = Vec::new();
        for allow_edits in [false, true] {
            let mut legacy = None;
            for minor in [133, 134] {
                let mut client = Client::new(&stand.0, locale);
                let hello = client.request(
                    "initialize",
                    &json!({"apiVersion":{"major":1,"minor":minor},
                        "client":{"name":"property-discovery","version":"1"},
                        "allowPropertyEdits":allow_edits}),
                );
                assert_eq!(hello["capabilities"]["propertyEditing"], allow_edits);
                let session = client.request(
                    "workspace/open",
                    &json!({"start":{"value":stand.0,"encoding":"utf-8"},
                        "selection":{"kind":"current"},"diskCache":false}),
                );
                let project = &session["projects"][0];
                let args = json!({"sessionId":session["sessionId"],
                    "projectId":project["projectId"],"generation":project["generation"],
                    "objectId":OBJECT});
                let editing = client.request("metadata/propertyEditing", &args);
                assert_eq!(editing["writable"], true);
                assert_eq!(editing["addRemove"], false);
                assert_eq!(editing["undo"], false);
                assert_eq!(editing["redo"], false);
                assert!(editing["snapshot"].is_string());
                assert!(editing["profile"].is_string());
                assert!(editing["readOnlyProperties"].is_array());
                assert!(editing["fields"].as_array().unwrap().len() >= 3);
                for key in ["sessionId", "projectId", "generation"] {
                    assert_eq!(editing[key], args[key]);
                }

                if minor == 133 {
                    assert!(editing.get("requestSchemas").is_none());
                    assert!(editing.get("discovery").is_none());
                    for field in editing["fields"].as_array().unwrap() {
                        assert!(field.get("discovery").is_none());
                        if let Some(types) = field["schema"]["types"].as_array() {
                            assert!(
                                types
                                    .iter()
                                    .all(|choice| choice.get("valueSource").is_none())
                            );
                        }
                    }
                    legacy = Some(legacy_payload(editing));
                } else {
                    assert_eq!(legacy.as_ref().unwrap(), &legacy_payload(editing.clone()));
                    assert_discovery(&editing, allow_edits);
                    preview_types(&mut client, &args, &editing, allow_edits);
                    assert_eq!(files(&stand.0), original);
                    let after = client.request("metadata/propertyEditing", &args);
                    assert_eq!(after, editing);
                    machine_payloads.push(without_context(editing));
                }
                client.finish();
                assert_eq!(files(&stand.0), original);
            }
        }
        locale_payloads.push(machine_payloads);
    }
    assert_eq!(locale_payloads[0], locale_payloads[1]);
}

/// Unlike the general client helper, reject every notification emitted by a failed edit.
fn quiet_response(client: &mut Client, method: &str, args: &Value) -> Value {
    client.serial += 1;
    client.send(&json!({"jsonrpc":"2.0","id":client.serial,"method":method,"params":args}));
    let response = client
        .output
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert_eq!(
        response["id"], client.serial,
        "unexpected event: {response}"
    );
    response
}

fn assert_property_failure(
    client: &mut Client,
    method: &str,
    request: &Value,
    kind: &str,
    details: &Value,
) -> Value {
    let response = quiet_response(client, method, request);
    assert_eq!(
        response,
        json!({"jsonrpc":"2.0","id":client.serial,
            "error":{"code":-32000,"message":"Request failed","data":{
                "kind":kind,"details":details,"sessionId":request["sessionId"],
                "projectId":request["projectId"],"generation":request["generation"]}}})
    );
    let encoded = serde_json::to_string(&response).unwrap();
    assert!(!encoded.contains("SECRET_PROPERTY_DIAGNOSTIC"));
    assert!(!encoded.contains("automaticRetry"));
    response
}

fn type_details(reason: &str, path: &Value) -> Value {
    json!({"reason":reason,"objectId":OBJECT,"path":path,"schemaVersion":1,
        "source":"metadata.property_types","inputPointer":"/change/key"})
}

fn failure_cases(mut request: Value, editing: &Value) -> Vec<(Value, &'static str, Value)> {
    let fields = editing["fields"].as_array().unwrap();
    let mut cases = Vec::new();
    let path = request["path"].clone();
    request["change"] = json!({"kind":"dataType","key":{
        "namespace":"http://www.w3.org/2001/XMLSchema",
        "name":"SECRET_PROPERTY_DIAGNOSTIC\nunknown"}});
    cases.push((
        request.clone(),
        "property_invalid",
        type_details("unsupported_type_key", &path),
    ));
    request["change"]["key"] = json!({
        "namespace":format!("SECRET_PROPERTY_DIAGNOSTIC\n{}", "x".repeat(4096)),
        "name":"unknown"
    });
    cases.push((
        request.clone(),
        "property_invalid",
        type_details("unsupported_type_key", &path),
    ));
    request["change"]["key"] =
        json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"});
    cases.push((
        request.clone(),
        "property_invalid",
        type_details("duplicate_type_key", &path),
    ));
    request["snapshot"] = json!("0".repeat(64));
    let conflict = json!({"reason":"source_snapshot_mismatch","objectId":OBJECT,
        "path":path,"expectedSnapshot":request["snapshot"],"actualSnapshot":editing["snapshot"]});
    cases.push((request.clone(), "property_conflict", conflict.clone()));
    request["path"][1]["occurrence"] = json!(999);
    let mut missing = conflict;
    missing.as_object_mut().unwrap().remove("path");
    cases.push((request.clone(), "property_conflict", missing.clone()));
    request["path"] = path.clone();
    request["path"][1]["key"]["name"] = json!("SECRET_PROPERTY_DIAGNOSTIC\npath");
    cases.push((request.clone(), "property_conflict", missing));
    request["snapshot"] = json!("SECRET_PROPERTY_DIAGNOSTIC\nsnapshot");
    cases.push((request.clone(), "property_conflict", json!({})));

    // A type operation on text/list fields and early CFG validation stay unexplained.
    let mut text_request = request.clone();
    text_request["snapshot"] = editing["snapshot"].clone();
    text_request["objectId"] = json!("document:Sale");
    text_request["path"] = json!([{"key":{
        "namespace":"http://v8.1c.ru/8.3/MDClasses","name":"Comment"},"occurrence":0}]);
    cases.push((text_request, "property_invalid", json!({})));
    request["snapshot"] = editing["snapshot"].clone();
    request["path"] = fields
        .iter()
        .find(|field| field["schema"]["kind"] == "types")
        .unwrap()["path"]
        .clone();
    cases.push((request.clone(), "property_invalid", json!({})));
    request["path"] = path.clone();
    request["path"][1]["occurrence"] = json!(999);
    cases.push((request.clone(), "property_unsupported", json!({})));
    request["path"] = path;
    request["snapshot"] = json!("0".repeat(64));
    request["change"]["key"] = json!({"namespace":"http://v8.1c.ru/8.1/data/enterprise/current-config","name":"BadFamily.SECRET_PROPERTY_DIAGNOSTIC"});
    cases.push((request.clone(), "property_invalid", json!({})));
    request["change"]["key"]["name"] = json!("CatalogRef.Absent");
    cases.push((
        request.clone(),
        "unknown_object",
        json!({"objectId":"catalog:Absent"}),
    ));

    request["change"]["key"]["name"] = json!("CatalogRef.SECRET_PROPERTY_DIAGNOSTIC\n<xml>");
    cases.push((request, "unknown_object", json!({})));
    cases
}

fn check_failures(
    client: &mut Client,
    request: &Value,
    args: &Value,
    editing: &Value,
    choices: &Value,
    minor: u32,
    writable: bool,
) {
    for (request, kind, details) in failure_cases(request.clone(), editing) {
        let details = if minor >= 136 || kind == "unknown_object" {
            details
        } else {
            json!({})
        };
        let reply =
            assert_property_failure(client, "metadata/previewProperty", &request, kind, &details);
        let evidence = &reply["error"]["data"]["details"];
        if let Some(tool) = evidence.get("source") {
            let route = &editing["discovery"]["sources"]["types"];
            assert_eq!(tool, &route["tool"]);
            let mut query = args.clone();
            query["objectId"] = evidence["objectId"].clone();
            query["path"] = evidence["path"].clone();
            let lookup = client.request(route["rpc"].as_str().unwrap(), &query);
            assert_eq!(&lookup, choices);
        }
        if writable {
            assert_property_failure(client, "metadata/updateProperty", &request, kind, &details);
        } else {
            let response = quiet_response(client, "metadata/updateProperty", &request);
            assert_eq!(
                response,
                json!({"jsonrpc":"2.0","id":client.serial,
                            "error":{"code":-32000,"message":"Request failed","data":{
                                "kind":"property_read_only","details":{"reason":"client_read_only"}}}})
            );
        }

        let after = quiet_response(client, "metadata/propertyEditing", args);
        assert_eq!(&after["result"], editing);
    }
}

fn check_undo_and_write_guard(
    client: &mut Client,
    args: &Value,
    request: &Value,
    lock: &std::fs::File,
) {
    let mut undo = args.clone();
    undo["direction"] = json!("undo");
    undo["snapshot"] = json!("0".repeat(64));
    assert_property_failure(
        client,
        "metadata/undoProperty",
        &undo,
        "property_conflict",
        &json!({}),
    );
    lock.try_lock().unwrap();
    assert_property_failure(
        client,
        "metadata/updateProperty",
        request,
        "property_edit_busy",
        &json!({}),
    );
    lock.unlock().unwrap();
}

/// The negotiated minor gates only the new diagnostics, never planning, guards or error context.
#[test]
fn property_diagnostics_preserve_rpc_envelopes_and_reject_without_writes_or_events() {
    let stand = fixture();
    // The writer guard creates its persistent lock even when the planner rejects an edit.
    let directory = stand.0.join(".eska/metadata");
    std::fs::create_dir_all(&directory).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("write.lock"))
        .unwrap();
    let original = files(&stand.0);
    for locale in ["ru", "en"] {
        for minor in [133, 134, 135, 136] {
            for writable in [false, true] {
                let mut client = Client::new(&stand.0, locale);
                let hello = client.request(
                    "initialize",
                    &json!({
                        "apiVersion":{"major":1,"minor":minor},
                        "client":{"name":"property-diagnostics","version":"1"},
                        "locale":if locale == "ru" { "ru-RU" } else { "en-US" },
                        "allowPropertyEdits":writable
                    }),
                );
                assert_eq!(hello["apiVersion"], json!({"major":1,"minor":158}));
                assert_eq!(hello["capabilities"]["propertyEditing"], writable);
                let session = client.request(
                    "workspace/open",
                    &json!({
                        "start":{"value":stand.0,"encoding":"utf-8"},
                        "selection":{"kind":"current"},"diskCache":false
                    }),
                );
                let project = &session["projects"][0];
                let args = json!({"sessionId":session["sessionId"],
                    "projectId":project["projectId"],"generation":project["generation"],
                    "objectId":OBJECT});
                let editing = client.request("metadata/propertyEditing", &args);
                let fields = editing["fields"].as_array().unwrap();
                let members: Vec<_> = fields
                    .iter()
                    .filter(|field| field["schema"]["kind"] == "dataType")
                    .collect();
                assert_eq!(members.len(), 2);
                let mut request = args.clone();
                request["path"] = members[0]["path"].clone();
                request["snapshot"] = editing["snapshot"].clone();
                let mut choices_request = args.clone();
                choices_request["path"] = request["path"].clone();
                let choices = client.request("metadata/propertyTypeChoices", &choices_request);
                assert!(choices["choices"].as_array().unwrap().iter().all(|choice| {
                    choice["key"]
                        != json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"})
                }));

                request["change"] = json!({"kind":"dataType","key":members[0]["schema"]["key"]});
                let mut malformed = request.clone();
                malformed["change"]["key"]
                    .as_object_mut()
                    .unwrap()
                    .remove("name");
                let invalid = quiet_response(&mut client, "metadata/previewProperty", &malformed);
                assert_eq!(
                    invalid,
                    json!({"jsonrpc":"2.0","id":client.serial,
                    "error":{"code":-32602,"message":"Invalid params"}})
                );
                check_failures(
                    &mut client,
                    &request,
                    &args,
                    &editing,
                    &choices,
                    minor,
                    writable,
                );
                assert_eq!(files(&stand.0), original);
                // A valid no-op and type-choice reads remain successes after every rejected mutation.
                let noop = client.request("metadata/previewProperty", &request);
                assert_eq!(noop["valid"], true);
                assert_eq!(noop["changed"], false);
                assert_eq!(
                    client.request("metadata/propertyTypeChoices", &choices_request),
                    choices
                );
                if writable {
                    check_undo_and_write_guard(&mut client, &args, &request, &lock);
                }
                let after = quiet_response(&mut client, "metadata/propertyEditing", &args);
                assert_eq!(after["result"], editing);
                client.finish();
                assert_eq!(files(&stand.0), original);
            }
        }
    }
}
