use super::{Client, Value, json, support};
#[path = "../../../../tests/fixtures/accumulation-attribute/mod.rs"]
mod sample;
use eska_project_core::project::metadata_edit::snapshot;
use sample::PROFILES;

fn open(stand: &support::TestDir, locale: &str, write: bool, minor: u32) -> (Client, Value) {
    let mut client = Client::new(&stand.0, locale);
    client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":minor},
            "client":{"name":"accumulation-attribute","version":"1"},
            "allowPropertyEdits":write
        }),
    );
    let session = client.request(
        "workspace/open",
        &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},
            "selection":{"kind":"current"},"diskCache":false
        }),
    );
    let project = &session["projects"][0];
    let context = json!({
        "sessionId":session["sessionId"],"projectId":project["projectId"],
        "generation":project["generation"]
    });
    (client, context)
}

#[test]
fn accumulation_attribute_rpc_requires_register_attribute_negotiation() {
    let profile = &PROFILES[0];
    let stand = support::TestDir::new();
    profile.populate(&stand.0);
    for minor in [131, 132] {
        let (mut client, mut args) = open(&stand, "ru", true, minor);
        args["owner"] = json!(profile.owner);
        let legacy = client.request("metadata/creationSchema", &args);
        assert_eq!(legacy["kinds"], json!(["resource"]));
        args["kind"] = json!("attribute");
        args["request"] = profile.request(&legacy["snapshot"])["request"].clone();
        if minor == 131 {
            args["prepared"] = json!({"request":args["request"]});
            for method in [
                "metadata/creationSchema",
                "metadata/previewCreate",
                "metadata/create",
            ] {
                assert_eq!(client.response(method, &args)["error"]["code"], -32602);
            }
        } else {
            let schema = client.request("metadata/creationSchema", &args);
            assert_eq!(schema["kinds"], json!(["attribute"]));
            let preview = client.request("metadata/previewCreate", &args);
            profile.expected_output(&stand.0, &preview);
        }
        profile.assert_files(&stand.0, None);
        client.finish();
    }
}

#[test]
fn accumulation_attribute_rpc_preserves_old_wire_version_and_requires_write_opt_in() {
    for profile in &PROFILES {
        let mut schemas = None;
        for (locale, write) in [("en", false), ("ru", true), ("en", true)] {
            let stand = support::TestDir::new();
            profile.populate(&stand.0);
            let (mut client, context) = open(&stand, locale, write, 135);
            let mut selector = context.clone();
            selector["owner"] = json!(profile.owner);
            selector["kind"] = json!("attribute");
            let single = client.request("metadata/creationSchema", &selector);
            selector.as_object_mut().unwrap().remove("kind");
            selector["allKinds"] = json!(true);
            let all = client.request("metadata/creationSchema", &selector);
            profile.assert_schema(&single, &all, write);
            let mut args = context.clone();
            args["request"] = profile.request(&single["snapshot"])["request"].clone();
            if !write {
                for row in all["kindOptions"].as_array().unwrap() {
                    assert!(row.get("requestSchemaPointer").is_none());
                }
                let preview = client.request("metadata/previewCreate", &args);
                profile.expected_output(&stand.0, &preview);
                args["prepared"] = preview["prepared"].clone();
                assert!(client.response("metadata/create", &args)["error"].is_object());
                profile.assert_files(&stand.0, None);
                client.finish();
                continue;
            }
            let current = [single, all].map(|schema| payload(schema, &context));
            if let Some(previous) = &schemas {
                assert_eq!(previous, &current);
            } else {
                schemas = Some(current);
            }
            let plan = client.request("metadata/previewCreate", &args);
            let expected = profile.expected_output(&stand.0, &plan);
            for types in sample::invalid_types() {
                let mut invalid = args.clone();
                invalid["request"]["types"] = types;
                let refusal = client.response("metadata/previewCreate", &invalid);
                if invalid["request"]["types"][0]["kind"] == "typeSet" {
                    assert_eq!(refusal["error"]["code"], -32602);
                } else {
                    assert_eq!(refusal["error"]["data"]["kind"], "creation_invalid");
                }
                profile.assert_files(&stand.0, None);
            }
            args["prepared"] = plan["prepared"].clone();
            sample::single_value_enum(profile, &stand.0, || {
                let schema = client.request("metadata/creationSchema", &selector);
                assert_eq!(schema["availableKinds"], json!(["resource", "dimension"]));
                let refusal = client.response("metadata/create", &args);
                assert_eq!(
                    refusal["error"]["data"]["details"]["reason"],
                    "accumulation_attribute_reference"
                );
            });
            sample::stale_sources(profile, &stand.0, || {
                let refusal = client.response("metadata/create", &args);
                assert_eq!(refusal["error"]["data"]["kind"], "property_conflict");
            });
            sample::forged_plans(profile, &plan, |forged| {
                // RPC accepts PreparedCreate; the outer edit ranges belong to CLI/Tools.
                if forged["prepared"] == plan["prepared"] {
                    return;
                }
                let mut invalid = args.clone();
                invalid["prepared"] = forged["prepared"].clone();
                let refusal = client.response("metadata/create", &invalid);
                assert!(refusal["error"].is_object());
                sample::assert_collision_error(forged, &refusal["error"]["data"]);
                profile.assert_files(&stand.0, None);
            });
            let created = client.request("metadata/create", &args);
            assert_eq!(created["uuid"], plan["prepared"]["identity"]["uuid"]);
            profile.assert_files(&stand.0, Some(&expected));
            args["generation"] = created["generation"].clone();
            assert_eq!(
                client.response("metadata/create", &args)["error"]["data"]["kind"],
                "property_conflict"
            );
            profile.assert_files(&stand.0, Some(&expected));
            client.finish();
        }
    }
}

