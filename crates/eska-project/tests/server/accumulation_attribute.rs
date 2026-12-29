use super::{Client, Value, fs, json, support};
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
    for profile in [&PROFILES[0], &PROFILES[3]] {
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
}

#[test]
fn accumulation_attribute_rpc_keeps_legacy_choices_and_refuses_newer_plans() {
    let date = &PROFILES[3];
    let boolean = &PROFILES[4];
    let number = &PROFILES[5];
    for minor in 132..=137 {
        let stand = support::TestDir::new();
        let supported = if minor == 137 { boolean } else { date };
        supported.populate(&stand.0);
        let (mut client, mut args) = open(&stand, "ru", true, minor);
        let single = legacy_scalar_schema(&mut client, args.clone(), date.owner, minor);
        let (mut current, mut input) = open(&stand, "en", true, 138);
        for profile in [number, boolean] {
            if minor == 137 && profile.is_boolean() {
                continue;
            }
            input["request"] = profile.request(&single["snapshot"])["request"].take();
            let plan = current.request("metadata/previewCreate", &input);
            for (method, key, value) in [
                ("metadata/previewCreate", "request", &input["request"]),
                ("metadata/create", "prepared", &plan["prepared"]),
            ] {
                let mut rejected = args.clone();
                rejected[key] = value.clone();
                let reply = client.response(method, &rejected);
                assert_eq!(reply["error"]["data"]["kind"], "creation_invalid");
                assert_eq!(
                    reply["error"]["data"]["details"],
                    json!({"field":"types","reason":"unsupported_type"})
                );
                supported.assert_files(&stand.0, None);
            }
        }
        current.finish();
        args["request"] = supported.request(&single["snapshot"])["request"].take();
        let preview = client.request("metadata/previewCreate", &args);
        let expected = supported.expected_output(&stand.0, &preview);
        args["prepared"] = preview["prepared"].clone();
        let created = client.request("metadata/create", &args);
        assert_eq!(created["uuid"], preview["prepared"]["identity"]["uuid"]);
        supported.assert_files(&stand.0, Some(&expected));
        client.finish();
    }
}

fn legacy_scalar_schema(client: &mut Client, mut args: Value, owner: &str, minor: u32) -> Value {
    args["owner"] = json!(owner);
    let default = client.request("metadata/creationSchema", &args);
    assert_eq!(default["kinds"], json!(["resource"]));
    args["kind"] = json!("attribute");
    let single = client.request("metadata/creationSchema", &args);
    assert_eq!(single["snapshot"], default["snapshot"]);
    assert_eq!(single["writable"], true);
    let choices = &single["capabilities"]["primitiveTypes"];
    assert_eq!(
        choices.as_array().unwrap().len(),
        if minor == 137 { 2 } else { 1 }
    );
    let no_number = |caps: &Value| {
        assert!(caps.get("numberQualifiers").is_none());
        assert_eq!(caps["allowedSign"], json!([]));
        assert_eq!(caps["limits"], json!({"nameUtf16Max":80}));
        for key in ["digits", "fractionDigits", "nonNegative"] {
            assert!(caps["fieldCaptions"].get(key).is_none());
        }
    };
    no_number(&single["capabilities"]);
    assert_eq!(
        choices[0]["default"],
        json!({"kind":"date","fractions":"date"})
    );
    let add = &single["requestSchemas"]["add"];
    let item = &add["properties"]["request"]["properties"]["types"]["items"];
    let date = json!({
        "type":"object","additionalProperties":false,"required":["kind","fractions"],
        "properties":{"kind":{"const":"date"},"fractions":{"const":"date"}}
    });
    if minor == 137 {
        assert_eq!(choices[1]["default"], json!({"kind":"boolean"}));
        assert_eq!(
            item,
            &json!({"oneOf":[date, {
                "type":"object","additionalProperties":false,"required":["kind"],
                "properties":{"kind":{"const":"boolean"}}
            }]})
        );
    } else {
        assert_eq!(item, &date);
    }
    args.as_object_mut().unwrap().remove("kind");
    args["allKinds"] = json!(true);
    if minor >= 135 {
        let all = client.request("metadata/creationSchema", &args);
        assert_eq!(all["requestSchemas"]["addAttribute"], *add);
        let option = &all["kindOptions"][2];
        assert_eq!(option["value"], "attribute");
        assert_eq!(
            option["requestSchemaPointer"],
            "/result/requestSchemas/addAttribute"
        );
        let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
        no_number(&all["typeSets"][index]["capabilities"]);
        assert_eq!(
            all["typeSets"][index]["capabilities"]["primitiveTypes"],
            *choices
        );
    } else {
        assert_eq!(
            client.response("metadata/creationSchema", &args)["error"]["code"],
            -32602
        );
    }
    single
}

