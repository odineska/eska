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