fn payload(mut schema: Value, context: &Value) -> Value {
    for key in ["sessionId", "projectId", "generation"] {
        assert_eq!(schema[key], context[key]);
        schema.as_object_mut().unwrap().remove(key);
    }
    assert!(
        schema
            .as_object_mut()
            .unwrap()
            .remove("eventSequence")
            .is_some()
    );
    schema
}

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const CORE: &str = "http://v8.1c.ru/8.1/data/core";
const ENUM_TYPE: &str = "<v8:Type>cfg:EnumRef.СостоянияПроверки</v8:Type>";

fn step(namespace: &str, name: &str) -> Value {
    json!({"key":{"namespace":namespace,"name":name},"occurrence":0})
}

fn field<'a>(editing: &'a Value, path: &Value) -> &'a Value {
    let mut matches = editing["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| &f["path"] == path);
    let found = matches.next().unwrap_or_else(|| panic!("missing {path}"));
    assert!(matches.next().is_none(), "duplicate {path}");
    found
}

// A sibling attribute or dimension can contain the very same XML.
fn attribute_range(xml: &str, name: &str) -> std::ops::Range<usize> {
    let marker = format!("<Name>{name}</Name>");
    assert_eq!(xml.matches(&marker).count(), 1);
    let start = xml.find(&marker).unwrap();
    let end = start + xml[start..].find("</Attribute>").unwrap();
    start..end
}

#[test]
fn accumulation_attribute_rpc_preserves_enum_type_and_edits_flags_and_comment() {
    for (profile, name) in [
        (&PROFILES[0], "ProbeState"),
        (&PROFILES[0], "PriorState"),
        (&PROFILES[1], "ProbeState"),
        (&PROFILES[2], "ProbeState"),
        (&PROFILES[2], "PriorState"),
    ] {
        let original = profile.native_output(profile.native_uuid);
        assert!(original[attribute_range(&original, name)].contains(ENUM_TYPE));
        check_attribute_edits(profile, name, &original, "ru", false);
    }
}

