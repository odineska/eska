use super::{Value, call, json, support, workflow};
#[path = "../fixtures/accumulation-attribute/mod.rs"]
mod sample;
use sample::PROFILES;

fn linked_schema<'a>(all: &'a Value, kind: &str) -> Option<&'a Value> {
    let result = &all["result"];
    let option = result["kindOptions"]
        .as_array()?
        .iter()
        .find(|row| row["value"] == kind && row["writable"] == true)?;
    let pointer = option["requestSchemaPointer"].as_str()?;
    let schema = all.pointer(pointer)?;
    let fields = &schema["properties"]["request"]["properties"];
    let index = usize::try_from(option["typeSet"].as_u64()?).ok()?;
    let ids = result["typeSets"].get(index)?["referenceIds"].as_array()?;
    let items = &fields["types"]["items"];
    let item = &items["properties"];
    (schema["properties"]["schemaVersion"]["const"] == 1
        && fields["kind"]["const"] == kind
        && fields["owner"]["const"] == result["owner"].as_str()?
        && fields["snapshot"]["const"] == result["snapshot"].as_str()?
        && ((item["kind"]["const"] == "reference"
            && item["object"]["enum"]
                .as_array()
                .is_some_and(|values| values == ids))
            || (items["oneOf"].as_array().is_some_and(|choices| {
                choices.len() == 3
                    && choices[0]["properties"]["kind"]["const"] == "date"
                    && choices[0]["properties"]["fractions"]["const"] == "date"
                    && choices[1]["properties"]["kind"]["const"] == "boolean"
                    && choices[2]["properties"]["kind"]["const"] == "number"
            }) && ids.is_empty())))
    .then_some(schema)
}

#[test]
fn one_register_discovery_builds_attribute_preview_in_either_locale() {
    let run = |profile: &sample::Profile, lang: &str| {
        let stand = support::TestDir::new();
        profile.populate(&stand.0);
        let all = call(
            &stand.0,
            &["call", "metadata.create_schema", "--lang", lang],
            Some(&json!({"owner":profile.owner,"allKinds":true})),
            true,
        );
        assert_eq!(all["result"]["owner"], profile.owner);
        let schema = linked_schema(&all, "attribute").unwrap();
        let properties = &schema["properties"];
        let fields = &properties["request"]["properties"];
        let items = &fields["types"]["items"];
        let item = if profile.is_primitive() {
            let index = if profile.is_number() {
                2
            } else {
                usize::from(profile.is_boolean())
            };
            &items["oneOf"][index]["properties"]
        } else {
            &items["properties"]
        };
        let member = if profile.is_primitive() {
            Value::Object(
                item.as_object()
                    .unwrap()
                    .iter()
                    .map(|(key, value)| (key.clone(), value["const"].clone()))
                    .collect(),
            )
        } else {
            assert_eq!(item["object"]["enum"], json!([sample::ENUM]));
            json!({"kind":item["kind"]["const"],"object":item["object"]["enum"][0]})
        };
        let args = json!({"request":{
            "schemaVersion":properties["schemaVersion"]["const"],
            "request":{"owner":fields["owner"]["const"],"snapshot":fields["snapshot"]["const"],
                "kind":fields["kind"]["const"],"name":profile.name(),"types":[member]}
        }});
        let preview = call(
            &stand.0,
            &["call", "metadata.add_preview", "--lang", lang],
            Some(&args),
            true,
        );
        profile.expected_output(&stand.0, &preview["result"]);
        let dimension = linked_schema(&all, "dimension").unwrap();
        let fields = &dimension["properties"]["request"]["properties"];
        assert_eq!(
            fields["types"]["items"]["properties"]["object"]["enum"],
            json!(["catalog:F_Slices", sample::ENUM])
        );
        for row in all["result"]["kindOptions"].as_array().unwrap() {
            let pointer = row.get("requestSchemaPointer");
            match row["value"].as_str().unwrap() {
                "attribute" => assert_eq!(pointer.unwrap(), "/result/requestSchemas/addAttribute"),
                "dimension" => assert_eq!(pointer.unwrap(), "/result/requestSchemas/add"),
                _ => assert!(pointer.is_none()),
            }
        }
        all
    };
    for profile in [&PROFILES[1], &PROFILES[3], &PROFILES[4], &PROFILES[5]] {
        assert_eq!(run(profile, "ru"), run(profile, "en"));
    }
}

