use super::{Client, Value, fs, json, support};
#[path = "../../../../tests/fixtures/accumulation-dimension/mod.rs"]
mod sample;
use sample::{ENUM_PROFILES, PROFILES, Profile, TARGET};

#[test]
fn accumulation_dimension_rpc_requires_write_opt_in_and_a_live_target() {
    for profile in PROFILES.iter().chain(&ENUM_PROFILES) {
        check_creation(profile);
    }
}

fn check_creation(profile: &Profile) {
    let mut schemas = None;
    for (lang, write) in [("en", false), ("ru", true), ("en", true)] {
        let owner = profile.owner;
        let stand = support::TestDir::new();
        profile.populate(&stand.0);
        let mut client = Client::new(&stand.0, lang);
        client.request("initialize", &json!({"apiVersion":{"major":1,"minor":135},"client":{"name":"accumulation-dimension","version":"1"},"allowPropertyEdits":write}));
        let session = client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":owner,"kind":"dimension"});
        let single = client.request("metadata/creationSchema", &args);
        assert_eq!(single["writable"], write);
        args.as_object_mut().unwrap().remove("kind");
        args["allKinds"] = json!(true);
        let all = client.request("metadata/creationSchema", &args);
        profile.assert_schema(&single, &all);
        args.as_object_mut().unwrap().remove("allKinds");
        args["request"] = profile.request(&single["snapshot"])["request"].clone();
        if !write {
            assert!(client.response("metadata/create", &args)["error"].is_object());
            profile.assert_files(&stand.0, None);
            client.finish();
            continue;
        }
        let current = [single, all].map(|value| schema_payload(value, &args));
        if let Some(previous) = &schemas {
            assert_eq!(previous, &current);
        } else {
            schemas = Some(current);
        }
        let plan = client.request("metadata/previewCreate", &args);
        let expected = profile.expected_output(&stand.0, &plan);
        let mut collision = args.clone();
        collision["request"]["name"] = json!("ProbeKey");
        assert_eq!(
            client.response("metadata/previewCreate", &collision)["error"]["data"]["kind"],
            "creation_collision"
        );
        if profile.target == TARGET && lang == "ru" {
            check_namespaces(profile, &mut client, &stand.0, &args, &plan);
        }
        args["prepared"] = plan["prepared"].clone();
        args["prepared"]["referenceSnapshots"][profile.target] = json!("wrong");
        assert_eq!(
            client.response("metadata/create", &args)["error"]["data"]["kind"],
            "property_conflict"
        );
        args["prepared"] = plan["prepared"].clone();
        let target = stand.0.join(profile.target_file);
        let original = fs::read_to_string(&target).unwrap();
        let modified = format!("{original}<!-- stale -->");
        fs::write(&target, &modified).unwrap();
        assert_eq!(
            client.response("metadata/create", &args)["error"]["data"]["kind"],
            "property_conflict"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), modified);
        fs::write(target, original).unwrap();
        profile.assert_files(&stand.0, None);
        let created = client.request("metadata/create", &args);
        assert_eq!(created["uuid"], plan["prepared"]["identity"]["uuid"]);
        profile.assert_files(&stand.0, Some(&expected));
        args["generation"] = created["generation"].clone();
        assert_eq!(
            client.response("metadata/create", &args)["error"]["data"]["kind"],
            "property_conflict"
        );
        for name in ["ProbeKey", "SliceKey"] {
            let mut edit = json!({"sessionId":created["sessionId"],"projectId":created["projectId"],
                "generation":created["generation"],"objectId":format!("{owner}/dimension:{name}")});
            let editing = client.request("metadata/propertyEditing", &edit);
            for field in [
                "Type",
                "UseInTotals",
                "DenyIncompleteValues",
                "FillChecking",
                "Indexing",
            ] {
                assert!(
                    !editing["fields"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|f| f["path"][0]["key"]["name"] == field)
                );
                edit["snapshot"] = editing["snapshot"].clone();
                edit["path"] = json!([{"key":{"namespace":"http://v8.1c.ru/8.3/MDClasses","name":field},"occurrence":0}]);
                edit["change"] = if field == "Type" {
                    json!({"kind":"types","keys":[{"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"}]})
                } else {
                    json!({"kind":"text","value":"false"})
                };
                assert!(client.response("metadata/updateProperty", &edit)["error"].is_object());
            }
        }
        profile.assert_files(&stand.0, Some(&expected));
        client.finish();
    }
}

// Check the live context separately before comparing schema payloads across locales.
fn schema_payload(mut result: Value, args: &Value) -> Value {
    for key in ["sessionId", "projectId", "generation"] {
        assert_eq!(result[key], args[key]);
        result.as_object_mut().unwrap().remove(key);
    }
    let sequence = result.as_object_mut().unwrap().remove("eventSequence");
    assert!(sequence.is_some());
    result
}

fn check_namespaces(
    profile: &Profile,
    client: &mut Client,
    root: &std::path::Path,
    args: &serde_json::Value,
    plan: &serde_json::Value,
) {
    sample::invalid_namespaces(profile, root, plan, |forged, kind| {
        let mut selector = args.clone();
        selector.as_object_mut().unwrap().remove("request");
        selector["kind"] = json!("dimension");
        let single = client.request("metadata/creationSchema", &selector);
        selector.as_object_mut().unwrap().remove("kind");
        selector["allKinds"] = json!(true);
        let all = client.request("metadata/creationSchema", &selector);
        sample::assert_blocked(&single, &all);
        assert_eq!(all["availableKinds"], json!(["resource"]));
        let mut invalid = args.clone();
        invalid["request"] = profile.request(&single["snapshot"])["request"].clone();
        let error = client.response("metadata/previewCreate", &invalid);
        assert_eq!(error["error"]["data"]["kind"], kind);
        for result in [plan, forged] {
            invalid["request"] = result["prepared"]["request"].clone();
            invalid["prepared"] = result["prepared"].clone();
            let refusal = client.response("metadata/create", &invalid);
            assert_eq!(refusal["error"]["data"]["kind"], kind);
        }
    });
}