#[test]
fn accumulation_attribute_rpc_edits_existing_synonym_and_flags_on_string_and_enum() {
    let profile = &PROFILES[0];
    let name = "PriorState";
    let mut original = profile.native_output(profile.native_uuid);
    let range = attribute_range(&original, name);
    assert_eq!(original[range.clone()].matches("<Synonym/>").count(), 1);
    let localized = original[range.clone()].replace(
        "<Synonym/>",
        concat!(
            "<Synonym><v8:item><v8:lang>ru</v8:lang>",
            "<v8:content>Прежнее состояние</v8:content></v8:item></Synonym>"
        ),
    );
    assert!(localized.contains(ENUM_TYPE));
    assert!(localized.contains("<Synonym>"));
    original.replace_range(range, &localized);
    check_attribute_edits(profile, name, &original, "en", true);

    let string = localized.replace(
        ENUM_TYPE,
        concat!(
            "<v8:Type>xs:string</v8:Type><v8:StringQualifiers>",
            "<v8:Length>30</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength>",
            "</v8:StringQualifiers>"
        ),
    );
    assert!(string.contains("<v8:Type>xs:string</v8:Type>"));
    original.replace_range(attribute_range(&original, name), &string);
    check_attribute_edits(profile, name, &original, "ru", true);
}

fn assert_attribute_schema(editing: &Value) {
    assert_eq!(editing["typeLists"], false);
    let fields = editing["fields"].as_array().unwrap();
    let read_only = editing["readOnlyProperties"].as_array().unwrap();
    assert!(read_only.iter().any(|p| p["key"]["name"] == "Type"));
    assert!(!fields.iter().any(|f| f["path"][0]["key"]["name"] == "Type"));
    for (key, values) in [
        (
            "Indexing",
            json!(["DontIndex", "Index", "IndexWithAdditionalOrder"]),
        ),
        ("FillChecking", json!(["DontCheck", "ShowError"])),
    ] {
        assert!(!read_only.iter().any(|p| p["key"]["name"] == key));
        let flag = field(editing, &json!([step(MD, key)]));
        assert_eq!(
            flag["schema"],
            json!({"kind":"enum","domain":key,"values":values})
        );
    }
}

fn forbidden_type_edits(attribute: &str) -> Vec<(Value, Value)> {
    let boolean = json!({"namespace":"http://www.w3.org/2001/XMLSchema","name":"boolean"});
    let mut forbidden = vec![
        (
            json!([step(MD, "Type")]),
            json!({"kind":"types","keys":[boolean]}),
        ),
        (
            json!([step(MD, "Type"), step(CORE, "Type")]),
            json!({"kind":"dataType","key":boolean}),
        ),
    ];
    if attribute.contains("<v8:Type>xs:string</v8:Type>") {
        forbidden.push((
            json!([
                step(MD, "Type"),
                step(CORE, "StringQualifiers"),
                step(CORE, "Length")
            ]),
            json!({"kind":"text","value":"10"}),
        ));
    }
    forbidden
}

