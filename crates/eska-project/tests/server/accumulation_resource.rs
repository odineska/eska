use super::{Client, fs, json, support};

#[path = "../../../../tests/fixtures/accumulation-resource/mod.rs"]
mod fixture;

#[path = "../../../../tests/fixtures/accumulation-resource/insertion.rs"]
mod insertion;

use fixture::OWNER;

#[test]
fn accumulation_resource_keeps_single_schema_for_legacy_clients() {
    let stand = support::TestDir::new();
    fixture::populate(&stand.0, "Turnovers", "Managed");
    let mut client = Client::new(&stand.0, "en");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":134},"client":{"name":"legacy","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
    let single = client.request("metadata/creationSchema", &args);
    assert_eq!(single["kinds"], json!(["resource"]));
    assert!(single.get("typeSets").is_none());
    assert_eq!(
        single["capabilities"]["numberQualifiers"],
        json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
    );
    args["allKinds"] = json!(true);
    assert_eq!(
        client.response("metadata/creationSchema", &args)["error"]["code"],
        -32602
    );
    client.finish();
}

#[test]
fn accumulation_resource_rpc_discovers_and_applies_only_reviewed_bytes() {
    for (register_type, owner_lock) in fixture::PROFILES {
        check_rpc_profile(register_type, owner_lock);
    }
}