#[test]
fn accumulation_attribute_rpc_offers_verified_types_and_requires_write_opt_in() {
    for profile in &PROFILES {
        let mut schemas = None;
        for (locale, write) in [("en", false), ("ru", true), ("en", true)] {
            let stand = support::TestDir::new();
            profile.populate(&stand.0);
            let minor = if profile.is_primitive() { 138 } else { 135 };
            let (mut client, context) = open(&stand, locale, write, minor);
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
            sample::without_enum(profile, &stand.0, || {
                let schema = client.request("metadata/creationSchema", &selector);
                assert!(
                    schema["availableKinds"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("attribute"))
                );
                let preview = client.request("metadata/previewCreate", &args);
                assert_eq!(
                    preview["prepared"]["referenceSnapshots"],
                    plan["prepared"]["referenceSnapshots"]
                );
            });
            reject_invalid_types(&mut client, profile, &stand, &args);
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
            if profile.is_primitive() {
                selector["generation"] = created["generation"].clone();
                let schema = client.request("metadata/creationSchema", &selector);
                assert!(
                    !schema["availableKinds"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("attribute"))
                );
                assert!(schema["requestSchemas"].get("addAttribute").is_none());
            }
            assert_eq!(
                client.response("metadata/create", &args)["error"]["data"]["kind"],
                "property_conflict"
            );
            profile.assert_files(&stand.0, Some(&expected));
            client.finish();
        }
    }
}

fn reject_invalid_types(
    client: &mut Client,
    profile: &sample::Profile,
    stand: &support::TestDir,
    args: &Value,
) {
    for types in profile.invalid_types() {
        let mut invalid = args.clone();
        invalid["request"]["types"] = types;
        let refusal = client.response("metadata/previewCreate", &invalid);
        if sample::invalid_wire_types(&invalid["request"]["types"]) {
            assert_eq!(refusal["error"]["code"], -32602);
        } else {
            assert_eq!(refusal["error"]["data"]["kind"], "creation_invalid");
        }
        profile.assert_files(&stand.0, None);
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

fn refresh_root(client: &mut Client, target: &mut Value) -> Value {
    let refresh = client.request(
        "metadata/refresh",
        &json!({
            "sessionId":target["sessionId"], "projectId":target["projectId"],
            "generation":target["generation"],
            "node":{"kind":"object","objectId":"configuration:F_DimensionControl"}
        }),
    );
    assert_ne!(refresh["generation"], target["generation"]);
    target["generation"] = refresh["generation"].clone();
    refresh
}

fn property<'a>(sheet: &'a Value, key: &str) -> &'a Value {
    sheet["properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"]["name"] == key)
        .unwrap_or_else(|| panic!("missing {key}"))
}

#[test]
fn lazy_properties_after_refresh_of_created_attribute() {
    check_created_properties("attribute", "ProbeState", 25);
}

#[test]
fn lazy_properties_after_refresh_of_created_dimension() {
    check_created_properties("dimension", "SliceKey", 27);
}