fn check_attribute_edits(
    profile: &sample::Profile,
    name: &str,
    original: &str,
    locale: &str,
    with_synonym: bool,
) {
    let stand = support::TestDir::new();
    profile.populate(&stand.0);
    std::fs::write(stand.0.join(profile.register), original).unwrap();
    let (mut client, mut target) = open(&stand, locale, true, 135);
    target["objectId"] = json!(format!("{}/attribute:{name}", profile.owner));
    let editing = client.request("metadata/propertyEditing", &target);
    assert_eq!(editing["writable"], true);
    assert_eq!(editing["snapshot"], snapshot(original));
    assert_eq!(editing["undo"], false);
    assert_eq!(editing["redo"], false);
    assert_attribute_schema(&editing);

    let range = attribute_range(original, name);
    let attribute = &original[range.clone()];
    for (path, change) in forbidden_type_edits(attribute) {
        let mut edit = target.clone();
        edit["path"] = path;
        let choices = client.response("metadata/propertyTypeChoices", &edit);
        assert_eq!(choices["error"]["data"]["kind"], "property_unsupported");
        profile.assert_files(&stand.0, Some(original));
        edit["snapshot"] = editing["snapshot"].clone();
        edit["change"] = change;
        for method in ["metadata/previewProperty", "metadata/updateProperty"] {
            let reply = client.response(method, &edit);
            assert_eq!(
                reply["error"]["data"]["kind"], "property_unsupported",
                "{method} {edit}: {reply}"
            );
            profile.assert_files(&stand.0, Some(original));
        }
    }
    let unchanged = client.request("metadata/propertyEditing", &target);
    assert_eq!(unchanged["undo"], false);
    assert_eq!(unchanged["redo"], false);
    assert_eq!(unchanged["snapshot"], editing["snapshot"]);

    let mut edits = vec![
        ("Indexing", "DontIndex", "Index"),
        ("Indexing", "DontIndex", "IndexWithAdditionalOrder"),
        ("FillChecking", "DontCheck", "ShowError"),
        ("Comment", "", "UndoProbe"),
    ];
    if with_synonym {
        edits.push(("Synonym", "Прежнее состояние", "Состояние до записи"));
    }
    for (key, before, after) in edits {
        let (path, from, to) = match key {
            "Synonym" => (
                json!([step(MD, key), step(CORE, "item"), step(CORE, "content")]),
                before.to_owned(),
                after.to_owned(),
            ),
            "Comment" => (
                json!([step(MD, key)]),
                "<Comment/>".to_owned(),
                format!("<Comment>{after}</Comment>"),
            ),
            _ => (
                json!([step(MD, key)]),
                format!("<{key}>{before}</{key}>"),
                format!("<{key}>{after}</{key}>"),
            ),
        };
        let scalar = field(&editing, &path);
        assert_eq!(scalar["value"], before);
        if key == "Synonym" {
            assert_eq!(scalar["language"], "ru");
        }
        assert_eq!(attribute.matches(&from).count(), 1);
        let mut changed = original.to_owned();
        changed.replace_range(range.clone(), &attribute.replace(&from, &to));
        let mut edit = target.clone();
        edit["snapshot"] = editing["snapshot"].clone();
        edit["path"] = path;
        edit["change"] = json!({"kind":"text","value":after});
        check_property_history(
            &mut client,
            &mut target,
            &edit,
            profile,
            &stand,
            original,
            &changed,
        );
    }
    client.finish();
}

fn check_property_history(
    client: &mut Client,
    target: &mut Value,
    edit: &Value,
    profile: &sample::Profile,
    stand: &support::TestDir,
    original: &str,
    changed: &str,
) {
    let current = client.request("metadata/propertyEditing", target);
    assert_eq!(current["undo"], false);
    assert_eq!(current["snapshot"], edit["snapshot"]);
    let preview = client.request("metadata/previewProperty", edit);
    assert_eq!(preview["valid"], true);
    assert_eq!(preview["changed"], true);
    assert_eq!(preview["snapshot"], edit["snapshot"]);
    assert_eq!(preview["files"].as_array().unwrap().len(), 1);
    assert_eq!(preview["files"][0]["objectId"], target["objectId"]);
    assert_eq!(preview["files"][0]["changes"], preview["changes"]);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    let change = &preview["changes"][0];
    let offset = |key: &str| usize::try_from(change["range"][key].as_u64().unwrap()).unwrap();
    let mut planned = original.to_owned();
    planned.replace_range(
        offset("start")..offset("end"),
        change["replacement"].as_str().unwrap(),
    );
    assert_eq!(planned, changed);
    profile.assert_files(&stand.0, Some(original));
    let unchanged = client.request("metadata/propertyEditing", target);
    for key in ["generation", "snapshot", "undo", "redo"] {
        assert_eq!(unchanged[key], current[key], "{key}");
    }

    let mut update = client.request("metadata/updateProperty", edit);
    for (action, expected) in [
        ("write", changed),
        ("undo", original),
        ("redo", changed),
        ("undo", original),
    ] {
        if action != "write" {
            let mut replay = target.clone();
            replay["snapshot"] = update["editing"]["snapshot"].clone();
            replay["direction"] = json!(action);
            update = client.request("metadata/undoProperty", &replay);
        }
        assert_ne!(update["generation"], target["generation"]);
        target["generation"] = update["generation"].clone();
        let state = &update["editing"];
        assert_eq!(state["snapshot"], snapshot(expected));
        assert_eq!(state["undo"], action != "undo");
        assert_eq!(state["redo"], action == "undo");
        let expected_value = if action == "undo" {
            &field(&current, &edit["path"])["value"]
        } else {
            &edit["change"]["value"]
        };
        assert_eq!(&field(state, &edit["path"])["value"], expected_value);
        profile.assert_files(&stand.0, Some(expected));
    }
}