fn check_rpc_profile(register_type: &str, owner_lock: &str) {
    for locale in ["ru", "en"] {
        let stand = support::TestDir::new();
        fixture::populate(&stand.0, register_type, owner_lock);
        let path = stand.0.join(fixture::TARGET);
        let before = fs::read_to_string(&path).unwrap();
        let mut client = Client::new(&stand.0, locale);
        client.request("initialize", &json!({"apiVersion":{"major":1,"minor":135},"client":{"name":"accumulation-resource","version":"1"},"allowPropertyEdits":true}));
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
        let schema = client.request("metadata/creationSchema", &args);
        assert_eq!(schema["writable"], true);
        assert_eq!(schema["kinds"], json!(["resource"]));
        assert_eq!(schema["references"], json!([]));
        let number = json!({"kind":"number","digits":15,"fractionDigits":2,"nonNegative":false});
        let types = &schema["capabilities"]["primitiveTypes"];
        assert_eq!(types.as_array().unwrap().len(), 1);
        assert_eq!(types[0]["default"], number);
        assert_eq!(
            schema["capabilities"]["numberQualifiers"],
            json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
        );
        let mut aggregate_args = args.clone();
        aggregate_args.as_object_mut().unwrap().remove("kind");
        aggregate_args["allKinds"] = json!(true);
        let aggregate = client.request("metadata/creationSchema", &aggregate_args);
        assert_eq!(aggregate["availableKinds"], json!(["resource"]));
        assert_eq!(aggregate["defaultKind"], "resource");
        assert_eq!(aggregate["snapshot"], schema["snapshot"]);
        for option in aggregate["kindOptions"].as_array().unwrap() {
            assert_eq!(option["writable"], option["value"] == "resource");
        }
        args["request"] = fixture::request(&schema["snapshot"])["request"].clone();
        args["request"]["comment"] = json!("Original comment");
        args["request"]["synonyms"] = json!([{"language":"ru","content":"Новая сумма"}]);
        let plan = client.request("metadata/previewCreate", &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let changes = plan["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        let change = &changes[0];
        assert_eq!(change["range"]["start"], change["range"]["end"]);
        let offset = usize::try_from(change["range"]["start"].as_u64().unwrap()).unwrap();
        let insertion = change["replacement"].as_str().unwrap();
        assert!(!insertion.contains("Indexing"));
        assert!(insertion.contains("<FillChecking>DontCheck</FillChecking>"));
        let mut expected = before.clone();
        expected.insert_str(offset, insertion);
        args["prepared"] = plan["prepared"].clone();
        check_direct_markers(&stand, &mut client, &args);
        let stale = format!("{before}<!-- external edit -->");
        fs::write(&path, &stale).unwrap();
        assert_eq!(
            client.response("metadata/create", &args)["error"]["data"]["kind"],
            "property_conflict"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), stale);
        fs::write(&path, &before).unwrap();
        for (relative, from, to) in [
            (
                "src/Configuration.xml",
                ">Managed</DataLockControlMode>",
                ">Automatic</DataLockControlMode>",
            ),
            (
                "src/Documents/Recorder.xml",
                "AccumulationRegister.Turnovers",
                "AccumulationRegister.Other",
            ),
        ] {
            let dependency = stand.0.join(relative);
            let original = fs::read_to_string(&dependency).unwrap();
            let modified = original.replace(from, to);
            assert_ne!(modified, original);
            fs::write(&dependency, &modified).unwrap();
            assert!(client.response("metadata/create", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            assert_eq!(fs::read_to_string(&dependency).unwrap(), modified);
            fs::write(&dependency, original).unwrap();
        }
        let created = client.request("metadata/create", &args);
        assert_eq!(created["objectId"], format!("{OWNER}/resource:NewAmount"));
        assert_eq!(created["uuid"], plan["prepared"]["identity"]["uuid"]);
        assert_eq!(
            created["snapshot"],
            plan["prepared"]["expectedOutputSnapshot"]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        insertion::assert_insertion(&before, &expected, created["uuid"].as_str().unwrap());
        assert!(client.response("metadata/create", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        check_resource_edits(&mut client, &path, &expected, &created);
        client.finish();
    }
}

fn check_direct_markers(stand: &support::TestDir, client: &mut Client, args: &serde_json::Value) {
    fixture::with_direct_markers(&stand.0, || {
        let blocked = client.request("metadata/creationSchema", args);
        assert_eq!(blocked["writable"], false);
        let mut current = args.clone();
        current["request"] = fixture::request(&blocked["snapshot"])["request"].take();
        for (method, input) in [
            ("metadata/previewCreate", &current),
            ("metadata/create", args),
        ] {
            let error = client.response(method, input);
            assert_eq!(error["error"]["data"]["kind"], "property_read_only");
        }
    });
}

fn check_resource_edits(
    client: &mut Client,
    path: &std::path::Path,
    expected: &str,
    created: &serde_json::Value,
) {
    let mut edit = json!({"sessionId":created["sessionId"],"projectId":created["projectId"],"generation":created["generation"],"objectId":created["objectId"]});
    let editing = client.request("metadata/propertyEditing", &edit);
    let undo = json!({"sessionId":created["sessionId"],"projectId":created["projectId"],"generation":created["generation"],"objectId":created["objectId"],"snapshot":created["snapshot"],"direction":"undo"});
    assert_eq!(
        client.response("metadata/undoProperty", &undo)["error"]["data"]["kind"],
        "property_history_unavailable"
    );
    for (name, change) in [
        (
            "Type",
            json!({"kind":"types","keys":[{"namespace":"http://www.w3.org/2001/XMLSchema","name":"string"}]}),
        ),
        ("Digits", json!({"kind":"text","value":"14"})),
        ("Indexing", json!({"kind":"text","value":"DontIndex"})),
        ("FillChecking", json!({"kind":"text","value":"ShowError"})),
    ] {
        let mut forbidden = edit.clone();
        forbidden["snapshot"] = editing["snapshot"].clone();
        let md = "http://v8.1c.ru/8.3/MDClasses";
        let core = "http://v8.1c.ru/8.1/data/core";
        forbidden["path"] = if name == "Digits" {
            json!([{"key":{"namespace":md,"name":"Type"},"occurrence":0},
                   {"key":{"namespace":core,"name":"NumberQualifiers"},"occurrence":0},
                   {"key":{"namespace":core,"name":name},"occurrence":0}])
        } else {
            json!([{"key":{"namespace":md,"name":name},"occurrence":0}])
        };
        forbidden["change"] = change;
        assert_eq!(
            client.response("metadata/updateProperty", &forbidden)["error"]["data"]["kind"],
            "property_unsupported",
            "{name}"
        );
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
    }
    for name in ["Comment", "Synonym"] {
        let editing = client.request("metadata/propertyEditing", &edit);
        let fields = editing["fields"].as_array().unwrap();
        assert!(!fields.iter().any(|f| matches!(
            f["path"][0]["key"]["name"].as_str(),
            Some("Type" | "Indexing" | "FillChecking")
        )));
        let field = fields
            .iter()
            .find(|f| f["path"][0]["key"]["name"] == name)
            .unwrap();
        edit["snapshot"] = editing["snapshot"].clone();
        edit["path"] = field["path"].clone();
        edit["change"] = json!({"kind":"text","value":"Изменено"});
        let preview = client.request("metadata/previewProperty", &edit);
        assert_eq!(preview["valid"], true);
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
        let updated = client.request("metadata/updateProperty", &edit);
        assert_ne!(fs::read_to_string(path).unwrap(), expected);
        let undo = json!({"sessionId":created["sessionId"],"projectId":created["projectId"],"generation":updated["generation"],"objectId":created["objectId"],"snapshot":updated["editing"]["snapshot"],"direction":"undo"});
        let reverted = client.request("metadata/undoProperty", &undo);
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
        edit["generation"] = reverted["generation"].clone();
    }
}