fn check_created_properties(kind: &str, name: &str, count: usize) {
    let profile = &PROFILES[0];
    let stand = support::TestDir::new();
    profile.populate(&stand.0);
    let path = stand.0.join(profile.register);
    let original = fs::read_to_string(&path).unwrap();
    let (mut client, mut target) = open(&stand, "en", true, 135);
    let mut args = target.clone();
    args["request"] = json!({
        "owner":profile.owner, "snapshot":snapshot(&original), "kind":kind, "name":name,
        "types":[{"kind":"reference","object":sample::ENUM}]
    });
    let preview = client.request("metadata/previewCreate", &args);
    args["prepared"] = preview["prepared"].clone();
    let created = client.request("metadata/create", &args);
    let current = fs::read_to_string(&path).unwrap();
    assert_eq!(created["uuid"], preview["prepared"]["identity"]["uuid"]);
    assert_eq!(created["snapshot"], snapshot(&current));
    assert_eq!(
        created["objectId"],
        format!("{}/{kind}:{name}", profile.owner)
    );
    target["objectId"] = created["objectId"].clone();
    target["generation"] = created["generation"].clone();
    let before = client.request("metadata/properties", &target);
    let stale = target.clone();

    // The first request must work without children, support, reveal or propertyEditing.
    let refresh = refresh_root(&mut client, &mut target);
    let sheet = client.request("metadata/properties", &target);
    for key in ["sessionId", "projectId", "generation", "eventSequence"] {
        assert_eq!(sheet[key], refresh[key]);
    }
    assert_eq!(sheet["properties"], before["properties"]);
    assert_eq!(sheet["properties"].as_array().unwrap().len(), count);
    assert_eq!(property(&sheet, "Name")["value"]["text"], name);
    let reference = &property(&sheet, "Type")["presentation"]["items"][0];
    assert_eq!(reference["status"], "resolved");
    assert_eq!(reference["target"], sample::ENUM);
    assert_eq!(
        client.response("metadata/properties", &stale)["error"]["data"]["kind"],
        "stale_generation"
    );
    let object = client.request("metadata/get", &target);
    assert_eq!(object["object"]["uuid"], created["uuid"]);
    let editing = client.request("metadata/propertyEditing", &target);
    assert_eq!(editing["snapshot"], created["snapshot"]);
    profile.assert_files(&stand.0, Some(&current));

    // Restore the original, valid owner with its other fields but without the new one.
    fs::write(&path, original).unwrap();
    refresh_root(&mut client, &mut target);
    let missing = client.response("metadata/properties", &target);
    assert_eq!(missing["error"]["data"]["kind"], "unknown_object");
    assert_eq!(
        missing["error"]["data"]["details"]["objectId"],
        target["objectId"]
    );
    profile.assert_files(&stand.0, None);
    client.finish();
}