#[cfg(unix)]
#[test]
fn older_backend_without_links_never_supplies_a_dimension_as_an_attribute() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    let stand = support::TestDir::new();
    let profile = &PROFILES[1];
    profile.populate(&stand.0);
    let query = json!({"owner":profile.owner,"allKinds":true});
    let args = ["call", "metadata.create_schema"];
    let mut legacy = call(&stand.0, &args, Some(&query), true);
    for row in legacy["result"]["kindOptions"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("requestSchemaPointer");
    }
    let stub = stand.0.join("component");
    fs::write(
        &stub,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> argv\ncat response\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(stand.0.join("response"), legacy.to_string()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .current_dir(&stand.0)
        .env("ESKA_PROJECT_BINARY", stub)
        .arg("tools")
        .args(args);
    let reply = super::invoke(&mut command, Some(&query), true);
    let forwarded = fs::read_to_string(stand.0.join("argv")).unwrap();
    assert_eq!(
        forwarded.lines().skip(1).collect::<Vec<_>>(),
        [
            "metadata",
            "create-schema",
            "--format=json",
            &format!("--owner={}", profile.owner),
            "--all-kinds"
        ]
    );
    assert_eq!(reply, legacy);
    assert!(linked_schema(&reply, "attribute").is_none());
}

#[test]
fn tools_accumulation_attribute_uses_the_first_typed_plan_on_all_native_profiles() {
    for profile in &PROFILES {
        let stand = support::TestDir::new();
        let root = &stand.0;
        profile.populate(root);
        let list = call(root, &["list"], None, true);
        let discover = |locale: &str, input: &Value| {
            call(
                root,
                &["call", "metadata.create_schema", "--lang", locale],
                Some(input),
                true,
            )
        };
        let narrow = json!({"owner":profile.owner,"kind":"attribute"});
        let full = json!({"owner":profile.owner,"allKinds":true});
        let single = discover("en", &narrow);
        let all = discover("ru", &full);
        assert_eq!(single, discover("ru", &narrow));
        assert_eq!(all, discover("en", &full));
        profile.assert_schema(&single["result"], &all["result"], true);
        let add = &single["result"]["requestSchemas"]["add"];
        assert_eq!(linked_schema(&all, "attribute"), Some(add));
        let tool = "metadata.add_preview";
        let args = json!({"request":profile.request(&single["result"]["snapshot"])});
        let preview = call(root, &["call", tool, "--lang", "ru"], Some(&args), true);
        let expected = profile.expected_output(root, &preview["result"]);
        sample::without_enum(profile, root, || {
            let schema = discover("en", &narrow);
            assert_eq!(schema["result"]["writable"], true);
            assert_eq!(schema["result"]["references"], json!([]));
            let plan = call(root, &["call", tool], Some(&args), true);
            assert_eq!(
                plan["result"]["prepared"]["referenceSnapshots"],
                preview["result"]["prepared"]["referenceSnapshots"]
            );
        });
        reject_invalid_requests(profile, root, &args, &preview);
        let apply = |plan: &Value, locale: &str| {
            call(
                root,
                &[
                    "call",
                    "metadata.add_apply",
                    "--allow-write",
                    "--lang",
                    locale,
                ],
                Some(&json!({"plan":plan})),
                false,
            )
        };
        sample::single_value_enum(profile, root, || {
            let schema = discover("en", &full);
            assert_eq!(
                schema["result"]["availableKinds"],
                json!(["resource", "dimension"])
            );
            let error = apply(&preview, "ru");
            assert_eq!(
                error["error"]["details"]["reason"],
                "accumulation_attribute_reference"
            );
        });
        sample::stale_sources(profile, root, || {
            let error = apply(&preview, "en");
            assert_eq!(error["error"]["kind"], "property_conflict");
            assert_eq!(error, apply(&preview, "ru"));
        });
        sample::forged_plans(profile, &preview["result"], |plan| {
            let forged = json!({"schema_version":1,"result":plan});
            let error = apply(&forged, "en");
            sample::assert_collision_error(plan, &error["error"]);
            assert_eq!(error, apply(&forged, "ru"));
            profile.assert_files(root, None);
        });
        profile.assert_files(root, None);
        let applied = workflow::apply_reviewed(root, &list, tool, &args, &preview);
        assert_eq!(
            applied["result"]["uuid"],
            preview["result"]["prepared"]["identity"]["uuid"]
        );
        profile.assert_files(root, Some(&expected));
        if profile.is_primitive() {
            let schema = discover("en", &full);
            assert!(linked_schema(&schema, "attribute").is_none());
            assert!(
                !schema["result"]["availableKinds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("attribute"))
            );
        }
        let replay = apply(&preview, "en");
        assert_eq!(replay["error"]["kind"], "property_conflict");
        profile.assert_files(root, Some(&expected));
    }
}

fn reject_invalid_requests(
    profile: &sample::Profile,
    root: &std::path::Path,
    args: &Value,
    preview: &Value,
) {
    let tool = "metadata.add_preview";
    for types in profile.invalid_types() {
        let mut invalid = args.clone();
        invalid["request"]["request"]["types"] = types;
        let error = call(root, &["call", tool, "--lang", "en"], Some(&invalid), false);
        if sample::invalid_wire_types(&invalid["request"]["request"]["types"]) {
            assert_eq!(error["error"]["kind"], "creation_input_invalid");
            assert_eq!(error["error"]["details"]["reason"], "invalid_request");
        } else {
            assert_eq!(error["error"]["kind"], "creation_invalid");
        }
        assert_eq!(
            error,
            call(root, &["call", tool, "--lang", "ru"], Some(&invalid), false)
        );
        profile.assert_files(root, None);
    }
    call(
        root,
        &["call", "metadata.add_apply"],
        Some(&json!({"plan":preview})),
        false,
    );
    call(
        root,
        &["call", "metadata.create_preview"],
        Some(args),
        false,
    );
    profile.assert_files(root, None);
}