#[test]
fn lazy_properties_follow_external_changes_and_distinguish_source_errors() {
    let profile = &PROFILES[0];
    let stand = support::TestDir::new();
    profile.populate(&stand.0);
    let path = stand.0.join(profile.register);
    let (mut client, mut target) = open(&stand, "ru", false, 135);
    let mut owner = target.clone();
    owner["node"] = json!({"kind":"object","objectId":profile.owner});
    client.request("metadata/children", &owner);
    target["objectId"] = json!(format!("{}/attribute:PriorState", profile.owner));
    let before = client.request("metadata/properties", &target);
    assert_eq!(property(&before, "Comment")["value"]["text"], "");
    let mut xml = fs::read_to_string(&path).unwrap();
    let range = attribute_range(&xml, "PriorState");
    let changed = xml[range.clone()].replace("<Comment/>", "<Comment>External</Comment>");
    xml.replace_range(range, &changed);
    fs::write(&path, &xml).unwrap();
    assert_eq!(
        client.response("metadata/properties", &target)["error"]["data"]["kind"],
        "source_changed"
    );
    refresh_root(&mut client, &mut target);
    let sheet = client.request("metadata/properties", &target);
    assert_eq!(property(&sheet, "Comment")["value"]["text"], "External");
    let editing = client.request("metadata/propertyEditing", &target);
    assert_eq!(editing["snapshot"], snapshot(&xml));
    profile.assert_files(&stand.0, Some(&xml));

    fs::write(&path, "<broken>").unwrap();
    refresh_root(&mut client, &mut target);
    let broken = client.response("metadata/properties", &target);
    assert_eq!(broken["error"]["data"]["kind"], "xml_invalid");
    assert_eq!(broken["error"]["data"]["details"]["reason"], "malformed");
    profile.assert_files(&stand.0, Some("<broken>"));
    fs::remove_file(&path).unwrap();
    refresh_root(&mut client, &mut target);
    let missing = client.response("metadata/properties", &target);
    assert_eq!(missing["error"]["data"]["kind"], "source_missing");
    assert!(!path.exists());
    client.finish();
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
fn accumulation_attribute_rpc_preserves_type_and_edits_flags_and_comment() {
    for (profile, name) in [
        (&PROFILES[0], "ProbeState"),
        (&PROFILES[0], "PriorState"),
        (&PROFILES[1], "ProbeState"),
        (&PROFILES[2], "ProbeState"),
        (&PROFILES[2], "PriorState"),
        (&PROFILES[3], "ProbeDate"),
        (&PROFILES[3], "PriorDate"),
        (&PROFILES[4], "ProbeBoolean"),
        (&PROFILES[4], "PriorDate"),
        (&PROFILES[5], "ProbeNumber"),
        (&PROFILES[5], "PriorDate"),
    ] {
        let original = profile.native_output(profile.native_uuid);
        assert!(original[attribute_range(&original, name)].contains(
            if profile.is_number() && name == "ProbeNumber" {
                "<v8:Type>xs:decimal</v8:Type>"
            } else if profile.is_boolean() && name == "ProbeBoolean" {
                "<v8:Type>xs:boolean</v8:Type>"
            } else if profile.is_primitive() {
                "<v8:DateFractions>Date</v8:DateFractions>"
            } else {
                ENUM_TYPE
            }
        ));
        check_attribute_edits(profile, name, &original, "ru", false);
    }
}

#[test]
fn accumulation_attribute_rpc_edits_existing_synonym_and_flags() {
    let synonym = concat!(
        "<Synonym><v8:item><v8:lang>ru</v8:lang>",
        "<v8:content>Прежнее состояние</v8:content></v8:item></Synonym>"
    );
    let profile = &PROFILES[0];
    let name = "PriorState";
    let mut original = profile.native_output(profile.native_uuid);
    let range = attribute_range(&original, name);
    assert_eq!(original[range.clone()].matches("<Synonym/>").count(), 1);
    let localized = original[range.clone()].replace("<Synonym/>", synonym);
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

    let profile = &PROFILES[5];
    let mut original = profile.native_output(profile.native_uuid);
    let range = attribute_range(&original, profile.name());
    let localized = original[range.clone()].replace("<Synonym/>", synonym);
    original.replace_range(range, &localized);
    check_attribute_edits(profile, profile.name(), &original, "en", true);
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
    if attribute.contains("<v8:DateQualifiers>") {
        forbidden.push((
            json!([
                step(MD, "Type"),
                step(CORE, "DateQualifiers"),
                step(CORE, "DateFractions")
            ]),
            json!({"kind":"text","value":"Time"}),
        ));
    }
    if attribute.contains("<v8:NumberQualifiers>") {
        for (key, value) in [
            ("Digits", "16"),
            ("FractionDigits", "3"),
            ("AllowedSign", "Nonnegative"),
        ] {
            forbidden.push((
                json!([
                    step(MD, "Type"),
                    step(CORE, "NumberQualifiers"),
                    step(CORE, key)
                ]),
                json!({"kind":"text","value":value}),
            ));
        }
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
    let minor = if profile.is_number() { 138 } else { 135 };
    let (mut client, mut target) = open(&stand, locale, true, minor);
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
